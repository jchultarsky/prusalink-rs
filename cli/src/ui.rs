//! Colors, formatting and prompts.

use std::fmt::Display;
use std::io::{self, IsTerminal, Write};
use std::sync::LazyLock;
use std::time::Duration;

use anstyle::{Ansi256Color, AnsiColor, Color, Style};
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use prusalink::PrinterState;

use crate::error::{CliError, Result};

/// Prusa's signature color.
pub(crate) const ORANGE: Style = Style::new().fg_color(Some(Color::Ansi256(Ansi256Color(208))));
pub(crate) const RED: Style = AnsiColor::Red.on_default();
pub(crate) const YELLOW: Style = AnsiColor::Yellow.on_default();
pub(crate) const GREEN: Style = AnsiColor::Green.on_default();
pub(crate) const CYAN: Style = AnsiColor::Cyan.on_default();
pub(crate) const BLUE: Style = AnsiColor::Blue.on_default();
pub(crate) const MAGENTA: Style = AnsiColor::Magenta.on_default();
pub(crate) const BOLD: Style = Style::new().bold();
pub(crate) const DIM: Style = Style::new().dimmed();

/// Apply `--color`. `auto` follows the terminal, `NO_COLOR` and `CLICOLOR_FORCE`.
pub(crate) fn set_color(choice: clap::ColorChoice) {
    match choice {
        clap::ColorChoice::Auto => anstream::ColorChoice::Auto,
        clap::ColorChoice::Always => anstream::ColorChoice::Always,
        clap::ColorChoice::Never => anstream::ColorChoice::Never,
    }
    .write_global();
}

pub(crate) fn paint(style: Style, text: impl Display) -> String {
    format!("{style}{text}{style:#}")
}

/// Remove control characters, so that a file name or an answer from the network can't
/// send escape sequences to the terminal.
pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Write a result to stdout.
pub(crate) fn print(text: &str) -> Result<()> {
    let mut out = anstream::stdout();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        // The reader has seen enough, as in `prusalink files | head`.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other.map_err(|e| CliError::new("Can't write the output").cause(&e)),
    }
}

/// The live progress lines. Log messages are written around them.
pub(crate) fn live() -> &'static MultiProgress {
    static LIVE: LazyLock<MultiProgress> = LazyLock::new(MultiProgress::new);
    &LIVE
}

/// A spinner on stderr. It is invisible when stderr isn't a terminal.
pub(crate) fn spinner(message: String) -> ProgressBar {
    let template = if stderr_has_color() {
        "{spinner:.208} {msg}"
    } else {
        "{spinner} {msg}"
    };
    let style = ProgressStyle::with_template(template).expect("template is valid");
    let spinner = live().add(ProgressBar::new_spinner().with_style(style));
    spinner.set_message(message);
    spinner.enable_steady_tick(Duration::from_millis(100));
    spinner
}

/// Drop the colors from a live line if stderr shouldn't have any.
pub(crate) fn for_stderr(text: String) -> String {
    if stderr_has_color() {
        text
    } else {
        anstream::adapter::strip_str(&text).to_string()
    }
}

fn stderr_has_color() -> bool {
    anstream::AutoStream::choice(&io::stderr()) != anstream::ColorChoice::Never
}

/// Ask before a step that can't be undone.
pub(crate) fn confirm(question: &str, assume_yes: bool) -> Result<()> {
    if assume_yes {
        return Ok(());
    }
    if !io::stdin().is_terminal() {
        return Err(
            CliError::new("This needs a confirmation, but there is no terminal to ask on")
                .hint("Pass --yes to go ahead without being asked."),
        );
    }
    anstream::eprint!(
        "{} {question} {} ",
        paint(YELLOW.bold(), "?"),
        paint(DIM, "[y/N]")
    );
    if matches!(read_line()?.to_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(CliError::new("Cancelled, nothing was changed"))
    }
}

/// Ask for a line of text.
pub(crate) fn ask(question: &str) -> Result<String> {
    anstream::eprint!("{} {question} ", paint(CYAN.bold(), "?"));
    read_line()
}

/// Ask for a password without showing it.
pub(crate) fn ask_password(question: &str) -> Result<String> {
    anstream::eprint!("{} {question} ", paint(CYAN.bold(), "?"));
    rpassword::read_password()
        .map(|s| s.trim().to_owned())
        .map_err(|e| CliError::new("Can't read the password").cause(&e))
}

fn read_line() -> Result<String> {
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|e| CliError::new("Can't read your answer").cause(&e))?;
    Ok(answer.trim().to_owned())
}

pub(crate) fn state(state: PrinterState) -> String {
    let style = match state {
        PrinterState::Printing => ORANGE,
        PrinterState::Idle | PrinterState::Ready | PrinterState::Finished => GREEN,
        PrinterState::Busy => CYAN,
        PrinterState::Paused | PrinterState::Attention => YELLOW,
        PrinterState::Stopped | PrinterState::Error => RED,
        _ => DIM,
    };
    paint(style.bold(), format_args!("● {state}"))
}

/// A progress bar such as `━━━━━━━━──────`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(crate) fn bar(percent: f64, width: usize) -> String {
    let filled = ((percent / 100.0).clamp(0.0, 1.0) * width as f64).round() as usize;
    paint(ORANGE, "━".repeat(filled)) + &paint(DIM, "─".repeat(width - filled))
}

/// A temperature with its target, colored by how hot it is.
pub(crate) fn temperature(current: Option<f64>, target: Option<f64>) -> String {
    let Some(current) = current else {
        return paint(DIM, "unknown");
    };
    let style = match current {
        t if t < 45.0 => BLUE,
        t if t < 100.0 => YELLOW,
        _ => RED,
    };
    let current = paint(style, format_args!("{current:.1} °C"));
    match target {
        Some(target) if target > 0.0 => {
            format!("{current} {}", paint(DIM, format_args!("→ {target:.0} °C")))
        }
        _ => current,
    }
}

/// Seconds as `1h 02m`, `5m 07s` or `42s`.
pub(crate) fn duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    match (h, m) {
        (0, 0) => format!("{s}s"),
        (0, _) => format!("{m}m {s:02}s"),
        _ => format!("{h}h {m:02}m"),
    }
}

/// Bytes with a decimal unit, such as `1.7 MB`.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.1} kB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_sizes() {
        assert_eq!(duration(42), "42s");
        assert_eq!(duration(307), "5m 07s");
        assert_eq!(duration(3720), "1h 02m");
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1_712_345), "1.7 MB");
        assert_eq!(size(15_032_385_536), "15.0 GB");
    }

    #[test]
    fn bar_keeps_its_width() {
        for percent in [-5.0, 0.0, 33.3, 100.0, 140.0, f64::NAN] {
            let bar = anstream::adapter::strip_str(&bar(percent, 20)).to_string();
            assert_eq!(bar.chars().count(), 20, "{percent}");
        }
    }

    #[test]
    fn clean_removes_escape_sequences() {
        assert_eq!(clean("a\x1b[31mb\nc"), "a [31mb c");
    }
}
