//! `status` and `info`.

use std::fmt::Write as _;

use prusalink::models::{PrinterInfo, PrinterStatus};
use prusalink::{Job, PrusaLink};

use crate::error::{Context, Result};
use crate::ui::{self, BOLD, DIM, clean, paint};

/// `prusalink status`
pub(crate) async fn status(printer: &PrusaLink) -> Result<()> {
    let status = printer
        .status()
        .await
        .context("Can't read the printer's status")?;
    let info = printer
        .info()
        .await
        .context("Can't read the printer's details")?;
    let job = printer.job().await.context("Can't read the current job")?;

    let mut out = format!(
        "{}  {}",
        paint(BOLD, title(&info, printer)),
        ui::state(status.printer.state)
    );
    if let Some(location) = text(info.location.as_deref()) {
        let _ = write!(out, "  {}", paint(DIM, location));
    }
    out.push_str("\n\n");
    if let Some(job) = &job {
        write_job(&mut out, job);
    }
    write_telemetry(&mut out, &status.printer);
    ui::print(&out)
}

fn write_job(out: &mut String, job: &Job) {
    let name = job.display_name().unwrap_or("Print over USB cable");
    let _ = writeln!(
        out,
        "  {} {}",
        paint(BOLD, clean(name)),
        paint(DIM, format_args!("(job {})", job.id))
    );
    let _ = writeln!(
        out,
        "  {} {}",
        ui::bar(job.progress, 40),
        paint(BOLD, format_args!("{:.0}%", job.progress))
    );
    let _ = write!(out, "  {} elapsed", ui::duration(job.time_printing));
    if let Some(left) = job.time_remaining.filter(|left| *left > 0) {
        let about = if job.inaccurate_estimates == Some(true) {
            "about "
        } else {
            ""
        };
        let _ = write!(out, " · {about}{} left", ui::duration(left));
    }
    out.push_str("\n\n");
}

fn write_telemetry(out: &mut String, p: &PrinterStatus) {
    row(
        out,
        "Nozzle",
        &ui::temperature(p.temp_nozzle, p.target_nozzle),
    );
    row(out, "Bed", &ui::temperature(p.temp_bed, p.target_bed));
    if let Some(z) = p.axis_z {
        row(out, "Z height", &format!("{z:.2} mm"));
    }
    if let Some(speed) = p.speed {
        row(out, "Speed", &format!("{speed}%"));
    }
    if let Some(flow) = p.flow {
        row(out, "Flow", &format!("{flow}%"));
    }
    if let (Some(hotend), Some(print)) = (p.fan_hotend, p.fan_print) {
        row(
            out,
            "Fans",
            &format!("hotend {hotend} rpm · print {print} rpm"),
        );
    }
}

/// `prusalink info`
pub(crate) async fn info(printer: &PrusaLink) -> Result<()> {
    let version = printer
        .version()
        .await
        .context("Can't read the printer's version")?;
    let info = printer
        .info()
        .await
        .context("Can't read the printer's details")?;

    let mut out = format!("{}\n\n", paint(BOLD, title(&info, printer)));
    let server = version.version.as_deref().or(version.server.as_deref());
    let nozzle = info.nozzle_diameter.map(|d| format!("{d} mm"));
    let mmu = info.mmu.map(|on| if on { "attached" } else { "none" });
    for (label, value) in [
        ("Address", Some(printer.base_url().as_str())),
        ("Hostname", info.hostname.as_deref()),
        ("Location", info.location.as_deref()),
        ("Serial", info.serial.as_deref()),
        ("Nozzle", nozzle.as_deref()),
        ("MMU", mmu),
        ("Firmware", version.firmware.as_deref()),
        ("PrusaLink", server),
        ("API", Some(version.api.as_str())),
    ] {
        if let Some(value) = text(value) {
            row(&mut out, label, &value);
        }
    }
    ui::print(&out)
}

fn row(out: &mut String, label: &str, value: &str) {
    let _ = writeln!(out, "  {} {value}", paint(DIM, format_args!("{label:<10}")));
}

/// The best name for the printer. Buddy firmware may leave the name empty.
fn title(info: &PrinterInfo, printer: &PrusaLink) -> String {
    text(info.name.as_deref())
        .or_else(|| text(info.hostname.as_deref()))
        .or_else(|| printer.base_url().host_str().map(str::to_owned))
        .unwrap_or_else(|| "Printer".into())
}

/// Clean text that isn't blank.
fn text(value: Option<&str>) -> Option<String> {
    value.map(clean).filter(|s| !s.trim().is_empty())
}
