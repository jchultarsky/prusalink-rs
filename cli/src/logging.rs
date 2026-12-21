//! `tracing` setup: colored one-line messages on stderr, filtered by `RUST_LOG`.

use std::fmt::{self, Write as _};
use std::io;

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

use crate::ui::{self, BLUE, CYAN, DIM, GREEN, MAGENTA, RED, YELLOW, clean, paint};

/// Install the subscriber. Without `RUST_LOG`, info, warnings and errors are shown.
pub(crate) fn init() {
    let builder = || EnvFilter::builder().with_default_directive(LevelFilter::INFO.into());
    let (filter, problem) = match builder().try_from_env() {
        Ok(filter) => (filter, None),
        // `try_from_env` also fails when the variable isn't set, which is fine.
        Err(e) => {
            let problem = std::env::var_os("RUST_LOG").map(|_| e.to_string());
            (builder().parse_lossy(""), problem)
        }
    };
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(|| Stderr)
        .event_format(Format)
        .init();
    if let Some(problem) = problem {
        tracing::warn!(
            cause = problem,
            hint = "Use error, warn, info, debug or trace, or a filter such as prusalink=debug.",
            "RUST_LOG isn't valid, so the default level (info) is used"
        );
    }
}

/// Writes to stderr without breaking a live progress line.
struct Stderr;

impl io::Write for Stderr {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        ui::live().suspend(|| anstream::stderr().write_all(buf))?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Format;

impl<S, N> FormatEvent<S, N> for Format
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        _: &FmtContext<'_, S, N>,
        mut w: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut fields = Fields::default();
        event.record(&mut fields);

        let level = *event.metadata().level();
        let (style, label) = match level {
            Level::ERROR => (RED, "ERROR"),
            Level::WARN => (YELLOW, " WARN"),
            Level::INFO => (GREEN, " INFO"),
            Level::DEBUG => (BLUE, "DEBUG"),
            Level::TRACE => (MAGENTA, "TRACE"),
        };
        write!(w, "{} ", paint(style.bold(), label))?;
        if level > Level::INFO {
            write!(w, "{} ", paint(DIM, event.metadata().target()))?;
        }
        write!(w, "{}{}", fields.message, paint(DIM, &fields.other))?;
        if let Some(cause) = fields.cause {
            write!(w, "\n      {} {cause}", paint(DIM, "cause:"))?;
        }
        if let Some(hint) = fields.hint {
            write!(w, "\n      {}  {hint}", paint(CYAN, "hint:"))?;
        }
        writeln!(w)
    }
}

/// The parts of an event. Values can come from the printer, so they are all cleaned.
#[derive(Default)]
struct Fields {
    message: String,
    cause: Option<String>,
    hint: Option<String>,
    other: String,
}

impl Fields {
    fn set(&mut self, field: &Field, value: &str) {
        let value = clean(value);
        match field.name() {
            "message" => self.message = value,
            "cause" => self.cause = Some(value),
            "hint" => self.hint = Some(value),
            name => {
                let _ = write!(self.other, " {name}={value}");
            }
        }
    }
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.set(field, value);
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.set(field, &format!("{value:?}"));
    }
}
