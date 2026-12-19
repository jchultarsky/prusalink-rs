//! Watch a print live: redraws a progress bar every few seconds until the job ends.
//!
//! ```sh
//! PRUSALINK_URL=http://192.168.1.50 PRUSALINK_PASSWORD=xxxx cargo run --example monitor
//! ```
//!
//! Press Ctrl+C to quit.

#![allow(clippy::cast_precision_loss)]

mod common;

use std::io::Write;
use std::time::Duration;

use prusalink::PrinterState;

const BAR_WIDTH: usize = 30;

#[tokio::main]
async fn main() -> prusalink::Result<()> {
    let printer = common::client_from_env()?;
    let interval = Duration::from_secs(
        std::env::var("PRUSALINK_INTERVAL")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(2),
    );
    let name = printer
        .job()
        .await?
        .and_then(|j| j.display_name().map(str::to_owned))
        .unwrap_or_else(|| "(no job)".into());
    println!("Monitoring {name} — Ctrl+C to stop\n");

    let mut ticker = tokio::time::interval(interval);
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            _ = ticker.tick() => {}
        }

        let status = printer.status().await?;
        let p = &status.printer;
        let progress = status.job.as_ref().and_then(|j| j.progress).unwrap_or(0.0);
        let left = status
            .job
            .as_ref()
            .and_then(|j| j.time_remaining)
            .map_or_else(|| "--".into(), common::fmt_duration);

        print!(
            "\r{:<9} {} {:>5.1}%  ⏱ {:>7}  🔥 {:>5.1}°C  🛏 {:>4.1}°C ",
            p.state.to_string(),
            bar(progress),
            progress,
            left,
            p.temp_nozzle.unwrap_or_default(),
            p.temp_bed.unwrap_or_default(),
        );
        std::io::stdout().flush().ok();

        if matches!(
            p.state,
            PrinterState::Finished
                | PrinterState::Stopped
                | PrinterState::Error
                | PrinterState::Idle
        ) {
            println!("\n\nJob ended: {}", p.state);
            break;
        }
    }
    println!();
    Ok(())
}

fn bar(progress: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let filled = ((progress / 100.0) * BAR_WIDTH as f64)
        .round()
        .clamp(0.0, BAR_WIDTH as f64) as usize;
    format!("[{}{}]", "█".repeat(filled), "░".repeat(BAR_WIDTH - filled))
}
