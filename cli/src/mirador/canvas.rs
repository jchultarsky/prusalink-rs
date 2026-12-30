//! A grid of terminal cells to draw on, and the messages it turns into.

use serde::Serialize;
use unicode_width::UnicodeWidthChar;

pub(super) const TEXT: &str = "theme:text";
pub(super) const MUTED: &str = "theme:muted";
pub(super) const LABEL: &str = "theme:label";
pub(super) const ACCENT: &str = "theme:accent";
pub(super) const SUCCESS: &str = "theme:success";
pub(super) const WARNING: &str = "theme:warning";
pub(super) const ERROR: &str = "theme:error";
pub(super) const TRACK: &str = "theme:track";
pub(super) const BORDER: &str = "theme:border";

/// What the panel shows.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub(super) struct View {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) counter: Option<String>,
    pub(super) lines: Vec<Line>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub(super) struct Line {
    pub(super) spans: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Span {
    pub(super) text: String,
    #[serde(flatten)]
    style: Style,
}

/// A color in Mirador's notation: a role of its theme, or a fixed color.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(into = "String")]
pub(super) enum Color {
    Theme(&'static str),
    Rgb([u8; 3]),
}

impl From<Color> for String {
    fn from(color: Color) -> Self {
        match color {
            Color::Theme(name) => name.into(),
            Color::Rgb([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
        }
    }
}

impl From<&'static str> for Color {
    fn from(name: &'static str) -> Self {
        Self::Theme(name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(super) struct Style {
    pub(super) fg: Color,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) bg: Option<Color>,
    pub(super) bold: bool,
}

impl Style {
    pub(super) fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    pub(super) fn on(self, bg: impl Into<Color>) -> Self {
        Self {
            bg: Some(bg.into()),
            ..self
        }
    }
}

impl<C: Into<Color>> From<C> for Style {
    fn from(fg: C) -> Self {
        Self {
            fg: fg.into(),
            bg: None,
            bold: false,
        }
    }
}

impl Line {
    pub(super) fn of(style: impl Into<Style>, text: impl Into<String>) -> Self {
        Self::default().and(style, text)
    }

    pub(super) fn and(mut self, style: impl Into<Style>, text: impl Into<String>) -> Self {
        self.spans.push(Span {
            text: text.into(),
            style: style.into(),
        });
        self
    }

    pub(super) fn bold(mut self) -> Self {
        for span in &mut self.spans {
            span.style.bold = true;
        }
        self
    }

    pub(super) fn width(&self) -> usize {
        self.spans.iter().map(|span| width(&span.text)).sum()
    }
}

/// Cells that a text takes.
pub(super) fn width(text: &str) -> usize {
    text.chars().map(|c| c.width().unwrap_or(0)).sum()
}

/// Cut a name to `cells`.
pub(super) fn shorten(name: &str, cells: usize) -> String {
    if width(name) <= cells {
        return name.to_owned();
    }
    let mut short = String::new();
    let mut used = 1;
    for c in name.chars() {
        used += c.width().unwrap_or(0);
        if used > cells {
            break;
        }
        short.push(c);
    }
    short.push('…');
    short
}

/// A part of the panel, in cells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Area {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width: usize,
    pub(super) height: usize,
}

#[derive(Debug, Clone, Copy)]
enum Cell {
    Empty,
    Glyph(char, Style),
    /// The second half of the wide character before it.
    Taken,
}

/// Drawings outside the canvas are cut off.
pub(super) struct Canvas {
    width: usize,
    cells: Vec<Cell>,
}

impl Canvas {
    pub(super) fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            cells: vec![Cell::Empty; width * height],
        }
    }

    pub(super) fn put(&mut self, x: usize, y: usize, glyph: char, style: impl Into<Style>) {
        let wide = glyph.width().unwrap_or(0);
        if wide == 0 || x + wide > self.width || (y + 1) * self.width > self.cells.len() {
            return;
        }
        let at = y * self.width + x;
        self.cells[at] = Cell::Glyph(glyph, style.into());
        self.cells[at + 1..at + wide].fill(Cell::Taken);
    }

    pub(super) fn write(&mut self, x: usize, y: usize, line: &Line) {
        let mut x = x;
        for span in &line.spans {
            for c in span.text.chars() {
                self.put(x, y, c, span.style);
                x += c.width().unwrap_or(0);
            }
        }
    }

    /// Write so that the text ends just before column `end`.
    pub(super) fn write_right(&mut self, end: usize, y: usize, line: &Line) {
        self.write(end.saturating_sub(line.width()), y, line);
    }

    pub(super) fn into_lines(self) -> Vec<Line> {
        let mut lines: Vec<Line> = self
            .cells
            .chunks(self.width.max(1))
            .map(|row| {
                let mut line = Line::default();
                // Spaces wait here, so that those at the end of a row are left out.
                let mut gap = String::new();
                for cell in row {
                    match *cell {
                        Cell::Empty => gap.push(' '),
                        Cell::Taken => {}
                        Cell::Glyph(glyph, style) => {
                            match line.spans.last_mut() {
                                Some(last) if last.style == style && gap.is_empty() => {}
                                // On a colored background, spaces would show.
                                Some(last) if last.style.bg.is_none() => {
                                    last.text.push_str(&gap);
                                    if last.style != style {
                                        line = line.and(style, "");
                                    }
                                }
                                _ => {
                                    if !gap.is_empty() {
                                        line = line.and(TEXT, gap.as_str());
                                    }
                                    line = line.and(style, "");
                                }
                            }
                            gap.clear();
                            let last = line.spans.last_mut().expect("there is one by now");
                            last.text.push(glyph);
                        }
                    }
                }
                line
            })
            .collect();
        while lines.last().is_some_and(|line| line.spans.is_empty()) {
            lines.pop();
        }
        lines
    }
}

// ----- big numbers ------------------------------------------------------------------------

/// Rows that [`big`] takes.
pub(super) const BIG_HEIGHT: usize = 3;

/// Five rows of pixels, two of which fit in one cell.
fn digit(c: char) -> [&'static str; 5] {
    match c {
        '0' => ["###", "# #", "# #", "# #", "###"],
        '1' => [" # ", "## ", " # ", " # ", "###"],
        '2' => ["###", "  #", "###", "#  ", "###"],
        '3' => ["###", "  #", "###", "  #", "###"],
        '4' => ["# #", "# #", "###", "  #", "  #"],
        '5' => ["###", "#  ", "###", "  #", "###"],
        '6' => ["###", "#  ", "###", "# #", "###"],
        '7' => ["###", "  #", "  #", "  #", "  #"],
        '8' => ["###", "# #", "###", "# #", "###"],
        '9' => ["###", "# #", "###", "  #", "###"],
        '%' => ["# #", "  #", " # ", "#  ", "# #"],
        'h' => ["#  ", "#  ", "###", "# #", "# #"],
        'm' => ["     ", "     ", "#####", "# # #", "# # #"],
        _ => ["", "", "", "", ""],
    }
}

/// Write digits, `%`, `h` and `m` three rows high. Returns the column after them.
pub(super) fn big(canvas: &mut Canvas, x: usize, y: usize, text: &str, color: Color) -> usize {
    let mut x = x;
    for c in text.chars() {
        let rows = digit(c);
        let on = |row: usize, column: usize| {
            rows.get(row)
                .is_some_and(|row| row.as_bytes()[column] == b'#')
        };
        for column in 0..rows[0].len() {
            for row in 0..BIG_HEIGHT {
                let glyph = match (on(row * 2, column), on(row * 2 + 1, column)) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => continue,
                };
                canvas.put(x + column, y + row, glyph, color);
            }
        }
        x += rows[0].len() + 1;
    }
    x
}

// ----- chart ------------------------------------------------------------------------------

/// Draw the course of a value from 0 to `top` as a line of braille dots over a faint field.
/// Each cell shows two samples.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(super) fn chart(canvas: &mut Canvas, area: Area, samples: &[Option<f64>], top: f64) {
    /// Bits of the dots in the left and right half of a braille character, from the bottom.
    const DOTS: [[u32; 4]; 2] = [[0x40, 0x04, 0x02, 0x01], [0x80, 0x20, 0x10, 0x08]];

    let dots = area.height * 4;
    let level = |i: usize| {
        let value = (*samples.get(i)?)?;
        Some(((value / top * dots as f64).round() as usize).clamp(1, dots))
    };
    for row in 0..area.height {
        let bottom = (area.height - 1 - row) * 4;
        let color = match (area.height - row) as f64 / area.height as f64 {
            height if height > 0.7 => ERROR,
            height if height > 0.4 => WARNING,
            height if height > 0.2 => SUCCESS,
            _ => LABEL,
        };
        for column in 0..area.width {
            let mut bits = 0;
            let mut line = false;
            for (half, half_dots) in DOTS.iter().enumerate() {
                let i = column * 2 + half;
                let Some(now) = level(i) else { continue };
                // Reach back to the sample before, so that steep parts stay connected.
                let before = i.checked_sub(1).and_then(level).unwrap_or(now);
                for (k, bit) in half_dots.iter().enumerate() {
                    let dot = bottom + k + 1;
                    if (now.min(before).max(2) - 1..=now.max(before)).contains(&dot) {
                        bits |= bit;
                        line = true;
                    } else if dot < now && half == 0 && k % 2 == 0 {
                        bits |= bit;
                    }
                }
            }
            if let Some(glyph) = char::from_u32(0x2800 + bits).filter(|_| bits > 0) {
                let color = if line { color } else { MUTED };
                canvas.put(area.x + column, area.y + row, glyph, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(canvas: Canvas) -> Vec<String> {
        canvas
            .into_lines()
            .iter()
            .map(|line| line.spans.iter().map(|span| span.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn long_names_are_cut() {
        assert_eq!(shorten("lid.bgcode", 10), "lid.bgcode");
        assert_eq!(shorten("lid.bgcode", 5), "lid.…");
        assert_eq!(shorten("lid", 0), "…");
        assert_eq!(shorten("蓋蓋蓋", 5), "蓋蓋…");
        assert_eq!(shorten("蓋蓋蓋", 4), "蓋…");
    }

    #[test]
    fn wide_characters_keep_the_columns_in_place() {
        let mut canvas = Canvas::new(8, 2);
        canvas.write(0, 0, &Line::of(TEXT, "蓋a"));
        canvas.put(6, 0, '|', TEXT);
        // No room for the second half.
        canvas.put(7, 1, '蓋', TEXT);
        assert_eq!(text(canvas), ["蓋a   |"]);
    }

    #[test]
    fn gaps_after_a_background_stay_plain() {
        let mut canvas = Canvas::new(4, 1);
        canvas.put(0, 0, 'a', Style::from(TEXT).on(TRACK));
        canvas.put(2, 0, 'b', Style::from(TEXT).on(TRACK));
        let lines = canvas.into_lines();
        let backgrounds: Vec<_> = lines[0].spans.iter().map(|s| s.style.bg).collect();
        assert_eq!(backgrounds, [Some(TRACK.into()), None, Some(TRACK.into())]);
    }

    #[test]
    fn numbers_are_three_rows_high() {
        let mut canvas = Canvas::new(8, 3);
        assert_eq!(big(&mut canvas, 0, 0, "4%", ACCENT.into()), 8);
        assert_eq!(text(canvas), ["█ █ ▀ █", "▀▀█ ▄▀", "  ▀ ▀ ▀"]);
    }

    #[test]
    fn a_chart_leaves_gaps_where_nothing_was_measured() {
        let mut canvas = Canvas::new(3, 1);
        let area = Area {
            x: 0,
            y: 0,
            width: 3,
            height: 1,
        };
        let samples = [Some(100.0), Some(100.0), None, None, Some(1.0), Some(500.0)];
        chart(&mut canvas, area, &samples, 100.0);
        assert_eq!(text(canvas), ["⡛ ⣸"]);
    }
}
