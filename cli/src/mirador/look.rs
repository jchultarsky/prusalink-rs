//! Arranges the panel for the space it has.
//!
//! The numbers and temperatures come first. The picture of the part is added when there is
//! still room, and a small panel gets a few plain lines.

use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use prusalink::models::PrinterStatus;

use super::canvas::{
    ACCENT, Area, BIG_HEIGHT, Canvas, Color, LABEL, Line, MUTED, Style, TEXT, TRACK, big, chart,
    shorten,
};
use super::picture::Picture;

/// Smaller panels show [`plain`] lines.
const MIN_COLUMNS: usize = 30;
const MIN_ROWS: usize = 6;

const GAP: usize = 4;
/// Width for the numbers when there is something next to them.
const FACTS: usize = 34;
/// Narrowest chart, with room for its heading.
const CHART: usize = 12;
const CHART_GAP: usize = 3;
const CHART_PAIR: usize = CHART * 2 + CHART_GAP;

/// What there is to show, in the order it is shown.
pub(super) struct Scene<'a> {
    pub(super) state: Line,
    /// Such as `64%` or `2h51m`.
    pub(super) number: Option<(String, Color)>,
    /// Next to the number.
    pub(super) notes: Vec<Line>,
    pub(super) file: Option<&'a str>,
    pub(super) progress: Option<f64>,
    /// The part, and how much of it is there in percent.
    pub(super) picture: Option<(&'a Picture, f64)>,
    pub(super) printer: &'a PrinterStatus,
    pub(super) history: &'a History,
    pub(super) now: SystemTime,
}

pub(super) fn draw(scene: &Scene, columns: usize, rows: usize) -> Vec<Line> {
    if columns < MIN_COLUMNS || rows < MIN_ROWS {
        return plain(scene, columns);
    }
    let mut canvas = Canvas::new(columns, rows);
    // One column stays free on each side.
    let area = Area {
        x: 1,
        y: 0,
        width: columns - 2,
        height: rows,
    };
    let complete = if rows >= 14 && columns < rows * 4 {
        scene.stacked(&mut canvas, area)
    } else {
        scene.side_by_side(&mut canvas, area)
    };
    if complete {
        canvas.into_lines()
    } else {
        plain(scene, columns)
    }
}

/// The panel without any drawings.
fn plain(scene: &Scene, columns: usize) -> Vec<Line> {
    let mut lines = vec![scene.state.clone()];
    if scene.progress.is_some()
        && let Some(note) = scene.notes.first()
    {
        lines[0] = lines[0].clone().and(TEXT, "  ");
        lines[0].spans.extend(note.spans.iter().cloned());
    }
    if let Some(file) = scene.file {
        lines.push(Line::of(TEXT, shorten(file, columns)));
    }
    if let Some(progress) = scene.progress {
        let filled = part_of(progress, columns);
        lines.push(
            Line::of(ACCENT, "━".repeat(filled))
                .and(TRACK, "─".repeat(columns.saturating_sub(filled))),
        );
    }
    lines.push(temperatures(scene.printer));
    lines
}

impl Scene<'_> {
    /// For wide panels. Returns whether everything important had room.
    fn side_by_side(&self, canvas: &mut Canvas, area: Area) -> bool {
        let brief = self.number.is_none() && self.file.is_none();
        let facts = if brief { CHART * 2 } else { FACTS };
        let mut rest = area.width.saturating_sub(facts + GAP);
        let pair_fits = |width: usize| width >= CHART_PAIR || (width >= CHART && area.height >= 6);
        if !pair_fits(rest) {
            let height = self.facts(canvas, area);
            if height >= area.height {
                return false;
            }
            canvas.write(
                area.x,
                area.height.min(height + 2) - 1,
                &temperatures(self.printer),
            );
            return true;
        }

        let mut x = area.x;
        if let Some((picture, percent)) = self.picture {
            let (width, _) = picture.fit(area.width / 3, area.height);
            let left = rest.saturating_sub(width + GAP);
            if left >= CHART_PAIR || (left >= CHART + 4 && area.height >= 8) {
                picture.draw(canvas, Area { x, width, ..area }, percent);
                x += width + GAP;
                rest = left;
            }
        }
        let height = self.facts_height();
        let y = if area.height >= 12 {
            (area.height - height) / 2
        } else {
            0
        };
        self.facts(
            canvas,
            Area {
                x,
                y,
                width: facts,
                height,
            },
        );
        x += facts + GAP;
        self.charts(
            canvas,
            Area {
                x,
                width: rest,
                ..area
            },
        );
        true
    }

    /// For tall panels.
    fn stacked(&self, canvas: &mut Canvas, area: Area) -> bool {
        /// With less height than this, a part is hard to recognize.
        const PICTURE: usize = 7;
        let facts = self.facts_height();
        let rest = area.height - facts - 1;
        let mut y = 0;
        let mut charts = rest;
        if let Some((picture, percent)) = self.picture {
            let wanted = (rest / 3).clamp(4, 8);
            if rest > wanted + PICTURE {
                let (_, height) = picture.fit(area.width, rest - wanted - 1);
                picture.draw(canvas, Area { height, ..area }, percent);
                y = height + 1;
                charts = rest - y;
            }
        }
        self.facts(canvas, Area { y, ..area });
        self.charts(
            canvas,
            Area {
                y: y + facts + 1,
                height: charts,
                ..area
            },
        );
        true
    }

    fn facts_height(&self) -> usize {
        1 + self.number.as_ref().map_or(0, |_| BIG_HEIGHT)
            + usize::from(self.file.is_some())
            + usize::from(self.progress.is_some())
    }

    /// State, number, file and progress. Returns the rows used.
    fn facts(&self, canvas: &mut Canvas, area: Area) -> usize {
        let Area { x, mut y, .. } = area;
        canvas.write(x, y, &self.state);
        y += 1;
        if let Some((number, color)) = &self.number {
            let end = big(canvas, x, y, number, *color) + 1;
            for (i, note) in self.notes.iter().take(BIG_HEIGHT).enumerate() {
                canvas.write(end, y + i, note);
            }
            y += BIG_HEIGHT;
        }
        if let Some(file) = self.file {
            canvas.write(x, y, &Line::of(TEXT, shorten(file, area.width)));
            y += 1;
        }
        if let Some(progress) = self.progress {
            // In half cells.
            let filled = part_of(progress, area.width * 2);
            for column in 0..area.width {
                let glyph = if filled == column * 2 + 1 {
                    '▌'
                } else if filled > column * 2 {
                    '█'
                } else {
                    ' '
                };
                let style = Style::from(ACCENT).on(TRACK);
                canvas.put(x + column, y, glyph, style);
            }
            y += 1;
        }
        y - area.y
    }

    fn charts(&self, canvas: &mut Canvas, area: Area) {
        let both = [
            Gauge {
                label: "NOZZLE",
                now: self.printer.temp_nozzle,
                target: self.printer.target_nozzle,
                top: 250.0,
                pick: |temperatures| temperatures.nozzle,
            },
            Gauge {
                label: "BED",
                now: self.printer.temp_bed,
                target: self.printer.target_bed,
                top: 100.0,
                pick: |temperatures| temperatures.bed,
            },
        ];
        let areas = if area.width >= CHART_PAIR {
            let width = (area.width - CHART_GAP) / 2;
            let x = area.x + area.width - width;
            [Area { width, ..area }, Area { x, width, ..area }]
        } else {
            let height = area.height / 2;
            let y = area.y + area.height - height;
            [Area { height, ..area }, Area { y, height, ..area }]
        };
        for (gauge, area) in both.iter().zip(areas) {
            gauge.draw(canvas, area, self.history, self.now);
        }
    }
}

struct Gauge {
    label: &'static str,
    now: Option<f64>,
    target: Option<f64>,
    /// End of the scale, unless it gets hotter than that.
    top: f64,
    pick: fn(&Temperatures) -> Option<f64>,
}

impl Gauge {
    fn draw(&self, canvas: &mut Canvas, area: Area, history: &History, now: SystemTime) {
        let value = self.now.map_or("–".into(), |now| format!("{now:.0}"));
        let heading = Line::of(Style::from(LABEL).bold(), self.label)
            .and(TEXT, " ")
            .and(Style::from(TEXT).bold(), value)
            .and(MUTED, "°C");
        canvas.write(area.x, area.y, &heading);
        if let Some(target) = self.target.filter(|target| *target > 0.0)
            && area.width >= CHART + 11
        {
            let target = Line::of(MUTED, format!("target {target:.0}"));
            canvas.write_right(area.x + area.width, area.y, &target);
        }
        let samples: Vec<_> = history
            .latest(area.width * 2, now)
            .map(|sample| sample.and_then(self.pick))
            .collect();
        let top = samples.iter().flatten().copied().fold(self.top, f64::max);
        let below = Area {
            y: area.y + 1,
            height: area.height.saturating_sub(1),
            ..area
        };
        chart(canvas, below, &samples, top);
    }
}

fn temperatures(printer: &PrinterStatus) -> Line {
    let one = |current: Option<f64>, target: Option<f64>| match (current, target) {
        (None, _) => "–".to_owned(),
        // Show the target only while it is still some way off.
        (Some(current), Some(target)) if target > 0.0 && (target - current).abs() >= 3.0 => {
            format!("{current:.0} → {target:.0} °C")
        }
        (Some(current), _) => format!("{current:.0} °C"),
    };
    Line::of(LABEL, "Nozzle ")
        .and(TEXT, one(printer.temp_nozzle, printer.target_nozzle))
        .and(LABEL, "  Bed ")
        .and(TEXT, one(printer.temp_bed, printer.target_bed))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn part_of(percent: f64, whole: usize) -> usize {
    (percent / 100.0 * whole as f64).round() as usize
}

// ----- history ----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Temperatures {
    nozzle: Option<f64>,
    bed: Option<f64>,
}

/// Temperatures of the past hours.
pub(super) struct History {
    /// How long a sample stands for the time after it, in steps.
    reach: u64,
    /// With the step they were measured in, oldest first.
    samples: VecDeque<(u64, Temperatures)>,
}

/// Time between two dots of a chart. Heating up and cooling down fit in a small one.
const STEP: Duration = Duration::from_secs(30);

/// Enough for the widest terminals.
const KEEP: usize = 1000;

impl History {
    /// `fresh_for` is how long a reading counts as current.
    pub(super) fn new(fresh_for: Duration) -> Self {
        Self {
            reach: fresh_for.as_secs().div_ceil(STEP.as_secs()),
            samples: VecDeque::new(),
        }
    }

    fn step(at: SystemTime) -> u64 {
        at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / STEP.as_secs()
    }

    pub(super) fn add(&mut self, printer: &PrinterStatus, at: SystemTime) {
        let step = Self::step(at);
        // The latest reading of a step counts. Later ones exist only if the clock was set back.
        while self.samples.back().is_some_and(|(last, _)| *last >= step) {
            self.samples.pop_back();
        }
        if self.samples.len() == KEEP {
            self.samples.pop_front();
        }
        let temperatures = Temperatures {
            nozzle: printer.temp_nozzle,
            bed: printer.temp_bed,
        };
        self.samples.push_back((step, temperatures));
    }

    /// The last `count` steps up to `now`, with `None` where nothing was measured.
    fn latest(&self, count: usize, now: SystemTime) -> impl Iterator<Item = Option<&Temperatures>> {
        let end = Self::step(now) + 1;
        let count = count as u64;
        (0..count).map(move |i| {
            let step = (end + i).checked_sub(count)?;
            let after = self.samples.partition_point(|(at, _)| *at <= step);
            let (at, temperatures) = self.samples.get(after.checked_sub(1)?)?;
            (step - at <= self.reach).then_some(temperatures)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_bridges_missed_updates_but_not_pauses() {
        let mut history = History::new(Duration::from_secs(40));
        let at = |step: u64| UNIX_EPOCH + STEP * u32::try_from(step).unwrap();
        let mut add = |step: u64, nozzle: f64| {
            let printer = serde_json::json!({"state": "IDLE", "temp_nozzle": nozzle});
            history.add(&serde_json::from_value(printer).unwrap(), at(step));
        };
        add(10, 1.0);
        add(10, 2.0);
        add(12, 3.0);
        add(17, 4.0);
        let nozzle: Vec<_> = history
            .latest(9, at(17))
            .map(|sample| sample.and_then(|sample| sample.nozzle))
            .collect();
        let two = Some(2.0);
        let three = Some(3.0);
        assert_eq!(
            nozzle,
            [None, two, two, three, three, three, None, None, Some(4.0)]
        );
    }
}
