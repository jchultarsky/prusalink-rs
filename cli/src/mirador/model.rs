//! A small solid model of a print, and pictures of it at any stage.

use serde::{Deserialize, Serialize};

use super::gcode::Print;

/// Cells along the longest side. A panel shows far fewer dots.
const CELLS: f32 = 112.0;

/// The smallest cell in millimeters: about the width of a line of plastic, so that lines
/// next to each other touch.
const MIN_CELL: f32 = 0.45;

/// Used when the file doesn't name a color.
const ORANGE: [u8; 3] = [255, 128, 0];

/// Which cells of a grid get plastic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Model {
    /// Number of cells to the right, to the back and up.
    size: [usize; 3],
    color: [u8; 3],
    /// How many layers of cells are there at 0%, 1%, ... 100%.
    levels: Vec<usize>,
    #[serde(skip)]
    cells: Vec<bool>,
}

/// A picture made of dots that are half as wide as they are tall. `None` is background.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Picture {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) dots: Vec<Option<[f32; 3]>>,
}

type Vector = [f32; 3];

fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add(a: Vector, b: Vector, times: f32) -> Vector {
    [
        a[0] + b[0] * times,
        a[1] + b[1] * times,
        a[2] + b[2] * times,
    ]
}

/// `a` turning into `b` as `t` goes from 0 to 1.
pub(super) fn mix(a: Vector, b: Vector, t: f32) -> Vector {
    add([0.0; 3], add(a, add(b, a, -1.0), t), 1.0)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
impl Model {
    /// `None` if there is nothing to see.
    pub(super) fn new(print: &Print) -> Option<Self> {
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for segment in &print.segments {
            for [x, y] in [segment.from, segment.to] {
                for (axis, value) in [x, y, segment.z].into_iter().enumerate() {
                    low[axis] = low[axis].min(value);
                    high[axis] = high[axis].max(value);
                }
            }
        }
        // The first layer rests on the bed.
        low[2] = 0.0;
        let longest = (0..3).map(|a| high[a] - low[a]).fold(0.0, f32::max);
        // No printer is that large, so the file is damaged.
        if print.segments.is_empty() || !(0.0..10_000.0).contains(&longest) || high[2] <= 0.0 {
            return None;
        }
        let cell = (longest / CELLS).max(MIN_CELL);
        let size = [0, 1, 2].map(|a| ((high[a] - low[a]) / cell) as usize + 1);
        let layer = |z: f32| ((z / cell - 0.01).max(0.0) as usize).min(size[2] - 1);

        let mut levels = Vec::with_capacity(101);
        for percent in 0..=100_u8 {
            // Without marks in the file, take the height as proportional.
            let height = if print.levels.len() < 2 {
                high[2] * f32::from(percent) / 100.0
            } else {
                let reached = print.levels.range(..=percent).next_back();
                reached.map_or(0.0, |(_, height)| *height)
            };
            levels.push(if height > 0.0 { layer(height) + 1 } else { 0 });
        }
        levels[100] = size[2];

        let mut model = Self {
            size,
            color: print.color.unwrap_or(ORANGE),
            levels,
            cells: vec![false; size.iter().product()],
        };
        for segment in &print.segments {
            let [dx, dy] = [0, 1].map(|a| segment.to[a] - segment.from[a]);
            let steps = (dx.hypot(dy) / cell * 2.0).ceil().max(1.0);
            let z = layer(segment.z);
            for step in 0..=steps as usize {
                let t = step as f32 / steps;
                let x = (segment.from[0] + dx * t - low[0]) / cell;
                let y = (segment.from[1] + dy * t - low[1]) / cell;
                let index = model.index([x as usize, y as usize, z]);
                model.cells[index] = true;
            }
        }
        model.close_gaps();
        Some(model)
    }

    /// Fill single empty cells between two full ones, which come from rounding.
    fn close_gaps(&mut self) {
        let old = self.cells.clone();
        for (index, cell) in self.cells.iter_mut().enumerate() {
            let x = index % self.size[0];
            let row = index / self.size[0] % self.size[1];
            let between = |step: usize| old[index - step] && old[index + step];
            *cell |= (x > 0 && x + 1 < self.size[0] && between(1))
                || (row > 0 && row + 1 < self.size[1] && between(self.size[0]));
        }
    }

    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        let [width, depth, height] = self.size;
        (z.min(height - 1) * depth + y.min(depth - 1)) * width + x.min(width - 1)
    }

    fn full(&self, at: Vector, level: usize) -> bool {
        // `as` would turn small negative numbers into 0.
        if at.iter().any(|v| *v < 0.0) {
            return false;
        }
        let cell = at.map(|v| v as usize);
        cell[2] < level
            && (0..3).all(|axis| cell[axis] < self.size[axis])
            && self.cells[self.index(cell)]
    }

    /// The plastic as compact bytes, for [`Model::restore`].
    pub(super) fn packed(&self) -> Vec<u8> {
        let bytes: Vec<u8> = self
            .cells
            .chunks(8)
            .map(|bits| bits.iter().fold(0, |byte, bit| byte << 1 | u8::from(*bit)))
            .collect();
        miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 6)
    }

    /// Put back what [`Model::packed`] returned. `None` if it doesn't belong to this model.
    pub(super) fn restore(mut self, packed: &[u8]) -> Option<Self> {
        let largest = CELLS as usize + 2;
        if self.levels.len() != 101 || self.size.iter().any(|n| !(1..=largest).contains(n)) {
            return None;
        }
        let count: usize = self.size.iter().product();
        let bytes =
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(packed, count.div_ceil(8))
                .ok()?;
        if bytes.len() != count.div_ceil(8) {
            return None;
        }
        self.cells = (0..count)
            .map(|i| {
                let bits = (count - i / 8 * 8).min(8);
                bytes[i / 8] >> (bits - 1 - i % 8) & 1 == 1
            })
            .collect();
        Some(self)
    }

    /// How many layers of cells there are at a percentage.
    pub(super) fn level(&self, percent: f64) -> usize {
        self.levels[(percent.clamp(0.0, 100.0)) as usize]
    }

    /// Draw the model as large as fits: solid up to `level`, and a shadow of the rest.
    pub(super) fn picture(&self, width: usize, height: usize, level: usize) -> Picture {
        // Looking from the front, a little from the left and from above.
        let (turn, tilt) = (0.5_f32, 0.52_f32);
        let right = [turn.cos(), -turn.sin(), 0.0];
        let ahead = [
            turn.sin() * tilt.cos(),
            turn.cos() * tilt.cos(),
            -tilt.sin(),
        ];
        let up = [turn.sin() * tilt.sin(), turn.cos() * tilt.sin(), tilt.cos()];
        let light = add(add([0.0, 0.0, 0.75], right, -0.5), ahead, -0.45);

        let bounds = self.bounds(right, up);
        let [left, bottom] = [bounds[0][0], bounds[1][0]];
        let wide = bounds[0][1] - left;
        let tall = bounds[1][1] - bottom;
        // Millimeters don't matter here: `scale` is cells per dot height.
        let scale = (tall / height as f32).max(wide * 2.0 / width as f32);
        let width = ((wide * 2.0 / scale).ceil() as usize).clamp(1, width);
        let height = ((tall / scale).ceil() as usize).clamp(1, height);

        let middle = self.size.map(|n| n as f32 / 2.0);
        let reach = middle.iter().map(|v| v * v).sum::<f32>().sqrt() + 1.0;
        let base = bright(self.color);
        let sample = |x: f32, y: f32| {
            let across = left + x * scale / 2.0 - dot(middle, right);
            let above = bottom + y * scale - dot(middle, up);
            let start = add(add(add(middle, right, across), up, above), ahead, -reach);
            // Skip what is before and after the grid.
            let (mut first, mut last) = (0.0, reach * 2.0);
            for axis in 0..3 {
                let through =
                    [0.0, self.size[axis] as f32].map(|side| (side - start[axis]) / ahead[axis]);
                first = f32::max(first, through[0].min(through[1]));
                last = f32::min(last, through[0].max(through[1]));
            }
            let hit = |level| {
                (0..=((last - first).max(0.0) * 2.0) as usize)
                    .map(|step| add(start, ahead, first + step as f32 / 2.0))
                    .find(|at| self.full(*at, level))
            };
            let shade = |at, level| {
                let normal = self.normal(at, level);
                0.4 + 0.65 * dot(normal, light).max(0.0)
            };
            if let Some(at) = hit(level) {
                // The layer that is being printed glows.
                if level < self.size[2] && at[2] as usize + 1 == level {
                    return Some(mix(base, [255.0, 236.0, 200.0], 0.3));
                }
                Some(base.map(|c| (c * shade(at, level)).min(255.0)))
            } else if level < self.size[2] {
                let grey = [74.0, 78.0, 86.0];
                hit(self.size[2]).map(|at| grey.map(|c| c * shade(at, self.size[2])))
            } else {
                None
            }
        };

        let mut dots = Vec::with_capacity(width * height);
        for row in 0..height {
            for column in 0..width {
                let (mut sum, mut hits) = ([0.0; 3], 0_u8);
                for part in 0_u8..8 {
                    let x = column as f32 + [0.25, 0.75][usize::from(part % 2)];
                    let y = (height - row) as f32 - (f32::from(part / 2) + 0.5) / 4.0;
                    if let Some(color) = sample(x, y) {
                        sum = add(sum, color, 1.0);
                        hits += 1;
                    }
                }
                dots.push((hits >= 4).then(|| sum.map(|c| c / f32::from(hits))));
            }
        }
        Picture {
            width,
            height,
            dots,
        }
    }

    /// The room the plastic takes in the picture: left and right, bottom and top.
    fn bounds(&self, right: Vector, up: Vector) -> [[f32; 2]; 2] {
        let mut bounds = [[f32::MAX, f32::MIN]; 2];
        for (index, _) in self.cells.iter().enumerate().filter(|(_, full)| **full) {
            let [width, depth, _] = self.size;
            let cell = [index % width, index / width % depth, index / width / depth];
            let middle = cell.map(|n| n as f32 + 0.5);
            for (side, axis) in bounds.iter_mut().zip([right, up]) {
                let at = dot(middle, axis);
                *side = [side[0].min(at - 0.7), side[1].max(at + 0.7)];
            }
        }
        bounds
    }

    /// The direction a surface faces, from where the empty cells around it are.
    fn normal(&self, at: Vector, level: usize) -> Vector {
        let mut sum = [0.0; 3];
        for index in 0_u8..125 {
            let step = [index % 5, index / 5 % 5, index / 25].map(|n| f32::from(n) - 2.0);
            if !self.full(add(at, step, 1.0), level) {
                sum = add(sum, step, 1.0);
            }
        }
        let length = dot(sum, sum).sqrt().max(1e-3);
        sum.map(|v| v / length)
    }
}

/// Lift dark colors, so that black filament stands out from a dark terminal.
fn bright(color: [u8; 3]) -> Vector {
    let color = color.map(f32::from);
    let light = dot(color, [0.3, 0.59, 0.11]);
    mix(color, [255.0; 3], ((95.0 - light) / 255.0).max(0.0))
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::gcode;
    use super::*;
    use std::fmt::Write as _;

    /// A solid block, 20 mm wide and deep.
    pub(in super::super) fn block(height: u16) -> Vec<u8> {
        let mut code = String::from("M83\n;TYPE:Solid infill\n; filament_colour = #FF8000\n");
        for layer in 1..=height * 2 {
            let percent = layer * 50 / height;
            let _ = writeln!(code, "G1 Z{}", f32::from(layer) / 2.0);
            for line in 0..50_u16 {
                let y = f32::from(line) * 0.4;
                let _ = writeln!(code, "G1 X0 Y{y}\nG1 X20 Y{y} E1");
            }
            let _ = writeln!(code, "M73 P{percent}");
        }
        code.into_bytes()
    }

    fn model(height: u16) -> Model {
        Model::new(&gcode::read(&block(height))).unwrap()
    }

    /// Dots in the filament's color.
    fn printed(picture: &Picture) -> usize {
        let orange = |c: &&[f32; 3]| c[0] > c[2] * 1.3;
        picture.dots.iter().flatten().filter(orange).count()
    }

    #[test]
    fn a_print_fills_from_the_bottom() {
        let model = model(40);
        let at = |percent: f64| model.picture(40, 26, model.level(percent));
        let shapes: Vec<_> = [0.0, 50.0, 100.0].map(at).into();
        // Finished or not, the outline stays the same.
        for shape in &shapes {
            assert!(shape.width <= 40 && shape.height <= 26);
            let outline = |p: &Picture| p.dots.iter().map(Option::is_some).collect::<Vec<_>>();
            assert_eq!(outline(shape), outline(&shapes[2]));
        }
        assert_eq!(printed(&shapes[0]), 0);
        let all = shapes[2].dots.iter().flatten().count();
        assert_eq!(printed(&shapes[2]), all);
        let half = printed(&shapes[1]);
        assert!((all / 3..all * 3 / 4).contains(&half), "{half} of {all}");
        // The top row is still to come, the bottom row is there.
        let top = shapes[1].dots[..shapes[1].width].iter().flatten().next();
        assert!(top.is_none_or(|c| c[0] <= c[2] * 1.3));
    }

    #[test]
    fn a_flat_part_shows_color_from_early_on() {
        let model = model(2);
        let picture = model.picture(60, 26, model.level(30.0));
        assert!(printed(&picture) * 2 > picture.dots.iter().flatten().count());
    }

    #[test]
    fn packing_keeps_everything() {
        let model = model(13);
        let mut header: Model =
            serde_json::from_str(&serde_json::to_string(&model).unwrap()).unwrap();
        assert_eq!(header.clone().restore(&model.packed()), Some(model.clone()));
        assert_eq!(header.clone().restore(b"damaged"), None);
        header.size = [usize::MAX; 3];
        assert_eq!(header.restore(&model.packed()), None);
    }

    #[test]
    fn odd_files_have_no_model() {
        for code in [
            "",
            "G1 X5 Y5",
            "G1 X1 E1",
            "G1 X99999 Z1 E1",
            "G1 XNaN Z1 E1",
        ] {
            assert_eq!(Model::new(&gcode::read(code.as_bytes())), None, "{code}");
        }
    }

    #[test]
    fn black_filament_is_visible() {
        assert!(bright([0, 0, 0])[0] > 60.0);
        assert_eq!(bright([255, 128, 0]), [255.0, 128.0, 0.0]);
    }
}
