//! `mirador`: a printer panel for the [Mirador](https://github.com/jchultarsky/mirador)
//! terminal dashboard.
//!
//! Mirador starts this command and exchanges JSON lines with it, as described in its
//! `docs/plugin-protocol.md` (version 1). The panel only reads from the printer.

mod canvas;
mod look;
mod picture;

use std::fmt::Write as _;
use std::io::{self, BufRead, IsTerminal};
use std::time::{Duration, SystemTime};

use clap::ArgMatches;
use prusalink::models::FileMetadata;
use prusalink::{Error, PrinterState, PrusaLink, Status};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use self::canvas::{ACCENT, ERROR, Line, MUTED, SUCCESS, TEXT, View, WARNING};
use self::look::{History, Scene};
use self::picture::Picture;
use crate::error::{CliError, Result};
use crate::settings;
use crate::ui::{self, clean};

const PROTOCOL: u16 = 1;

/// How often Mirador may ask for a redraw. The panel shows nothing finer than minutes.
const REFRESH_MS: u32 = 1000;

/// Longest wait between attempts while the printer doesn't answer, unless `--interval` is longer.
const MAX_RETRY: Duration = Duration::from_secs(60);

/// How much longer than the update interval a reading may be shown as current. Wi-Fi
/// printers drop out now and then, and one missed update shouldn't change the panel.
const GRACE: Duration = Duration::from_secs(30);

/// When a login lookup takes this long, the system is probably asking for permission.
const KEYCHAIN_PROMPT: Duration = Duration::from_secs(3);

// ----- protocol ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum FromMirador {
    Hello {
        protocol: u16,
    },
    Resize {
        columns: u16,
        #[serde(default)]
        rows: u16,
    },
    Tick,
    Shutdown,
    /// Focus, and input that this panel doesn't use.
    #[serde(other)]
    Other,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ToMirador<'a> {
    Ready {
        protocol: u16,
        title: &'a str,
        refresh_ms: u32,
    },
    Frame {
        revision: u64,
        #[serde(flatten)]
        view: &'a View,
    },
    Watch {
        text: &'a str,
    },
}

fn send(message: &ToMirador<'_>) -> Result<()> {
    let line = serde_json::to_string(message).expect("messages are plain data");
    ui::print(&format!("{line}\n"))
}

/// Read Mirador's messages on a thread of their own. A plain thread, because a pending read
/// on one of tokio's would keep the process from exiting.
fn listen() -> UnboundedReceiver<FromMirador> {
    let (tx, rx) = unbounded_channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            // The line itself stays out of the log: it can hold what the person typed.
            let message = serde_json::from_str(&line).unwrap_or_else(|_| {
                tracing::debug!("Ignored a message that can't be read");
                FromMirador::Other
            });
            if tx.send(message).is_err() {
                break;
            }
        }
    });
    rx
}

// ----- the command ------------------------------------------------------------------------

/// `prusalink mirador`
pub(crate) async fn run(args: &ArgMatches) -> Result<()> {
    if io::stdin().is_terminal() {
        return Err(
            CliError::new("This command is started by the Mirador dashboard, not by hand").hint(
                "Run `prusalink mirador --help` for the lines to add to Mirador's config. To \
                 follow a print here, use `prusalink monitor`.",
            ),
        );
    }

    let mut host = listen();
    match host.recv().await {
        Some(FromMirador::Hello { protocol: PROTOCOL }) => {}
        Some(FromMirador::Hello { protocol }) => {
            return Err(CliError::new(format!(
                "Mirador speaks version {protocol} of its panel protocol, but this command knows \
                 version {PROTOCOL}"
            ))
            .hint("Update prusalink or Mirador."));
        }
        _ => return Err(CliError::new("Mirador didn't introduce itself")),
    }
    // Mirador waits five seconds for this. Reading the keychain can take longer, because the
    // system may ask the person first, so that has to come later.
    send(&ToMirador::Ready {
        protocol: PROTOCOL,
        title: "Printer",
        refresh_ms: REFRESH_MS,
    })?;

    let interval = Duration::from_secs(*args.get_one::<u64>("interval").expect("has a default"));
    let mut panel = Panel::new(interval);
    let (tx, mut updates) = unbounded_channel();
    let polling = poll(args, interval, tx);
    tokio::pin!(polling);

    let mut shown = None;
    let mut revision = 0;
    loop {
        let view = panel.view(SystemTime::now());
        if shown.as_ref() != Some(&view) {
            revision += 1;
            send(&ToMirador::Frame {
                revision,
                view: &view,
            })?;
            shown = Some(view);
        }
        tokio::select! {
            message = host.recv() => match message {
                None | Some(FromMirador::Shutdown) => return Ok(()),
                Some(FromMirador::Resize { columns, rows }) => {
                    panel.columns = columns.into();
                    panel.rows = rows.into();
                }
                Some(_) => {}
            },
            Some(update) = updates.recv() => {
                if let Some(event) = panel.apply(update) {
                    send(&ToMirador::Watch { text: &event })?;
                }
            }
            error = &mut polling => return Err(error),
        }
    }
}

// ----- polling ----------------------------------------------------------------------------

enum Update {
    /// Looking up the login started, or ended (`None`).
    Login(Option<SystemTime>),
    Reading(Box<Reading>),
    /// Preview of the part in the reading before.
    Picture(Picture),
    Problem(Problem),
}

struct Reading {
    status: Status,
    /// Name of the file being printed.
    file: Option<String>,
    /// Filament it takes, such as `38 g PLA`.
    material: Option<String>,
    at: SystemTime,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Problem {
    Unreachable,
    Unauthorized,
    /// Something answered, but not with a status.
    BadAnswer,
}

impl From<&Error> for Problem {
    fn from(error: &Error) -> Self {
        match error {
            Error::Transport(_) => Self::Unreachable,
            Error::Unauthorized => Self::Unauthorized,
            _ => Self::BadAnswer,
        }
    }
}

/// Keep reading the printer's status. Only returns if there is no usable login.
async fn poll(args: &ArgMatches, interval: Duration, updates: UnboundedSender<Update>) -> CliError {
    let mut printer = None;
    let mut job = None;
    let mut wait = interval;
    loop {
        let client = if let Some(client) = printer.take() {
            client
        } else {
            let _ = updates.send(Update::Login(Some(SystemTime::now())));
            let client = match connect(args).await {
                Ok(client) => client,
                Err(e) => return e,
            };
            let _ = updates.send(Update::Login(None));
            client
        };
        let update = match read(&client, &mut job).await {
            Ok(reading) => {
                wait = interval;
                printer = Some(client);
                Update::Reading(Box::new(reading))
            }
            Err(e) => {
                tracing::debug!(error = %e, "Can't read the printer's status");
                wait = (wait * 2).min(MAX_RETRY.max(interval));
                // After a refused password, look up the login again: `prusalink login` may
                // have saved a new one.
                if !matches!(e, Error::Unauthorized) {
                    printer = Some(client);
                }
                Update::Problem(Problem::from(&e))
            }
        };
        // Fails only when the panel is closing.
        let _ = updates.send(update);
        if let Some(client) = &printer
            && let Some(known) = &mut job
            && let Some(picture) = known.picture(client).await
        {
            let _ = updates.send(Update::Picture(picture));
        }
        tokio::time::sleep(wait).await;
    }
}

async fn connect(args: &ArgMatches) -> Result<PrusaLink> {
    crate::connect(args, settings::resolve(args).await?)
}

/// The job whose file was looked up last.
struct KnownJob {
    id: Option<u64>,
    file: Option<String>,
    material: Option<String>,
    /// Link to the preview picture, until it was read.
    thumbnail: Option<String>,
}

impl KnownJob {
    /// The preview picture, once. The panel does without if there is none.
    async fn picture(&mut self, printer: &PrusaLink) -> Option<Picture> {
        let link = self.thumbnail.take()?;
        match printer.download_ref(&link).await {
            Ok(png) => {
                let picture = Picture::decode(&png);
                if picture.is_none() {
                    tracing::debug!("Can't use the preview picture");
                }
                picture
            }
            Err(e) => {
                tracing::debug!(error = %e, "Can't read the preview picture");
                if matches!(e, Error::Transport(_)) {
                    // Try again after the next reading.
                    self.thumbnail = Some(link);
                }
                None
            }
        }
    }
}

fn material(meta: &FileMetadata) -> Option<String> {
    let kind = meta.filament_type.as_deref().map(clean);
    match (meta.filament_used_g.filter(|grams| *grams > 0.0), kind) {
        (Some(grams), Some(kind)) => Some(format!("{grams:.0} g {kind}")),
        (Some(grams), None) => Some(format!("{grams:.0} g")),
        (None, kind) => kind,
    }
}

async fn read(printer: &PrusaLink, known: &mut Option<KnownJob>) -> prusalink::Result<Reading> {
    let status = printer.status().await?;
    match &status.job {
        None => *known = None,
        // The status doesn't include the file, so ask for it once per job.
        Some(job) if known.as_ref().is_none_or(|known| known.id != job.id) => {
            *known = match printer.job().await {
                Ok(current) => current.map(|current| {
                    let file = current.file.as_ref();
                    KnownJob {
                        id: job.id,
                        file: current.display_name().map(clean),
                        material: file.and_then(|f| material(f.meta.as_ref()?)),
                        thumbnail: file.and_then(|f| f.refs.as_ref()?.thumbnail.clone()),
                    }
                }),
                Err(e) => {
                    tracing::debug!(error = %e, "Can't read the job's name");
                    None
                }
            };
        }
        Some(_) => {}
    }
    Ok(Reading {
        status,
        file: known.as_ref().and_then(|known| known.file.clone()),
        material: known.as_ref().and_then(|known| known.material.clone()),
        at: SystemTime::now(),
    })
}

// ----- the panel --------------------------------------------------------------------------

/// The latest print, which stays on the panel until the next one.
struct Print {
    id: Option<u64>,
    file: Option<String>,
    material: Option<String>,
    picture: Option<Picture>,
    /// In percent.
    progress: Option<f64>,
    /// Printing time so far, in seconds.
    spent: Option<u64>,
    /// How it ended, and when if that was seen.
    outcome: Option<PrinterState>,
    ended: Option<SystemTime>,
}

struct Panel {
    columns: usize,
    rows: usize,
    /// How long a reading counts as current.
    fresh_for: Duration,
    reading: Option<Box<Reading>>,
    /// When looking up the login started, while that goes on.
    login: Option<SystemTime>,
    /// Why the latest attempt failed, if it did.
    problem: Option<Problem>,
    /// The print that was seen running, for reporting its end.
    running: Option<String>,
    print: Option<Print>,
    history: History,
}

impl Panel {
    fn new(interval: Duration) -> Self {
        let fresh_for = interval + GRACE;
        Self {
            columns: 40,
            rows: 0,
            fresh_for,
            reading: None,
            login: None,
            problem: None,
            running: None,
            print: None,
            history: History::new(fresh_for),
        }
    }

    /// Take in news from the printer. Returns what to write to the Watch Log, if a print ended.
    fn apply(&mut self, update: Update) -> Option<String> {
        let reading = match update {
            Update::Login(since) => {
                self.login = since;
                return None;
            }
            Update::Problem(problem) => {
                self.problem = Some(problem);
                return None;
            }
            Update::Picture(picture) => {
                if let Some(print) = &mut self.print {
                    print.picture = Some(picture);
                }
                return None;
            }
            Update::Reading(reading) => reading,
        };
        self.problem = None;
        self.history.add(&reading.status.printer, reading.at);
        self.remember_print(&reading);
        let state = reading.status.printer.state;
        let file = reading.file.clone();
        self.reading = Some(reading);

        if state.has_active_job() {
            let name = file.or(self.running.take());
            self.running = Some(name.unwrap_or_else(|| "The print".into()));
            return None;
        }
        let ending = match state {
            PrinterState::Finished => "finished",
            PrinterState::Stopped => "was stopped",
            PrinterState::Error => "failed: the printer reports an error",
            PrinterState::Idle | PrinterState::Ready => "is no longer printing",
            // Such as waiting for filament. The print may go on.
            _ => return None,
        };
        self.running.take().map(|name| format!("{name} {ending}"))
    }

    /// Call before `running` changes.
    fn remember_print(&mut self, reading: &Reading) {
        let state = reading.status.printer.state;
        if let Some(job) = &reading.status.job {
            if self.print.as_ref().is_none_or(|print| print.id != job.id) {
                self.print = Some(Print {
                    id: job.id,
                    file: None,
                    material: None,
                    picture: None,
                    progress: None,
                    spent: None,
                    outcome: None,
                    ended: None,
                });
            }
            let print = self.print.as_mut().expect("set above");
            print.file = reading.file.clone().or(print.file.take());
            print.material = reading.material.clone().or(print.material.take());
            print.progress = progress(&reading.status).or(print.progress);
            print.spent = job.time_printing.or(print.spent);
        }
        if let Some(print) = &mut self.print
            && has_ended(state)
        {
            if self.running.is_some() {
                print.ended = Some(reading.at);
            }
            if !matches!(state, PrinterState::Idle | PrinterState::Ready) {
                print.outcome = Some(state);
            }
        }
    }

    fn view(&self, now: SystemTime) -> View {
        // Only the keychain takes this long, when the system asks the person first. Its
        // window is easy to miss behind a full-screen terminal.
        if let Some(since) = self.login
            && now.duration_since(since).unwrap_or_default() >= KEYCHAIN_PROMPT
        {
            return View {
                counter: None,
                lines: vec![
                    Line::of(WARNING, "Waiting for the keychain").bold(),
                    Line::of(MUTED, "Look for a window that asks for access to it."),
                ],
            };
        }
        let Some(reading) = &self.reading else {
            return View {
                counter: None,
                lines: self.problem.map_or_else(
                    || vec![Line::of(MUTED, "Connecting to the printer")],
                    explain,
                ),
            };
        };
        // The wall clock, because `Instant` stands still while a Mac sleeps.
        let age = now.duration_since(reading.at).unwrap_or_default();
        if age <= self.fresh_for && self.problem != Some(Problem::Unauthorized) {
            return self.current(reading, now);
        }

        // Don't let old numbers pass for current ones.
        let mut lines = self
            .problem
            .map_or_else(|| vec![Line::of(MUTED, "Waiting for the printer")], explain);
        let mut last = format!(
            "Last seen {}: {}",
            ago(age),
            reading.status.printer.state.to_string().to_lowercase()
        );
        if reading.status.printer.state.has_active_job()
            && let Some(progress) = progress(&reading.status)
        {
            let _ = write!(last, ", {progress:.0}%");
        }
        lines.push(Line::of(MUTED, last));
        View {
            counter: None,
            lines,
        }
    }

    fn current(&self, reading: &Reading, now: SystemTime) -> View {
        let printer = &reading.status.printer;
        let color = state_color(printer.state);
        let mut scene = Scene {
            state: Line::of(color, format!("● {}", printer.state)).bold(),
            number: None,
            notes: Vec::new(),
            file: None,
            progress: None,
            picture: None,
            printer,
            history: &self.history,
            now,
        };
        let Some(print) = &self.print else {
            return View {
                counter: None,
                lines: look::draw(&scene, self.columns, self.rows),
            };
        };
        scene.file = print.file.as_deref();
        let percent = print.progress.unwrap_or_default();
        let mut counter = None;
        if let Some(job) = &reading.status.job
            && !has_ended(printer.state)
        {
            if let Some(left) = job.time_remaining.filter(|left| *left > 0) {
                scene
                    .notes
                    .push(Line::of(TEXT, format!("{} left", minutes(left))));
                if printer.state == PrinterState::Printing {
                    let end = clock(reading.at + Duration::from_secs(left));
                    scene.notes.extend(end.map(|end| Line::of(MUTED, end)));
                }
            }
            if let Some(progress) = progress(&reading.status) {
                counter = Some(format!("{progress:.0}%"));
                scene.number = Some((format!("{progress:.0}%"), color.into()));
                scene.progress = Some(progress);
            }
            scene.picture = print.picture.as_ref().map(|picture| (picture, percent));
        } else {
            if let Some(ended) = print.ended {
                let ended = ago(now.duration_since(ended).unwrap_or_default());
                scene.state = scene.state.and(MUTED, format!("  {ended}"));
            }
            let cut_short = matches!(
                print.outcome,
                Some(PrinterState::Stopped | PrinterState::Error)
            );
            let note = if cut_short {
                scene.number = Some((format!("{percent:.0}%"), color.into()));
                "printed"
            } else {
                let spent = print.spent.filter(|spent| *spent > 0);
                scene.number = spent.map(|spent| (duration(spent), color.into()));
                "print time"
            };
            scene.notes.push(Line::of(MUTED, note));
            let percent = if cut_short { percent } else { 100.0 };
            scene.picture = print.picture.as_ref().map(|picture| (picture, percent));
        }
        let material = print.material.as_deref();
        scene.notes.extend(material.map(|m| Line::of(MUTED, m)));
        View {
            counter,
            lines: look::draw(&scene, self.columns, self.rows),
        }
    }
}

fn explain(problem: Problem) -> Vec<Line> {
    let (color, headline, hint) = match problem {
        Problem::Unreachable => (
            MUTED,
            "Not reachable",
            "It may be off, or on another network.",
        ),
        Problem::Unauthorized => (
            ERROR,
            "Password refused",
            "Run `prusalink login` in a terminal.",
        ),
        Problem::BadAnswer => (
            WARNING,
            "Unexpected answer",
            "It may be starting up, or another device has its address.",
        ),
    };
    vec![Line::of(color, headline).bold(), Line::of(MUTED, hint)]
}

fn has_ended(state: PrinterState) -> bool {
    state.can_start_print() || state == PrinterState::Error
}

fn state_color(state: PrinterState) -> &'static str {
    match state {
        PrinterState::Printing | PrinterState::Busy => ACCENT,
        PrinterState::Finished => SUCCESS,
        PrinterState::Paused | PrinterState::Attention => WARNING,
        PrinterState::Error => ERROR,
        _ => TEXT,
    }
}

/// Progress in percent, rounded down so that 100% means done.
fn progress(status: &Status) -> Option<f64> {
    let progress = status.job.as_ref()?.progress?;
    Some(progress.clamp(0.0, 100.0).floor())
}

/// A duration in whole minutes, so that the panel doesn't change all the time.
fn minutes(secs: u64) -> String {
    match (secs / 3600, secs % 3600 / 60) {
        (0, 0) => "<1m".into(),
        (0, m) => format!("{m}m"),
        (h, m) => format!("{h}h {m:02}m"),
    }
}

/// A duration for the big digits.
fn duration(secs: u64) -> String {
    match (secs / 3600, secs % 3600 / 60) {
        (0, m) => format!("{}m", m.max(1)),
        (h, m) => format!("{h}h{m:02}m"),
    }
}

/// When a print will be done, in local time.
fn clock(at: SystemTime) -> Option<String> {
    let at = jiff::ZonedDateTime::try_from(at).ok()?;
    Some(at.strftime("done at %H:%M").to_string())
}

fn ago(age: Duration) -> String {
    match age.as_secs() {
        secs @ 0..86_400 => format!("{} ago", minutes(secs)),
        secs => format!("{}d ago", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const INTERVAL: Duration = Duration::from_secs(10);

    fn reading(state: &str) -> Update {
        let status = json!({
            "printer": {"state": state, "temp_nozzle": 120.4, "target_nozzle": 215.0,
                        "temp_bed": 59.8, "target_bed": 60.0},
            "job": {"id": 7, "progress": 42.7, "time_remaining": 3725}
        });
        Update::Reading(Box::new(Reading {
            status: serde_json::from_value(status).unwrap(),
            file: Some("lid.bgcode".into()),
            material: Some("38 g PLA".into()),
            at: SystemTime::UNIX_EPOCH,
        }))
    }

    fn text(panel: &Panel, age: u64) -> Vec<String> {
        let view = panel.view(SystemTime::UNIX_EPOCH + Duration::from_secs(age));
        let line = |line: &Line| line.spans.iter().map(|s| s.text.as_str()).collect();
        view.lines.iter().map(line).collect()
    }

    #[test]
    fn a_print_is_shown_in_four_lines() {
        let mut panel = Panel::new(INTERVAL);
        panel.columns = 10;
        assert_eq!(panel.apply(reading("PRINTING")), None);
        assert_eq!(
            text(&panel, 0),
            [
                "● Printing  1h 02m left",
                "lid.bgcode",
                "━━━━──────",
                "Nozzle 120 → 215 °C  Bed 60 °C"
            ]
        );
        assert_eq!(
            panel.view(SystemTime::UNIX_EPOCH).counter.as_deref(),
            Some("42%")
        );
    }

    #[test]
    fn a_finished_print_has_no_progress() {
        let mut panel = Panel::new(INTERVAL);
        panel.apply(reading("FINISHED"));
        assert_eq!(text(&panel, 0)[..2], ["● Finished", "lid.bgcode"]);
        assert_eq!(panel.view(SystemTime::UNIX_EPOCH).counter, None);
    }

    #[test]
    fn a_missed_update_changes_nothing_but_old_numbers_go_away() {
        let mut panel = Panel::new(INTERVAL);
        panel.apply(reading("PRINTING"));
        let before = text(&panel, 0);
        panel.apply(Update::Problem(Problem::Unreachable));
        assert_eq!(text(&panel, 40), before);
        assert_eq!(
            text(&panel, 720),
            [
                "Not reachable",
                "It may be off, or on another network.",
                "Last seen 12m ago: printing, 42%"
            ]
        );
        assert_eq!(
            panel.view(SystemTime::UNIX_EPOCH + INTERVAL * 60).counter,
            None
        );
    }

    #[test]
    fn numbers_from_before_a_sleep_are_not_current() {
        let mut panel = Panel::new(INTERVAL);
        panel.apply(reading("IDLE"));
        assert_eq!(
            text(&panel, 200_000),
            ["Waiting for the printer", "Last seen 2d ago: idle"]
        );
    }

    #[test]
    fn a_refused_password_shows_at_once() {
        let mut panel = Panel::new(INTERVAL);
        panel.apply(reading("IDLE"));
        panel.apply(Update::Problem(Problem::Unauthorized));
        assert_eq!(text(&panel, 0)[0], "Password refused");
    }

    #[test]
    fn the_end_of_a_print_is_reported_once() {
        for (end, event) in [
            ("FINISHED", "lid.bgcode finished"),
            ("STOPPED", "lid.bgcode was stopped"),
            ("ERROR", "lid.bgcode failed: the printer reports an error"),
            ("IDLE", "lid.bgcode is no longer printing"),
        ] {
            let mut panel = Panel::new(INTERVAL);
            // A print that ended before the panel started is old news.
            assert_eq!(panel.apply(reading(end)), None);
            assert_eq!(panel.apply(reading("PRINTING")), None);
            assert_eq!(panel.apply(reading("ATTENTION")), None);
            assert_eq!(panel.apply(Update::Problem(Problem::Unreachable)), None);
            assert_eq!(panel.apply(reading(end)).as_deref(), Some(event));
            assert_eq!(panel.apply(reading(end)), None);
        }
    }

    #[test]
    fn a_slow_login_points_to_the_keychain() {
        let mut panel = Panel::new(INTERVAL);
        panel.apply(Update::Login(Some(SystemTime::UNIX_EPOCH)));
        assert_eq!(text(&panel, 2), ["Connecting to the printer"]);
        assert_eq!(text(&panel, 3)[0], "Waiting for the keychain");
        panel.apply(Update::Login(None));
        assert_eq!(text(&panel, 3), ["Connecting to the printer"]);
    }

    /// A panel that has followed a whole print, or most of one.
    fn after(state: &str, picture: bool) -> (Panel, SystemTime) {
        let mut panel = Panel::new(INTERVAL);
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mut now = start;
        let steps = 120_u32;
        for step in 0..=steps {
            now = start + step * Duration::from_secs(30);
            let done = step == steps && state != "PRINTING";
            let printing = f64::from(step.min(20)) / 20.0;
            let status = json!({
                "printer": {"state": if done { state } else { "PRINTING" },
                            "temp_nozzle": 20.0 + 195.0 * printing, "target_nozzle": 215.0,
                            "temp_bed": 20.0 + 40.0 * printing, "target_bed": 60.0},
                "job": {"id": 7, "progress": 64.0, "time_remaining": 3725,
                        "time_printing": 10_300}
            });
            panel.apply(Update::Reading(Box::new(Reading {
                status: serde_json::from_value(status).unwrap(),
                file: Some("buddy-camera-riser-v3.bgcode".into()),
                material: Some("38 g PLA".into()),
                at: now,
            })));
            if step == 0 && picture {
                let picture = Picture::decode(&picture::tests::png(8, 10)).unwrap();
                panel.apply(Update::Picture(picture));
            }
        }
        (panel, now)
    }

    fn drawn(panel: &mut Panel, columns: usize, rows: usize, now: SystemTime) -> String {
        (panel.columns, panel.rows) = (columns, rows);
        let view = panel.view(now);
        assert!(
            view.lines.len() <= rows.max(4),
            "{columns}x{rows}: too high"
        );
        let mut text = String::new();
        for line in &view.lines {
            // Mirador would wrap a longer line, and tear the drawing apart.
            let drawing = rows >= 6 && columns >= 30;
            assert!(
                !drawing || line.width() <= columns,
                "{columns}x{rows}: too wide"
            );
            for span in &line.spans {
                text.push_str(&span.text);
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn every_size_shows_the_facts() {
        for state in ["PRINTING", "FINISHED", "STOPPED", "IDLE"] {
            let (mut panel, now) = after(state, true);
            for columns in (1..135).step_by(3) {
                for rows in 1..32 {
                    let text = drawn(&mut panel, columns, rows, now).to_lowercase();
                    let size = format!("{columns}x{rows}:\n{text}");
                    assert!(text.contains(&state.to_lowercase()), "{size}");
                    assert!(text.contains("215"), "{size}");
                    assert!(text.contains("60"), "{size}");
                    if columns >= 30 {
                        assert!(text.contains("buddy-camera-riser-v3"), "{size}");
                    }
                    if columns >= 30 && state == "PRINTING" {
                        assert!(text.contains("1h 02m left"), "{size}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_picture_gives_way_to_the_temperatures() {
        let (mut with, now) = after("PRINTING", true);
        let (mut without, _) = after("PRINTING", false);
        // Wide and tall panels have room for it.
        for (columns, rows) in [(118, 8), (44, 27)] {
            let picture = drawn(&mut with, columns, rows, now);
            assert_ne!(picture, drawn(&mut without, columns, rows, now));
            assert!(picture.contains("NOZZLE 215°C"), "{picture}");
        }
        for (columns, rows) in [(60, 9), (44, 14)] {
            let charts = drawn(&mut with, columns, rows, now);
            assert_eq!(charts, drawn(&mut without, columns, rows, now));
            assert!(charts.contains("NOZZLE 215°C"), "{charts}");
        }
    }

    #[test]
    fn the_last_print_stays_until_the_next_one() {
        let (mut panel, end) = after("FINISHED", true);
        let mut reading = |state: &str, job: Option<u64>, minutes: u64| {
            let at = end + Duration::from_secs(minutes * 60);
            let status = json!({"printer": {"state": state, "temp_nozzle": 30.0},
                                "job": job.map(|id| json!({"id": id, "progress": 1.0}))});
            panel.apply(Update::Reading(Box::new(Reading {
                status: serde_json::from_value(status).unwrap(),
                file: job.map(|_| "lid.bgcode".into()),
                material: None,
                at,
            })));
            drawn(&mut panel, 118, 8, at)
        };
        let idle = reading("IDLE", None, 125);
        assert!(idle.contains("● Idle  2h 05m ago"), "{idle}");
        assert!(idle.contains("print time"), "{idle}");
        assert!(idle.contains("38 g PLA"), "{idle}");
        assert!(idle.contains("buddy-camera-riser-v3.bgcode"), "{idle}");
        let next = reading("PRINTING", Some(8), 126);
        assert!(next.contains("lid.bgcode"), "{next}");
        assert!(!next.contains("38 g PLA"), "{next}");
    }

    #[test]
    fn an_idle_printer_without_a_print_shows_its_temperatures() {
        let mut panel = Panel::new(INTERVAL);
        let status = json!({"printer": {"state": "IDLE", "temp_nozzle": 21.2, "temp_bed": 21.1}});
        panel.apply(Update::Reading(Box::new(Reading {
            status: serde_json::from_value(status).unwrap(),
            file: None,
            material: None,
            at: SystemTime::UNIX_EPOCH,
        })));
        for (columns, rows) in [(96, 13), (44, 27), (30, 6), (20, 4)] {
            let text = drawn(&mut panel, columns, rows, SystemTime::UNIX_EPOCH);
            assert!(text.contains("● Idle"), "{text}");
            assert!(text.contains("21"), "{text}");
        }
    }

    #[test]
    fn durations_fit_the_big_digits() {
        assert_eq!(duration(20), "1m");
        assert_eq!(duration(2880), "48m");
        assert_eq!(duration(10_300), "2h51m");
    }
    //DUMP
}
