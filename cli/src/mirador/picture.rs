//! The preview picture that slicers put into G-code files, drawn with block characters.

use std::io::Cursor;

use super::canvas::{ACCENT, Area, BORDER, Canvas, Color, Style, TRACK};

/// Larger than any preview that slicers make.
const MAX_SIDE: u32 = 2048;

/// A cell shows two by two pixels.
const BLOCKS: [char; 16] = [
    ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
];

/// Red, green, blue and opacity, from 0 to 1. Colors are multiplied by the opacity.
type Pixel = [f32; 4];

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<Pixel>,
}

impl Picture {
    /// Read a PNG and cut off the empty space around the part. `None` if it isn't usable.
    pub(super) fn decode(png: &[u8]) -> Option<Self> {
        let mut decoder = png::Decoder::new(Cursor::new(png));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().ok()?;
        let info = reader.info();
        if info.width > MAX_SIDE || info.height > MAX_SIDE {
            return None;
        }
        let mut data = vec![0; reader.output_buffer_size()?];
        let frame = reader.next_frame(&mut data).ok()?;
        let samples = frame.color_type.samples();
        let pixels = data[..frame.buffer_size()]
            .chunks_exact(samples)
            .map(|p| {
                let (rgb, alpha) = match *p {
                    [l] => ([l; 3], 255),
                    [l, a] => ([l; 3], a),
                    [r, g, b] => ([r, g, b], 255),
                    [r, g, b, a] => ([r, g, b], a),
                    _ => unreachable!("there are one to four samples"),
                };
                let alpha = f32::from(alpha) / 255.0;
                let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0 * alpha);
                [r, g, b, alpha]
            })
            .collect();
        Self {
            width: frame.width as usize,
            height: frame.height as usize,
            pixels,
        }
        .without_bed()?
        .trimmed()
    }

    /// `PrusaSlicer` draws the part on a gray print bed that fills most of the picture. Keep
    /// what has a color. `None` if a gray part can't be told from the bed.
    fn without_bed(mut self) -> Option<Self> {
        let colored = |p: &Pixel| {
            let max = p[0].max(p[1]).max(p[2]);
            let min = p[0].min(p[1]).min(p[2]);
            p[3] > 0.5 && max > 0.08 && max - min > max * 0.3
        };
        let mask: Vec<bool> = self.pixels.iter().map(colored).collect();
        let opaque = self.pixels.iter().filter(|p| p[3] > 0.5).count();
        let (sizes, group) = self.groups(&mask);
        let largest = sizes.iter().copied().max().unwrap_or(0);
        if largest * 200 < opaque.max(1) {
            // Without a bed, there is a lot of empty space around the part.
            return (opaque * 5 < self.pixels.len() * 2).then_some(self);
        }
        // Small groups are print on the bed. Keep more than one, for several parts.
        for (pixel, group) in self.pixels.iter_mut().zip(group) {
            if group.is_none_or(|group| sizes[group] * 10 < largest) {
                *pixel = [0.0; 4];
            }
        }
        Some(self)
    }

    /// Find connected pixels of `mask`: the size of each group, and the group of each pixel.
    fn groups(&self, mask: &[bool]) -> (Vec<usize>, Vec<Option<usize>>) {
        let mut sizes = Vec::new();
        let mut group = vec![None; mask.len()];
        let mut open = Vec::new();
        for start in 0..mask.len() {
            if !mask[start] || group[start].is_some() {
                continue;
            }
            let id = sizes.len();
            sizes.push(0);
            group[start] = Some(id);
            open.push(start);
            while let Some(i) = open.pop() {
                sizes[id] += 1;
                let x = i % self.width;
                let neighbors = [
                    (x > 0).then(|| i - 1),
                    (x + 1 < self.width).then_some(i + 1),
                    i.checked_sub(self.width),
                    Some(i + self.width).filter(|i| *i < mask.len()),
                ];
                for next in neighbors.into_iter().flatten() {
                    if mask[next] && group[next].is_none() {
                        group[next] = Some(id);
                        open.push(next);
                    }
                }
            }
        }
        (sizes, group)
    }

    fn trimmed(&self) -> Option<Self> {
        let used = |(i, _): (usize, &Pixel)| (i % self.width, i / self.width);
        let opaque = || self.pixels.iter().enumerate().filter(|(_, p)| p[3] > 0.1);
        let left = opaque().map(used).map(|(x, _)| x).min()?;
        let right = opaque().map(used).map(|(x, _)| x).max()?;
        let top = opaque().map(used).map(|(_, y)| y).min()?;
        let bottom = opaque().map(used).map(|(_, y)| y).max()?;
        Some(Self {
            width: right - left + 1,
            height: bottom - top + 1,
            pixels: (top..=bottom)
                .flat_map(|y| &self.pixels[y * self.width..][left..=right])
                .copied()
                .collect(),
        })
    }

    /// Cells it takes to show the whole picture in an area of at most this size.
    pub(super) fn fit(&self, width: usize, height: usize) -> (usize, usize) {
        // A cell is twice as high as it is wide.
        let wide = (height * 2 * self.width).div_ceil(self.height);
        if wide <= width {
            (wide, height)
        } else {
            (
                width,
                (width * self.height).div_ceil(self.width * 2).min(height),
            )
        }
    }

    /// The average color of a rectangle, given in fractions of `columns` by `rows`.
    fn average(&self, column: usize, columns: usize, row: usize, rows: usize) -> Pixel {
        let range = |i: usize, n: usize, size: usize| {
            let start = i * size / n;
            start..((i + 1) * size).div_ceil(n).clamp(start + 1, size)
        };
        let mut sum = [0.0; 4];
        let mut count = 0.0;
        for y in range(row, rows, self.height) {
            for x in range(column, columns, self.width) {
                let pixel = self.pixels[y * self.width + x];
                for (sum, value) in sum.iter_mut().zip(pixel) {
                    *sum += value;
                }
                count += 1.0;
            }
        }
        sum.map(|sum| sum / count)
    }

    /// Draw the picture at the bottom center of `area`. Only the lowest `percent` get their
    /// colors; the rest is still to be printed.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub(super) fn draw(&self, canvas: &mut Canvas, area: Area, percent: f64) {
        let (width, height) = self.fit(area.width, area.height);
        let left = area.x + (area.width - width) / 2;
        let top = area.y + area.height - height;
        // In half rows, so that the front moves in small steps.
        let missing = ((1.0 - percent / 100.0) * (height * 2) as f64).round() as usize;
        for row in 0..height {
            for column in 0..width {
                let pixels = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y)| {
                    let (column, row) = (column * 2 + x, row * 2 + y);
                    let pixel = self.average(column, width * 2, row, height * 2);
                    (pixel[3] > 0.45).then(|| {
                        let light = (pixel[0] + pixel[1] + pixel[2]) / 3.0;
                        let color = if row < missing {
                            Paint::Missing(light > 0.35)
                        } else if row == missing && missing > 0 {
                            Paint::Front
                        } else {
                            Paint::Printed([pixel[0], pixel[1], pixel[2]].map(|c| c / pixel[3]))
                        };
                        (color, light)
                    })
                });
                if let Some((glyph, style)) = cell(pixels) {
                    canvas.put(left + column, top + row, glyph, style);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Paint {
    /// Not printed yet, on the bright or dark side of the part.
    Missing(bool),
    /// The layer being printed.
    Front,
    Printed([f32; 3]),
}

/// What to paint, and how light the pixel is.
type Dot = (Paint, f32);

/// Turn two by two pixels into a character. It has two colors, one of which is the
/// background; where a pixel is transparent, the panel's own background has to stay.
fn cell(pixels: [Option<Dot>; 4]) -> Option<(char, Style)> {
    let opaque: Vec<_> = pixels.iter().flatten().copied().collect();
    if opaque.is_empty() {
        return None;
    }
    let glyph = |on: &dyn Fn(&Option<Dot>) -> bool| {
        let bits = pixels.iter().enumerate().filter(|(_, p)| on(p));
        BLOCKS[bits.map(|(i, _)| 1 << i).sum::<usize>()]
    };
    if opaque.len() < 4 {
        return Some((glyph(&Option::is_some), mix(&opaque).into()));
    }
    // Split at the front if it runs through the cell, else into light and dark.
    let front = opaque.iter().any(|(paint, _)| *paint == Paint::Front);
    #[allow(clippy::cast_precision_loss)]
    let middle = opaque.iter().map(|(_, light)| light).sum::<f32>() / opaque.len() as f32;
    let first = |(paint, light): &Dot| {
        if front {
            *paint == Paint::Front
        } else {
            *light > middle
        }
    };
    let (a, b): (Vec<_>, Vec<_>) = opaque.iter().partition(|p| first(p));
    if a.is_empty() || b.is_empty() || mix(&a) == mix(&b) {
        return Some(('█', mix(&opaque).into()));
    }
    let style = Style::from(mix(&a)).on(mix(&b));
    Some((glyph(&|p| p.as_ref().is_some_and(first)), style))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn mix(pixels: &[Dot]) -> Color {
    let mut sum = [0.0; 3];
    let mut printed = 0.0;
    for (paint, _) in pixels {
        if let Paint::Printed(color) = paint {
            printed += 1.0;
            for (sum, value) in sum.iter_mut().zip(color) {
                *sum += value;
            }
        }
    }
    if pixels.iter().any(|(paint, _)| *paint == Paint::Front) {
        ACCENT.into()
    } else if printed > 0.0 {
        Color::Rgb(sum.map(|sum| (sum / printed * 255.0).round() as u8))
    } else {
        let bright = pixels.iter().filter(|(p, _)| *p == Paint::Missing(true));
        // Shades from the theme, so that they stay faint on light backgrounds too.
        if bright.count() * 2 > pixels.len() {
            BORDER.into()
        } else {
            TRACK.into()
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A PNG with an orange block of `width` by `height` inside an empty border.
    pub(in super::super) fn png(width: u32, height: u32) -> Vec<u8> {
        encode(width + 4, height + 6, |x, y| {
            let inside = (2..width + 2).contains(&x) && (3..height + 3).contains(&y);
            if inside { [240, 120, 50, 255] } else { [0; 4] }
        })
    }

    fn encode(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let data: Vec<u8> = (0..width * height)
            .flat_map(|i| pixel(i % width, i / width))
            .collect();
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();
        png
    }

    /// Like `PrusaSlicer` does it: a part on a bed with some print on it.
    fn on_bed(part: [u8; 4]) -> Vec<u8> {
        encode(95, 70, move |x, y| match (x, y) {
            (30..60, 20..50) => part,
            (80..82, 60..62) => [240, 120, 50, 255],
            (_, 0..10) => [0; 4],
            _ if x % 10 == 0 => [90, 90, 92, 255],
            _ => [50, 50, 51, 255],
        })
    }

    #[test]
    fn the_print_bed_is_left_out() {
        let picture = Picture::decode(&on_bed([240, 120, 50, 255])).unwrap();
        assert_eq!((picture.width, picture.height), (30, 30));
        // In the shade, the color is dark.
        let picture = Picture::decode(&on_bed([60, 30, 12, 255])).unwrap();
        assert_eq!((picture.width, picture.height), (30, 30));
        let gray = on_bed([130, 130, 130, 255]);
        assert_eq!(Picture::decode(&gray), None);
    }

    #[test]
    fn a_gray_part_without_a_bed_is_fine() {
        let png = encode(60, 60, |x, y| match (x, y) {
            (20..40, 20..45) => [130, 130, 130, 255],
            _ => [0; 4],
        });
        let picture = Picture::decode(&png).unwrap();
        assert_eq!((picture.width, picture.height), (20, 25));
    }

    fn draw(percent: f64) -> Vec<String> {
        let picture = Picture::decode(&png(20, 20)).unwrap();
        let mut canvas = Canvas::new(10, 4);
        let area = Area {
            x: 0,
            y: 0,
            width: 10,
            height: 4,
        };
        picture.draw(&mut canvas, area, percent);
        let line = |line: super::super::canvas::Line| serde_json::to_string(&line).unwrap();
        canvas.into_lines().into_iter().map(line).collect()
    }

    #[test]
    fn empty_space_around_the_part_is_cut_off() {
        let picture = Picture::decode(&png(20, 10)).unwrap();
        assert_eq!((picture.width, picture.height), (20, 10));
        assert_eq!(picture.fit(100, 5), (20, 5));
        assert_eq!(picture.fit(8, 5), (8, 2));
    }

    #[test]
    fn colors_come_from_below_while_printing() {
        let lines = draw(50.0);
        assert!(lines[0].contains(TRACK) || lines[0].contains(BORDER));
        assert!(lines[2].contains(ACCENT), "{lines:?}");
        assert!(lines[3].contains("#f07832"), "{lines:?}");
        assert!(!lines[0].contains('#'));
    }

    #[test]
    fn a_finished_part_has_all_its_colors() {
        for line in draw(100.0) {
            assert!(line.contains("████████"), "{line}");
            assert!(line.contains("#f07832"), "{line}");
        }
    }

    #[test]
    fn broken_and_empty_pictures_are_refused() {
        assert_eq!(Picture::decode(b"qoif"), None);
        assert_eq!(Picture::decode(&png(0, 0)), None);
        let whole = png(20, 20);
        assert_eq!(Picture::decode(&whole[..whole.len() / 2]), None);
    }
}
