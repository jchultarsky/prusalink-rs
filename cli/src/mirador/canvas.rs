//! A grid of characters to draw a panel on.

use std::ops::Range;

use unicode_width::UnicodeWidthChar;

use super::model::{Picture, mix};
use super::{Line, Span};

/// A color of Mirador's theme, or an exact one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Color {
    Theme(&'static str),
    Exact([u8; 3]),
}

impl From<&'static str> for Color {
    fn from(name: &'static str) -> Self {
        Self::Theme(name)
    }
}

impl From<[f32; 3]> for Color {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn from(color: [f32; 3]) -> Self {
        Self::Exact(color.map(|c| c.round().clamp(0.0, 255.0) as u8))
    }
}

impl Color {
    /// The color in Mirador's notation. Terminals without `exact` colors get the closest one
    /// of their 256.
    fn name(self, exact: bool) -> String {
        match self {
            Self::Theme(name) => name.to_owned(),
            Self::Exact([r, g, b]) if exact => format!("#{r:02x}{g:02x}{b:02x}"),
            Self::Exact(color) => {
                // A cube with 6 steps per color. The first step is larger than the others.
                let [r, g, b] = color.map(|c| match c {
                    0..48 => 0,
                    48..115 => 1,
                    _ => (c - 35) / 40,
                });
                if r == g && g == b {
                    // Finer steps for grey.
                    let sum: u16 = color.iter().map(|c| u16::from(*c)).sum();
                    format!("ansi:{}", 232 + (sum / 3).saturating_sub(3).min(235) / 10)
                } else {
                    format!(
                        "ansi:{}",
                        16 + 36 * u16::from(r) + 6 * u16::from(g) + u16::from(b)
                    )
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Cell {
    /// `None` is the right half of a wide character.
    text: Option<char>,
    fg: Color,
    bg: Option<Color>,
    bold: bool,
}

const EMPTY: Cell = Cell {
    text: Some(' '),
    fg: Color::Theme(super::TEXT),
    bg: None,
    bold: false,
};

pub(super) struct Canvas {
    pub(super) width: usize,
    pub(super) height: usize,
    cells: Vec<Cell>,
}

impl Canvas {
    pub(super) fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            cells: vec![EMPTY; width * height],
        }
    }

    fn set(&mut self, x: usize, y: usize, cell: Cell) {
        if x < self.width && y < self.height {
            self.cells[y * self.width + x] = cell;
        }
    }

    /// Write text, ending with `…` where it doesn't fit before `end`. Returns where it ended.
    pub(super) fn write(
        &mut self,
        span: Range<usize>,
        y: usize,
        color: impl Into<Color>,
        bold: bool,
        text: &str,
    ) -> usize {
        let fg = color.into();
        let end = span.end.min(self.width);
        let mut x = span.start;
        let mut rest = width(text);
        for c in text.chars() {
            let wide = c.width().unwrap_or(0);
            // Marks that belong to the character before would need its cell.
            if wide == 0 {
                continue;
            }
            let cell = |text| Cell {
                text,
                fg,
                bg: None,
                bold,
            };
            if x + rest > end && x + wide + 1 > end {
                if x < end {
                    self.set(x, y, cell(Some('…')));
                }
                return end;
            }
            self.set(x, y, cell(Some(c)));
            if wide == 2 {
                self.set(x + 1, y, cell(None));
            }
            x += wide;
            rest -= wide;
        }
        x
    }

    /// Write text that ends before column `end`.
    pub(super) fn write_right(
        &mut self,
        end: usize,
        y: usize,
        color: impl Into<Color>,
        text: &str,
    ) {
        let start = end.saturating_sub(width(text));
        self.write(start..end, y, color, false, text);
    }

    /// Put a picture in the middle of a box, standing on its bottom. Each character shows
    /// two by two dots.
    pub(super) fn picture(&mut self, columns: Range<usize>, rows: Range<usize>, picture: &Picture) {
        let left = columns.start * 2 + (columns.len() * 2).saturating_sub(picture.width) / 2;
        let top = (rows.end * 2).saturating_sub(picture.height);
        let dot = |x: usize, y: usize| {
            let (x, y) = (x.checked_sub(left)?, y.checked_sub(top)?);
            if x < picture.width && y < picture.height {
                picture.dots[y * picture.width + x]
            } else {
                None
            }
        };
        for y in rows {
            for x in columns.clone() {
                let dots = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| dot(x * 2 + i, y * 2 + j));
                if let Some(cell) = blocks(dots) {
                    self.set(x, y, cell);
                }
            }
        }
    }

    /// Draw `H:MM` in digits that are five rows tall. Returns where they end.
    pub(super) fn digits(&mut self, x: usize, y: usize, color: Color, text: &str) -> usize {
        let mut at = x;
        for c in text.chars() {
            for (row, pixels) in digit(c).into_iter().enumerate() {
                for (column, _) in pixels.chars().enumerate().filter(|(_, p)| *p == '#') {
                    // Two cells per pixel make it square.
                    for half in 0..2 {
                        let cell = Cell {
                            text: Some('█'),
                            fg: color,
                            ..EMPTY
                        };
                        self.set(at + column * 2 + half, y + row, cell);
                    }
                }
            }
            at += if c == ':' { 4 } else { 8 };
        }
        at.saturating_sub(2)
    }

    /// Draw a filled graph. `values` go from 0 to 1, two per column; `None` is unknown.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub(super) fn graph(
        &mut self,
        x: usize,
        rows: Range<usize>,
        values: &[Option<f32>],
        cold: [f32; 3],
        hot: [f32; 3],
    ) {
        // Dots of the left and right half of a braille character, from the bottom.
        const LEFT: [u32; 4] = [0x40, 0x04, 0x02, 0x01];
        const RIGHT: [u32; 4] = [0x80, 0x20, 0x10, 0x08];

        let full = rows.len() * 4;
        for (column, pair) in values.chunks(2).enumerate() {
            let known: Vec<f32> = pair.iter().copied().flatten().collect();
            let mean = known.iter().sum::<f32>() / known.len().max(1) as f32;
            let color = if known.is_empty() {
                Color::Theme(super::TRACK)
            } else {
                mix(cold, hot, mean.clamp(0.0, 1.0)).into()
            };
            let dots = |value: Option<&Option<f32>>| {
                let value = value.copied().flatten().unwrap_or(0.0);
                ((value * full as f32).round() as usize).clamp(1, full)
            };
            let (left, right) = (dots(pair.first()), dots(pair.get(1)));
            for (above, y) in rows.clone().rev().enumerate() {
                let bits = |dots: usize, bits: [u32; 4]| -> u32 {
                    bits[..dots.saturating_sub(above * 4).min(4)].iter().sum()
                };
                let mask = bits(left, LEFT) | bits(right, RIGHT);
                if mask != 0 {
                    let cell = Cell {
                        text: char::from_u32(0x2800 + mask),
                        fg: color,
                        ..EMPTY
                    };
                    self.set(x + column, y, cell);
                }
            }
        }
    }

    /// The grid as lines for Mirador, without the empty rest of each line.
    pub(super) fn lines(&self, exact: bool) -> Vec<Line> {
        self.cells
            .chunks(self.width.max(1))
            .map(|row| {
                let used = row.iter().rposition(|c| *c != EMPTY).map_or(0, |at| at + 1);
                let mut line = Line::default();
                let mut last: Option<Cell> = None;
                for cell in &row[..used] {
                    let Some(c) = cell.text else { continue };
                    let same = last.is_some_and(|last| {
                        // The color of a space without background can't be seen.
                        last.bg == cell.bg
                            && (c == ' ' || (last.fg == cell.fg && last.bold == cell.bold))
                    });
                    if same && let Some(span) = line.spans.last_mut() {
                        span.text.push(c);
                        continue;
                    }
                    line.spans.push(Span {
                        text: c.into(),
                        fg: cell.fg.name(exact).into(),
                        bg: cell.bg.map(|bg| bg.name(exact)),
                        bold: cell.bold,
                    });
                    last = Some(*cell);
                }
                line
            })
            .collect()
    }
}

pub(super) fn width(text: &str) -> usize {
    text.chars().map(|c| c.width().unwrap_or(0)).sum()
}

/// The character that comes closest to two by two dots: upper left, upper right, lower left,
/// lower right.
fn blocks(dots: [Option<[f32; 3]>; 4]) -> Option<Cell> {
    // The index has a bit for each dot in the foreground color.
    const BLOCKS: [char; 16] = [
        ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
    ];
    let cell = |mask: usize, fg: [f32; 3], bg: Option<[f32; 3]>| Cell {
        text: Some(BLOCKS[mask]),
        fg: fg.into(),
        bg: bg.map(Color::from),
        bold: false,
    };
    let mean = |mask: usize| {
        let (mut sum, mut count) = ([0.0; 3], 0.0);
        for color in (0..4)
            .filter(|i| mask >> i & 1 == 1)
            .filter_map(|i| dots[i])
        {
            sum = [0, 1, 2].map(|c| sum[c] + color[c]);
            count += 1.0;
        }
        sum.map(|c| c / f32::max(count, 1.0))
    };
    let used = (0..4)
        .filter(|i| dots[*i].is_some())
        .fold(0, |mask, i| mask | 1 << i);
    if used == 0 {
        return None;
    }
    // The terminal's background is needed next to the picture, so one color must do.
    if used != 15 {
        return Some(cell(used, mean(used), None));
    }
    let error = |mask: usize| -> f32 {
        let (fg, bg) = (mean(mask), mean(15 - mask));
        (0..4)
            .filter_map(|i| Some((dots[i]?, if mask >> i & 1 == 1 { fg } else { bg })))
            .map(|(a, b)| (0..3).map(|c| (a[c] - b[c]).powi(2)).sum::<f32>())
            .sum()
    };
    if error(15) < 1.0 {
        return Some(cell(15, mean(15), None));
    }
    // The other half of the splits are the same with colors swapped.
    let best = (1..8).min_by(|a, b| error(*a).total_cmp(&error(*b)))?;
    Some(cell(best, mean(best), Some(mean(15 - best))))
}

fn digit(c: char) -> [&'static str; 5] {
    match c {
        '0' => ["###", "# #", "# #", "# #", "###"],
        '1' => ["## ", " # ", " # ", " # ", "###"],
        '2' => ["###", "  #", "###", "#  ", "###"],
        '3' => ["###", "  #", "###", "  #", "###"],
        '4' => ["# #", "# #", "###", "  #", "  #"],
        '5' => ["###", "#  ", "###", "  #", "###"],
        '6' => ["###", "#  ", "###", "# #", "###"],
        '7' => ["###", "  #", "  #", "  #", "  #"],
        '8' => ["###", "# #", "###", "# #", "###"],
        '9' => ["###", "# #", "###", "  #", "###"],
        ':' => [" ", "#", " ", "#", " "],
        _ => [""; 5],
    }
}

/// A Prusa MINI, seen from the front, with its arm at a height between 0 and 1.
#[allow(clippy::cast_precision_loss)]
pub(super) fn mini(columns: usize, rows: usize, arm: f32) -> Picture {
    const ORANGE: [f32; 3] = [250.0, 104.0, 49.0];
    const SHADE: [f32; 3] = [184.0, 69.0, 28.0];
    const LIGHT: [f32; 3] = [179.0, 185.0, 194.0];
    const METAL: [f32; 3] = [139.0, 144.0, 153.0];
    const DARK: [f32; 3] = [92.0, 97.0, 105.0];
    const BRASS: [f32; 3] = [217.0, 180.0, 90.0];

    // Measured in dots of a picture that is 26 dots tall and 60 half-dots wide.
    let height = rows * 2;
    let scale = (height as f32 / 26.0).min(columns as f32 * 2.0 / 60.0);
    let y = 17.0 - arm.clamp(0.0, 1.0) * 13.0;
    let y = (y * scale).round() / scale;
    // Left, top, width and height. Later ones are in front.
    let parts: [(f32, f32, f32, f32, [f32; 3]); 13] = [
        (4.0, 24.0, 52.0, 2.0, DARK),
        (46.0, 24.0, 6.0, 1.0, ORANGE),
        (16.0, 22.0, 38.0, 1.0, LIGHT),
        (32.0, 23.0, 6.0, 1.0, METAL),
        (8.0, 1.0, 6.0, 23.0, METAL),
        (13.0, 1.0, 2.0, 23.0, DARK),
        (7.0, 0.0, 9.0, 1.0, ORANGE),
        (16.0, y, 40.0, 1.0, LIGHT),
        (16.0, y + 1.0, 40.0, 1.0, METAL),
        (6.0, y - 1.0, 9.0, 4.0, ORANGE),
        (15.0, y - 1.0, 2.0, 4.0, SHADE),
        (32.0, y - 1.0, 8.0, 4.0, ORANGE),
        (35.0, y + 3.0, 2.0, 1.0, BRASS),
    ];
    let width = columns * 2;
    let dots = (0..width * height)
        .map(|i| {
            let x = ((i % width) as f32 + 0.5) / scale;
            let y = ((i / width) as f32 + 0.5 - height as f32) / scale + 26.0;
            let inside = |p: &&(f32, f32, f32, f32, [f32; 3])| {
                (p.0..p.0 + p.2).contains(&x) && (p.1..p.1 + p.3).contains(&y)
            };
            parts.iter().rev().find(inside).map(|p| p.4)
        })
        .collect();
    Picture {
        width,
        height,
        dots,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(canvas: &Canvas) -> Vec<String> {
        let text = |l: &Line| l.spans.iter().map(|s| s.text.as_str()).collect();
        canvas.lines(true).iter().map(text).collect()
    }

    #[test]
    fn text_is_cut_to_its_room() {
        let mut canvas = Canvas::new(8, 5);
        assert_eq!(canvas.write(0..5, 0, "theme:text", false, "abcde"), 5);
        assert_eq!(canvas.write(0..5, 1, "theme:text", false, "abcdef"), 5);
        // Wide characters take two cells.
        canvas.write(0..6, 2, "theme:text", false, "日本語");
        canvas.write(0..5, 3, "theme:text", false, "日本語");
        canvas.write_right(8, 4, "theme:text", "end");
        assert_eq!(
            text(&canvas),
            ["abcde", "abcd…", "日本語", "日本…", "     end"]
        );
    }

    #[test]
    fn dots_become_blocks() {
        let (red, blue) = (Some([255.0, 0.0, 0.0]), Some([0.0, 0.0, 255.0]));
        let of = |dots| blocks(dots).map(|c| (c.text.unwrap(), c.bg.is_some()));
        assert_eq!(of([None; 4]), None);
        assert_eq!(of([red, None, red, None]), Some(('▌', false)));
        assert_eq!(of([red, red, blue, blue]), Some(('▀', true)));
        assert_eq!(of([red; 4]), Some(('█', false)));
        assert_eq!(of([blue, red, red, red]), Some(('▘', true)));
    }

    #[test]
    fn a_graph_rises() {
        let mut canvas = Canvas::new(4, 2);
        let values = [None, None, Some(0.0), Some(0.5), Some(1.0), Some(1.0)];
        canvas.graph(0, 0..2, &values, [0.0; 3], [255.0; 3]);
        assert_eq!(text(&canvas), ["  ⣿", "⣀⣸⣿"]);
    }

    #[test]
    fn colors_have_a_match_in_simple_terminals() {
        for (color, name) in [
            ([255, 0, 0], "ansi:196"),
            ([255, 135, 0], "ansi:208"),
            ([0, 0, 0], "ansi:232"),
            ([128, 128, 128], "ansi:244"),
            ([255, 255, 255], "ansi:255"),
        ] {
            assert_eq!(Color::Exact(color).name(false), name, "{color:?}");
        }
        assert_eq!(Color::Exact([1, 2, 255]).name(true), "#0102ff");
    }

    #[test]
    fn the_printer_is_drawn_at_any_size() {
        for (columns, rows) in [(0, 0), (1, 1), (36, 13), (20, 40)] {
            let picture = mini(columns, rows, 0.5);
            assert_eq!(picture.dots.len(), picture.width * picture.height);
        }
        assert_ne!(mini(36, 13, 0.0), mini(36, 13, 1.0));
    }
}
