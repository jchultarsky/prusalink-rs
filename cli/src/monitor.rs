//! `monitor`: follow a print until it ends.

use std::io::{IsTerminal, stderr};
use std::time::Duration;

use clap::ArgMatches;
use prusalink::{Error, PrinterState, PrusaLink, Status};
use tokio::time::MissedTickBehavior;

use crate::error::{CliError, Context, Result};
use crate::ui::{self, BOLD, clean, paint};

/// Failed updates in a row before giving up. Wi-Fi printers drop out now and then.
const MAX_FAILURES: u32 = 5;

/// `prusalink monitor`
pub(crate) async fn run(printer: &PrusaLink, args: &ArgMatches) -> Result<()> {
    let interval = Duration::from_secs(*args.get_one::<u64>("interval").expect("has a default"));

    let first = printer
        .status()
        .await
        .context("Can't read the printer's status")?;
    if has_ended(first.printer.state) {
        tracing::info!("Nothing is printing (state: {})", first.printer.state);
        return Ok(());
    }
    let name = printer
        .job()
        .await
        .context("Can't read the current job")?
        .and_then(|j| j.display_name().map(clean))
        .unwrap_or_else(|| "the current print".into());
    tracing::info!("Watching {name}. Press Ctrl+C to stop watching");

    let end = tokio::select! {
        end = follow(printer, interval, first) => end?,
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("Stopped watching. The printer keeps going");
            return Ok(());
        }
    };
    match end {
        PrinterState::Finished => {
            tracing::info!("Finished {name}");
            Ok(())
        }
        PrinterState::Stopped => Err(CliError::new(format!(
            "{name} was stopped before it finished"
        ))),
        PrinterState::Error => Err(CliError::new(format!(
            "{name} failed: the printer reports an error"
        ))
        .hint("The printer's screen shows what went wrong.")),
        state => {
            tracing::info!("{name} is no longer printing (state: {state})");
            Ok(())
        }
    }
}

/// Show updates until the print ends, and return the final state.
async fn follow(printer: &PrusaLink, interval: Duration, first: Status) -> Result<PrinterState> {
    let is_terminal = stderr().is_terminal();
    let line = ui::spinner(ui::for_stderr(render(&first)));
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticker.tick().await; // the first tick is immediate

    let mut last = None;
    let mut status = first;
    let mut failures = 0;
    let result = loop {
        if is_terminal {
            line.set_message(ui::for_stderr(render(&status)));
        } else {
            // In a pipe or a log file, print a line only when something changes.
            let key = (status.printer.state, percent(&status).floor().to_bits());
            if last.replace(key) != Some(key) {
                ui::print(&format!("{}\n", render(&status)))?;
            }
        }
        if has_ended(status.printer.state) {
            break Ok(status.printer.state);
        }

        ticker.tick().await;
        match printer.status().await {
            Ok(new) => {
                failures = 0;
                status = new;
            }
            Err(e @ Error::Transport(_)) if failures + 1 < MAX_FAILURES => {
                failures += 1;
                tracing::warn!(cause = %e, "Missed an update ({failures} of {MAX_FAILURES}), trying again");
            }
            Err(e) => break Err(CliError::api("Lost contact with the printer", &e)),
        }
    };
    line.finish_and_clear();
    result
}

fn has_ended(state: PrinterState) -> bool {
    matches!(
        state,
        PrinterState::Idle
            | PrinterState::Ready
            | PrinterState::Finished
            | PrinterState::Stopped
            | PrinterState::Error
    )
}

fn percent(status: &Status) -> f64 {
    status.job.as_ref().and_then(|j| j.progress).unwrap_or(0.0)
}

fn render(status: &Status) -> String {
    let p = &status.printer;
    let percent = percent(status);
    let left = status
        .job
        .as_ref()
        .and_then(|j| j.time_remaining)
        .map(|s| format!("  {} left", ui::duration(s)))
        .unwrap_or_default();
    format!(
        "{}  {} {}{left}  nozzle {}  bed {}",
        ui::state(p.state),
        ui::bar(percent, 24),
        paint(BOLD, format_args!("{percent:.0}%")),
        ui::temperature(p.temp_nozzle, None),
        ui::temperature(p.temp_bed, None),
    )
}
