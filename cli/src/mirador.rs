//! `mirador`: a printer panel for the [Mirador](https://github.com/jchultarsky/mirador)
//! terminal dashboard.
//!
//! Mirador starts this command and exchanges JSON lines with it, as described in its
//! `docs/plugin-protocol.md` (version 1). The panel only reads from the printer.
//!
//! Given enough room, the panel draws the model as it grows. For that it loads the print file
//! once per job, because many files have no preview picture, and a preview couldn't show the
//! layers that are done.

mod canvas;
mod gcode;
mod model;
mod store;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{self, BufRead, IsTerminal};
use std::ops::Range;
use std::time::{Duration, SystemTime};

use clap::ArgMatches;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use prusalink::models::{JobFile, PrinterStatus};
use prusalink::{Error, PrinterState, PrusaLink, Status};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;

use crate::error::{CliError, Context, Result};
use crate::settings;
use crate::ui::{self, clean};
use canvas::Canvas;
use model::{Model, Picture};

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

/// Time allowed for loading a print file. A MINI sends about 100 KB per second.
const FILE_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// Larger print files are not loaded.
const MAX_FILE: u64 = 100 << 20;

/// How often to try loading a print file, and how long to wait in between.
const FILE_ATTEMPTS: u32 = 3;
const FILE_RETRY: Duration = Duration::from_secs(120);

/// Widest picture in columns. The model has no more detail to show.
const MAX_PICTURE: usize = 90;

/// How far back the temperature graphs go.
const HISTORY: Duration = Duration::from_secs(3600);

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

/// What the panel shows.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
struct View {
    #[serde(skip_serializing_if = "Option::is_none")]
    counter: Option<String>,
    lines: Vec<Line>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
struct Line {
    spans: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Span {
    text: String,
    fg: Cow<'static, str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bg: Option<String>,
    bold: bool,
}

impl Line {
    fn of(fg: &'static str, text: impl Into<String>) -> Self {
        Self::default().and(fg, text)
    }

    fn and(mut self, fg: &'static str, text: impl Into<String>) -> Self {
        self.spans.push(Span {
            text: text.into(),
            fg: fg.into(),
            bg: None,
            bold: false,
        });
        self
    }

    fn bold(mut self) -> Self {
        for span in &mut self.spans {
            span.bold = true;
        }
        self
    }
}

const TEXT: &str = "theme:text";
const MUTED: &str = "theme:muted";
const LABEL: &str = "theme:label";
const ACCENT: &str = "theme:accent";
const SUCCESS: &str = "theme:success";
const WARNING: &str = "theme:warning";
const ERROR: &str = "theme:error";
const TRACK: &str = "theme:track";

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
    panel.exact_colors =
        std::env::var("COLORTERM").is_ok_and(|v| matches!(v.as_str(), "truecolor" | "24bit"));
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
                    (panel.columns, panel.rows) = (columns.into(), rows.into());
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
    Problem(Problem),
    /// The printer's address, and what was kept about it from earlier runs.
    Printer(String, Option<Box<store::Kept>>),
    /// It is a MINI, so there is a drawing of it.
    Mini,
    /// The model of a print file, unless the file has none.
    Model(Source, Option<Box<Model>>),
}

/// A print file on the printer.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Source {
    path: String,
    size: Option<u64>,
    modified: Option<i64>,
    /// Link to the file's contents.
    download: Option<String>,
}

impl From<&JobFile> for Source {
    fn from(file: &JobFile) -> Self {
        Self {
            path: format!("{}/{}", file.path, file.name),
            size: file.size,
            modified: file.m_timestamp,
            download: file.refs.as_ref().and_then(|refs| refs.download.clone()),
        }
    }
}

/// The print that is running or ended last.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct LastPrint {
    source: Option<Source>,
    /// Name of the file.
    name: String,
    /// Progress in percent.
    percent: f64,
    /// Seconds it has been printing.
    took: Option<u64>,
    /// How it ended, such as "finished", and when in Unix seconds, if the panel saw it.
    outcome: String,
    ended: Option<i64>,
}

struct Reading {
    status: Status,
    /// Name of the file being printed.
    file: Option<String>,
    source: Option<Source>,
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
    let mut files = None;
    let mut loading: Option<(Source, JoinHandle<()>)> = None;
    let mut asked = false;
    loop {
        let client = if let Some(client) = printer.take() {
            client
        } else {
            let _ = updates.send(Update::Login(Some(SystemTime::now())));
            let client = match connect(args).await {
                Ok((client, patient)) => {
                    if files.is_none() {
                        let kept = restore(&client, &updates).await;
                        // Not to be loaded again.
                        loading = kept.map(|source| (source, tokio::spawn(async {})));
                    }
                    files = Some(patient);
                    client
                }
                Err(e) => return e,
            };
            let _ = updates.send(Update::Login(None));
            client
        };
        let update = match read(&client, &mut job).await {
            Ok(reading) => {
                wait = interval;
                if !asked {
                    asked = true;
                    let info = client.info().await.ok();
                    let name = info.and_then(|info| info.hostname);
                    if name.is_some_and(|name| name.to_lowercase().contains("mini")) {
                        let _ = updates.send(Update::Mini);
                    }
                }
                if let Some(source) = &reading.source
                    && loading.as_ref().is_none_or(|(loaded, _)| loaded != source)
                    && let Some(files) = &files
                {
                    if let Some((_, task)) = loading.take() {
                        task.abort();
                    }
                    let task = load_model(files.clone(), source.clone(), updates.clone());
                    loading = Some((source.clone(), tokio::spawn(task)));
                }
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
        tokio::time::sleep(wait).await;
    }
}

/// A client for quick requests, and a patient one for print files.
async fn connect(args: &ArgMatches) -> Result<(PrusaLink, PrusaLink)> {
    let settings = settings::resolve(args).await?;
    let files = PrusaLink::builder(settings.url.clone())
        .auth(settings.auth.clone())
        .timeout(FILE_TIMEOUT)
        .user_agent(concat!("prusalink-cli/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Can't use this printer address")?;
    Ok((crate::connect(args, settings)?, files))
}

/// Report what is known from earlier runs. Returns the file whose model is there.
async fn restore(client: &PrusaLink, updates: &UnboundedSender<Update>) -> Option<Source> {
    let address = client.base_url().to_string();
    let printer = address.clone();
    let kept = tokio::task::spawn_blocking(move || store::load(&store::path(&printer)?, &printer))
        .await
        .ok()
        .flatten();
    let source = kept
        .as_ref()
        .and_then(|(_, model)| Some(model.as_ref()?.0.clone()));
    let _ = updates.send(Update::Printer(address, kept.map(Box::new)));
    source
}

/// Load a print file and make a model of it.
async fn load_model(printer: PrusaLink, source: Source, updates: UnboundedSender<Update>) {
    let Some(link) = &source.download else { return };
    if source.size.is_some_and(|size| size > MAX_FILE) {
        tracing::debug!("The print file is too large for a picture");
        return;
    }
    for attempt in 1..=FILE_ATTEMPTS {
        match printer.download_ref(link).await {
            Ok(file) => {
                let model =
                    tokio::task::spawn_blocking(move || Model::new(&gcode::read(&file))).await;
                let model = model.ok().flatten().map(Box::new);
                let _ = updates.send(Update::Model(source, model));
                return;
            }
            Err(e) => tracing::debug!(error = %e, attempt, "Can't load the print file"),
        }
        tokio::time::sleep(FILE_RETRY).await;
    }
}

/// The job whose name was looked up last.
struct KnownJob {
    id: Option<u64>,
    file: Option<String>,
    source: Option<Source>,
}

async fn read(printer: &PrusaLink, known: &mut Option<KnownJob>) -> prusalink::Result<Reading> {
    let status = printer.status().await?;
    match &status.job {
        None => *known = None,
        // The status doesn't include the file name, so ask for it once per job.
        Some(job) if known.as_ref().is_none_or(|known| known.id != job.id) => {
            *known = match printer.job().await {
                Ok(current) => current.map(|current| KnownJob {
                    id: job.id,
                    file: current.display_name().map(clean),
                    source: current.file.as_ref().map(Source::from),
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
        source: known.as_ref().and_then(|known| known.source.clone()),
        at: SystemTime::now(),
    })
}

// ----- the panel --------------------------------------------------------------------------

struct Panel {
    columns: usize,
    rows: usize,
    /// The terminal shows any color, not only 256.
    exact_colors: bool,
    /// How long a reading counts as current.
    fresh_for: Duration,
    reading: Option<Box<Reading>>,
    /// When looking up the login started, while that goes on.
    login: Option<SystemTime>,
    /// Why the latest attempt failed, if it did.
    problem: Option<Problem>,
    /// The print that was seen running, for reporting its end.
    running: Option<String>,
    /// The printer's address, once known.
    printer: Option<String>,
    mini: bool,
    last: Option<LastPrint>,
    model: Option<(Source, Model)>,
    temperatures: VecDeque<Temperatures>,
    /// The latest picture of the model, with its size and level.
    picture: RefCell<Option<([usize; 3], Picture)>>,
}

struct Temperatures {
    at: SystemTime,
    nozzle: Option<f64>,
    bed: Option<f64>,
}

impl Panel {
    fn new(interval: Duration) -> Self {
        Self {
            columns: 40,
            rows: 0,
            exact_colors: true,
            fresh_for: interval + GRACE,
            reading: None,
            login: None,
            problem: None,
            running: None,
            printer: None,
            mini: false,
            last: None,
            model: None,
            temperatures: VecDeque::new(),
            picture: RefCell::new(None),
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
            Update::Printer(address, kept) => {
                self.printer = Some(address);
                if let Some(kept) = kept {
                    (self.last, self.model) = (Some(kept.0), kept.1);
                }
                return None;
            }
            Update::Mini => {
                self.mini = true;
                return None;
            }
            Update::Model(source, model) => {
                self.picture.replace(None);
                self.model = model.map(|model| (source, *model));
                self.keep();
                return None;
            }
            Update::Reading(reading) => reading,
        };
        self.problem = None;
        let state = reading.status.printer.state;
        let file = reading.file.clone();
        self.remember(&reading);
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
        let name = self.running.take()?;
        if let Some(last) = &mut self.last {
            last.outcome = match state {
                PrinterState::Finished => "finished",
                PrinterState::Stopped => "stopped",
                PrinterState::Error => "failed",
                _ => "ended",
            }
            .into();
            last.ended = Some(Timestamp::now().as_second());
            if state == PrinterState::Finished {
                last.percent = 100.0;
            }
        }
        self.keep();
        Some(format!("{name} {ending}"))
    }

    /// Note the temperatures and the running print.
    fn remember(&mut self, reading: &Reading) {
        let printer = &reading.status.printer;
        self.temperatures.push_back(Temperatures {
            at: reading.at,
            nozzle: printer.temp_nozzle,
            bed: printer.temp_bed,
        });
        let old = |t: &Temperatures| {
            let age = reading.at.duration_since(t.at);
            age.is_ok_and(|age| age > HISTORY + GRACE)
        };
        while self.temperatures.front().is_some_and(old) {
            self.temperatures.pop_front();
        }

        let (true, Some(job)) = (printer.state.has_active_job(), &reading.status.job) else {
            return;
        };
        let continues =
            self.running.is_some() || self.last.as_ref().is_some_and(|l| l.ended.is_none());
        let same = self
            .last
            .as_ref()
            .is_some_and(|l| l.source == reading.source);
        if !(continues && same) {
            self.last = Some(LastPrint {
                source: reading.source.clone(),
                ..LastPrint::default()
            });
        }
        if let Some(last) = &mut self.last {
            if let Some(name) = &reading.file {
                last.name.clone_from(name);
            }
            last.percent = job.progress.unwrap_or(last.percent);
            last.took = job.time_printing.or(last.took);
        }
        if !(continues && same) {
            self.keep();
        }
    }

    /// Save the last print for the next run.
    fn keep(&self) {
        if let (Some(printer), Some(last)) = (&self.printer, &self.last)
            && let Some(path) = store::path(printer)
        {
            let model = self.model.as_ref().map(|(source, model)| (source, model));
            store::save(&path, printer, last, model);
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
        if let Some(view) = self.large(reading, now) {
            return view;
        }
        let printer = &reading.status.printer;
        let mut view = View {
            counter: None,
            lines: vec![
                Line::of(state_color(printer.state), format!("● {}", printer.state)).bold(),
            ],
        };
        if let Some(job) = &reading.status.job {
            let running = !has_ended(printer.state);
            if running && let Some(left) = job.time_remaining.filter(|left| *left > 0) {
                view.lines[0].spans.push(Span {
                    text: format!("  {} left", minutes(left)),
                    fg: TEXT.into(),
                    bg: None,
                    bold: false,
                });
            }
            if let Some(file) = &reading.file {
                view.lines.push(Line::of(TEXT, shorten(file, self.columns)));
            }
            if running && let Some(progress) = progress(&reading.status) {
                view.counter = Some(format!("{progress:.0}%"));
                view.lines.push(bar(progress, self.columns));
            }
        }
        view.lines.push(temperatures(printer));
        view
    }
}

// ----- the panel with a picture -----------------------------------------------------------

/// What the picture shows.
enum Art<'a> {
    /// The model, with this many layers done.
    Model(&'a Model, usize),
    /// The printer, with its arm at a height from 0 to 1.
    Mini(f32),
}

impl Panel {
    /// The view for panels with room for a picture. `None` if this one has too little.
    fn large(&self, reading: &Reading, now: SystemTime) -> Option<View> {
        let beside = self.columns >= 60 && self.rows >= 9;
        let above = !beside && self.columns >= 30 && self.rows >= 12;
        if !beside && !above {
            return None;
        }
        let state = reading.status.printer.state;
        let running = reading.status.job.is_some() && !has_ended(state);
        let art = self.art(reading, running);
        let mut canvas = Canvas::new(self.columns, self.rows);
        if beside {
            let mut left = 0;
            if let Some(art) = &art {
                // Much wider pictures would leave too little for the rest.
                let width = (self.columns * 2 / 5).min(self.rows * 3).min(MAX_PICTURE);
                self.draw(&mut canvas, 0..width, 0..self.rows, art, state);
                left = width + 3;
            }
            self.details(&mut canvas, left, reading, running, now);
        } else {
            let art = art?;
            let below = self.rows - 4;
            self.draw(&mut canvas, 0..self.columns, 0..below - 1, &art, state);
            self.summary(&mut canvas, below, reading, running);
        }
        let percent = progress(&reading.status).filter(|_| running);
        Some(View {
            counter: percent.map(|percent| format!("{percent:.0}%")),
            lines: canvas.lines(self.exact_colors),
        })
    }

    /// The file that the panel is about: the one being printed, or the last one.
    fn title(&self, reading: &Reading) -> Option<String> {
        let last = self.last.as_ref().map(|last| last.name.clone());
        reading
            .file
            .clone()
            .or(last)
            .filter(|name| !name.is_empty())
    }

    #[allow(clippy::cast_possible_truncation)]
    fn art(&self, reading: &Reading, running: bool) -> Option<Art<'_>> {
        let last = self.last.as_ref();
        let source = reading
            .source
            .as_ref()
            .or(last.and_then(|last| last.source.as_ref()));
        if let Some((from, model)) = &self.model
            && source == Some(from)
        {
            let percent = if running {
                progress(&reading.status).unwrap_or(0.0)
            } else {
                // Without an end that was seen, assume that all went well.
                last.filter(|last| last.ended.is_some() && last.source.as_ref() == Some(from))
                    .map_or(100.0, |last| last.percent)
            };
            return Some(Art::Model(model, model.level(percent)));
        }
        // The MINI prints up to 180 mm high.
        let height = reading.status.printer.axis_z.unwrap_or(0.0) / 180.0;
        self.mini.then_some(Art::Mini(height as f32))
    }

    fn draw(
        &self,
        canvas: &mut Canvas,
        columns: Range<usize>,
        rows: Range<usize>,
        art: &Art<'_>,
        state: PrinterState,
    ) {
        let (model, level) = match art {
            Art::Mini(arm) => {
                let picture = canvas::mini(columns.len(), rows.len(), *arm);
                canvas.picture(columns, rows, &picture);
                return;
            }
            Art::Model(model, level) => (model, *level),
        };
        // Drawing takes a while, and the picture rarely changes.
        let key = [columns.len(), rows.len(), level];
        let mut cached = self.picture.borrow_mut();
        if cached.as_ref().is_none_or(|(of, _)| *of != key) {
            let picture = model.picture(key[0] * 2, key[1] * 2, level);
            *cached = Some((key, picture));
        }
        let Some((_, picture)) = cached.as_ref() else {
            return;
        };
        let tint = match state {
            PrinterState::Paused | PrinterState::Attention => [215.0, 175.0, 95.0],
            PrinterState::Error => [215.0, 95.0, 95.0],
            _ => return canvas.picture(columns, rows, picture),
        };
        let mut picture = picture.clone();
        for color in picture.dots.iter_mut().flatten() {
            *color = model::mix(*color, tint, 0.3);
        }
        canvas.picture(columns, rows, &picture);
    }

    /// State, name, time left, progress and temperatures, one below the other.
    fn details(
        &self,
        canvas: &mut Canvas,
        left: usize,
        reading: &Reading,
        running: bool,
        now: SystemTime,
    ) {
        let status = &reading.status;
        let state = status.printer.state;
        let right = canvas.width;
        // From 13 rows on, blank lines set the parts apart and each temperature has a line.
        let roomy = canvas.height >= 13;
        let graph = (canvas.height.saturating_sub(11) / 2).clamp(1, 4);
        let used = if roomy { 11 + 2 * graph } else { 9 };
        let top = canvas.height.saturating_sub(used) / 2;
        let gap = usize::from(roomy);

        let color = state_color(state);
        let end = canvas.write(left..right, top, color, true, &format!("● {state}"));
        let time_left = status.job.as_ref().and_then(|job| job.time_remaining);
        let time_left = time_left.filter(|secs| running && *secs > 0);
        let aside = match (state, time_left) {
            (PrinterState::Paused | PrinterState::Attention, _) => Some("waiting for you".into()),
            (_, Some(secs)) => ready_at(reading.at, secs).map(|time| format!("ready at {time}")),
            _ => None,
        };
        if let Some(aside) = aside.filter(|text| end + 2 + canvas::width(text) <= right) {
            canvas.write_right(right, top, MUTED, &aside);
        }

        let title = self.title(reading);
        if let Some(name) = &title {
            let (name, detail) = split_name(name);
            let end = canvas.write(left..right, top + 1, TEXT, true, name);
            if let Some(detail) = detail {
                canvas.write(end + 2..right, top + 1, MUTED, false, &detail);
            }
        }

        let middle = top + 2 + gap;
        if running {
            if let Some(secs) = time_left {
                // Mirador's text color can be the terminal's own, so take the state's.
                let time = format!("{}:{:02}", secs / 3600, secs % 3600 / 60);
                let end = canvas.digits(left, middle, color.into(), &time);
                canvas.write(end + 2..right, middle + 4, MUTED, false, "left");
            }
            if let Some(percent) = progress(status) {
                let row = middle + 5 + gap;
                let width = (right - left).saturating_sub(6);
                let mut at = left;
                for span in bar(percent, width).spans {
                    let color = if at == left { ACCENT } else { TRACK };
                    at = canvas.write(at..right, row, color, false, &span.text);
                }
                canvas.write_right(right, row, TEXT, &format!("{percent:.0}%"));
            }
        } else if title.is_none() {
            canvas.write(
                left..right,
                middle,
                MUTED,
                false,
                "Ready for the next print",
            );
        } else if let Some(last) = &self.last {
            let what = match last.outcome.as_str() {
                "" => "ended",
                outcome => outcome,
            };
            let text = last.ended.and_then(|at| ended_at(at, now)).map_or_else(
                || "Last print".into(),
                |at| format!("Last print {what} {at}"),
            );
            canvas.write(left..right, middle, TEXT, false, &text);
            if let Some(took) = last.took.filter(|took| *took > 0) {
                let text = format!("{} of printing", minutes(took));
                canvas.write(left..right, middle + 1, MUTED, false, &text);
            }
        }

        let printer = &status.printer;
        if !roomy {
            self.temperature_line(canvas, left, top + 8, printer);
            return;
        }
        self.graphs(canvas, left, middle + 7 + gap, graph, printer, now);
    }

    /// Each temperature with its last hour, from row `first` on.
    fn graphs(
        &self,
        canvas: &mut Canvas,
        left: usize,
        first: usize,
        graph: usize,
        printer: &PrinterStatus,
        now: SystemTime,
    ) {
        let right = canvas.width;
        let bed = first + graph;
        for (label, rows, current, target, hot, least, value) in [
            (
                "Nozzle",
                first..bed,
                printer.temp_nozzle,
                printer.target_nozzle,
                [228.0, 104.0, 58.0],
                100.0,
                (|t| t.nozzle) as fn(&Temperatures) -> Option<f64>,
            ),
            (
                "Bed",
                bed..bed + graph,
                printer.temp_bed,
                printer.target_bed,
                [224.0, 168.0, 84.0],
                50.0,
                |t| t.bed,
            ),
        ] {
            let row = rows.end - 1;
            canvas.write(left..right, row, LABEL, false, label);
            canvas.write(
                left + 7..right,
                row,
                TEXT,
                false,
                &temperature(current, target),
            );
            let start = left + 22;
            if start + 8 <= right {
                let values = self.graph_values(now, (right - start) * 2, value, target, least);
                canvas.graph(start, rows, &values, [80.0, 104.0, 114.0], hot);
            }
        }
    }

    /// One temperature over the last hour as shares of the highest, oldest first.
    #[allow(clippy::cast_possible_truncation)]
    fn graph_values(
        &self,
        now: SystemTime,
        count: usize,
        value: fn(&Temperatures) -> Option<f64>,
        target: Option<f64>,
        least: f64,
    ) -> Vec<Option<f32>> {
        let highest = self
            .temperatures
            .iter()
            .filter_map(value)
            .chain(target)
            .fold(least, f64::max);
        // Move in whole steps, so that the panel only changes when there is something new.
        let step = (HISTORY.as_secs() / count as u64).max(1);
        let now = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        let end = now.as_secs() / step;
        let mut samples = self.temperatures.iter().peekable();
        let mut latest: Option<(u64, Option<f64>)> = None;
        (0..count as u64)
            .map(|index| {
                let until = (end + 1 + index).saturating_sub(count as u64) * step + step;
                while let Some(sample) = samples.next_if(|t| {
                    let at =
                        t.at.duration_since(SystemTime::UNIX_EPOCH)
                            .unwrap_or_default();
                    at.as_secs() < until
                }) {
                    let at = sample
                        .at
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .unwrap_or_default();
                    latest = Some((at.as_secs(), value(sample)));
                }
                // Leave a hole where the printer or this computer was off.
                let valid = self.fresh_for.as_secs() + step;
                let (at, value) = latest?;
                (until <= at + valid).then_some((value? / highest) as f32)
            })
            .collect()
    }

    /// The four lines below a picture.
    fn summary(&self, canvas: &mut Canvas, top: usize, reading: &Reading, running: bool) {
        let status = &reading.status;
        let state = status.printer.state;
        let right = canvas.width;
        canvas.write(
            0..right,
            top,
            state_color(state),
            true,
            &format!("● {state}"),
        );
        let left = status.job.as_ref().and_then(|job| job.time_remaining);
        if let Some(secs) = left.filter(|secs| running && *secs > 0) {
            canvas.write_right(right, top, TEXT, &format!("{} left", minutes(secs)));
        }
        if let Some(name) = self.title(reading) {
            canvas.write(0..right, top + 1, TEXT, false, split_name(&name).0);
        }
        if let Some(percent) = progress(status).filter(|_| running) {
            let mut at = 0;
            for (span, color) in bar(percent, right).spans.iter().zip([ACCENT, TRACK]) {
                at = canvas.write(at..right, top + 2, color, false, &span.text);
            }
        }
        self.temperature_line(canvas, 0, top + 3, &status.printer);
    }

    #[allow(clippy::unused_self)]
    fn temperature_line(&self, canvas: &mut Canvas, left: usize, row: usize, of: &PrinterStatus) {
        let mut at = left;
        for (span, color) in temperatures(of)
            .spans
            .iter()
            .zip([LABEL, TEXT, LABEL, TEXT])
        {
            at = canvas.write(at..canvas.width, row, color, false, &span.text);
        }
    }
}

/// Split names that follow `PrusaSlicer`'s pattern, such as
/// `lid_0.4n_0.2mm_PLA_MINIIS_1h2m.bgcode`, into the name and what's worth showing of the
/// rest.
fn split_name(file: &str) -> (&str, Option<String>) {
    let stem = [".bgcode", ".gcode", ".bgc", ".gco", ".g"]
        .iter()
        .find_map(|end| {
            let at = file.len().checked_sub(end.len())?;
            file.get(at..)?
                .eq_ignore_ascii_case(end)
                .then(|| &file[..at])
        })
        .filter(|stem| !stem.is_empty())
        .unwrap_or(file);
    let number = |part: &str, unit| {
        part.strip_suffix(unit)
            .is_some_and(|n| n.parse::<f32>().is_ok())
    };
    let parts: Vec<&str> = stem.split('_').collect();
    for (index, window) in parts.windows(3).enumerate().skip(1) {
        if let [nozzle, layer, material] = window
            && number(nozzle, "n")
            && number(layer, "mm")
        {
            let name = parts[..index]
                .iter()
                .map(|part| part.len() + 1)
                .sum::<usize>()
                - 1;
            let layer = layer.trim_end_matches("mm");
            return (&stem[..name], Some(format!("{layer} mm {material}")));
        }
    }
    (stem, None)
}

/// The time of day in so many seconds.
fn ready_at(from: SystemTime, secs: u64) -> Option<String> {
    let at = Timestamp::try_from(from.checked_add(Duration::from_secs(secs))?).ok()?;
    Some(
        at.to_zoned_datetime(TimeZone::system())
            .strftime("%H:%M")
            .to_string(),
    )
}

/// A moment in the past, such as "today at 14:05".
fn ended_at(at: i64, now: SystemTime) -> Option<String> {
    ended_in(at, now, &TimeZone::system())
}

fn ended_in(at: i64, now: SystemTime, zone: &TimeZone) -> Option<String> {
    let at = Timestamp::from_second(at)
        .ok()?
        .to_zoned_datetime(zone.clone());
    let today = Timestamp::try_from(now)
        .ok()?
        .to_zoned_datetime(zone.clone())
        .date();
    let day = if at.date() == today {
        "today".into()
    } else if at.date().tomorrow().is_ok_and(|next| next == today) {
        "yesterday".into()
    } else {
        at.strftime("on %-d %b").to_string()
    };
    Some(format!("{day} at {}", at.strftime("%H:%M")))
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

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn bar(percent: f64, width: usize) -> Line {
    let filled = (percent / 100.0 * width as f64).round() as usize;
    Line::of(ACCENT, "━".repeat(filled)).and(TRACK, "─".repeat(width.saturating_sub(filled)))
}

fn temperature(current: Option<f64>, target: Option<f64>) -> String {
    match (current, target) {
        (None, _) => "–".to_owned(),
        // Show the target only while it is still some way off.
        (Some(current), Some(target)) if target > 0.0 && (target - current).abs() >= 3.0 => {
            format!("{current:.0} → {target:.0} °C")
        }
        (Some(current), _) => format!("{current:.0} °C"),
    }
}

fn temperatures(printer: &PrinterStatus) -> Line {
    Line::of(LABEL, "Nozzle ")
        .and(
            TEXT,
            temperature(printer.temp_nozzle, printer.target_nozzle),
        )
        .and(LABEL, "  Bed ")
        .and(TEXT, temperature(printer.temp_bed, printer.target_bed))
}

/// A duration in whole minutes, so that the panel doesn't change all the time.
fn minutes(secs: u64) -> String {
    match (secs / 3600, secs % 3600 / 60) {
        (0, 0) => "<1m".into(),
        (0, m) => format!("{m}m"),
        (h, m) => format!("{h}h {m:02}m"),
    }
}

fn ago(age: Duration) -> String {
    match age.as_secs() {
        secs @ 0..86_400 => format!("{} ago", minutes(secs)),
        secs => format!("{}d ago", secs / 86_400),
    }
}

/// Cut a name to `width` characters. Mirador takes care of characters that are wider.
fn shorten(name: &str, width: usize) -> String {
    if name.chars().count() <= width {
        return name.to_owned();
    }
    let mut short: String = name.chars().take(width.saturating_sub(1)).collect();
    short.push('…');
    short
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
            source: None,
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

    fn file() -> Source {
        Source {
            path: "/usb/LID.BGC".into(),
            download: Some("/usb/LID.BGC".into()),
            ..Source::default()
        }
    }

    /// A panel at a size, that follows a print and knows its model.
    fn large(columns: usize, rows: usize, state: &str) -> Panel {
        let mut panel = Panel::new(INTERVAL);
        (panel.columns, panel.rows) = (columns, rows);
        for state in ["PRINTING", state] {
            let Update::Reading(mut reading) = reading(state) else {
                unreachable!()
            };
            reading.source = Some(file());
            reading.file = Some("lid_0.4n_0.2mm_PLA_MINIIS_1h2m.bgcode".into());
            panel.apply(Update::Reading(reading));
        }
        let model = Model::new(&gcode::read(&model::tests::block(20))).map(Box::new);
        panel.apply(Update::Model(file(), model));
        panel
    }

    fn has(lines: &[String], text: &str) -> bool {
        lines.iter().any(|line| line.contains(text))
    }

    #[test]
    fn a_large_panel_shows_model_time_and_graphs() {
        let panel = large(96, 13, "PRINTING");
        let lines = text(&panel, 0);
        assert_eq!(lines.len(), 13);
        for part in [
            "● Printing",
            "ready at ",
            "lid  0.2 mm PLA",
            "███",
            "left",
            "━━",
            "42%",
            "Nozzle",
            "120 → 215 °C",
            "Bed",
            "60 °C",
            "⣿",
        ] {
            assert!(has(&lines, part), "{part} in {lines:#?}");
        }
        // The top of the picture is a shadow, the bottom has the color of the filament.
        let view = panel.view(SystemTime::UNIX_EPOCH);
        let color = |row: usize| {
            let span = view.lines[row].spans.iter().find(|s| s.fg.starts_with('#'));
            let color = span.unwrap().fg.clone();
            let part = |at| i32::from_str_radix(&color[at..at + 2], 16).unwrap();
            part(1) - part(5)
        };
        assert!(
            color(1) < 10 && color(11) > 50,
            "{} {}",
            color(1),
            color(11)
        );
    }

    #[test]
    fn frames_fit_every_size() {
        // One panel for all, so that each picture is only drawn once.
        let mut panel = large(0, 0, "PRINTING");
        for (columns, rows) in [
            (0, 0),
            (5, 40),
            (29, 40),
            (30, 12),
            (36, 18),
            (59, 30),
            (60, 9),
            (61, 12),
            (66, 13),
            (96, 13),
            (150, 24),
            (240, 5),
        ] {
            (panel.columns, panel.rows) = (columns, rows);
            for state in ["PRINTING", "PAUSED", "FINISHED", "IDLE", "STOPPED", "ERROR"] {
                let status = &mut panel.reading.as_mut().unwrap().status;
                status.printer.state = serde_json::from_value(json!(state)).unwrap();
                // With the model, and with a drawing of the printer in its place.
                for mini in [false, true] {
                    let model = if mini { panel.model.take() } else { None };
                    panel.mini = mini;
                    let lines = text(&panel, 0);
                    if columns >= 60 && rows >= 9 || columns >= 30 && rows >= 12 {
                        assert_eq!(lines.len(), rows, "{state} {columns} x {rows}");
                        assert!(lines.iter().all(|l| canvas::width(l) <= columns));
                    } else {
                        assert!(lines.len() <= 4);
                    }
                    panel.model = model.or(panel.model);
                }
            }
        }
    }

    #[test]
    fn the_last_print_stays_when_idle() {
        let mut panel = large(96, 13, "STOPPED");
        let stopped = panel.last.clone().unwrap();
        assert_eq!(
            (stopped.outcome.as_str(), stopped.percent),
            ("stopped", 42.7)
        );
        let idle = json!({"printer": {"state": "IDLE", "temp_nozzle": 21.0}});
        panel.apply(Update::Reading(Box::new(Reading {
            status: serde_json::from_value(idle).unwrap(),
            file: None,
            source: None,
            at: SystemTime::UNIX_EPOCH,
        })));
        let lines = text(&panel, 0);
        for part in ["● Idle", "lid  0.2 mm PLA", "Last print stopped ", "▌"] {
            assert!(has(&lines, part), "{part} in {lines:#?}");
        }
        assert_eq!(panel.last, Some(stopped));
        // Without any print to show, the printer stands in.
        (panel.last, panel.model, panel.mini) = (None, None, true);
        assert!(has(&text(&panel, 0), "Ready for the next print"));
    }

    #[test]
    fn a_picture_only_belongs_to_its_file() {
        let mut panel = large(96, 13, "PRINTING");
        assert!(matches!(
            panel.art(panel.reading.as_ref().unwrap(), true),
            Some(Art::Model(..))
        ));
        panel.reading.as_mut().unwrap().source = Some(Source::default());
        assert!(panel.art(panel.reading.as_ref().unwrap(), true).is_none());
    }

    #[test]
    fn names_are_split() {
        let split = |name| {
            let (name, detail) = split_name(name);
            (name.to_owned(), detail.unwrap_or_default())
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            split("obj_1_lid_0.4n_0.15mm_PLA_MINIIS_1h2m.bgcode"),
            pair("obj_1_lid", "0.15 mm PLA")
        );
        assert_eq!(split("motion-test.GCODE"), pair("motion-test", ""));
        assert_eq!(split("0.4n_0.2mm_PLA.g"), pair("0.4n_0.2mm_PLA", ""));
        assert_eq!(split(".gcode"), pair(".gcode", ""));
        assert_eq!(split("größe_ü"), pair("größe_ü", ""));
    }

    #[test]
    fn moments_have_a_day() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(3 * 86_400 + 3600);
        let ended = |at| ended_in(at, now, &TimeZone::UTC).unwrap();
        assert_eq!(ended(3 * 86_400), "today at 00:00");
        assert_eq!(ended(3 * 86_400 - 60), "yesterday at 23:59");
        assert_eq!(ended(60), "on 1 Jan at 00:01");
    }

    #[test]
    fn graphs_have_holes_where_nothing_was_read() {
        let mut panel = Panel::new(INTERVAL);
        let at = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        for secs in [7200, 9000] {
            panel.temperatures.push_back(Temperatures {
                at: at(secs),
                nozzle: Some(100.0),
                bed: None,
            });
        }
        // Steps of ten minutes. The last one began at 9600 s, just now.
        let values = panel.graph_values(at(9600), 6, |t| t.nozzle, Some(200.0), 50.0);
        let half = Some(0.5);
        assert_eq!(values, [None, half, None, None, half, None]);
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

    #[test]
    fn long_names_are_cut() {
        assert_eq!(shorten("lid.bgcode", 10), "lid.bgcode");
        assert_eq!(shorten("lid.bgcode", 5), "lid.…");
        assert_eq!(shorten("lid", 0), "…");
    }
}
