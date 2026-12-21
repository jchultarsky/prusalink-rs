//! `pause`, `resume` and `stop`.

use clap::ArgMatches;
use prusalink::{Error, Job, JobState, PrusaLink};

use crate::error::{CliError, Result};
use crate::ui::{self, clean};

/// `prusalink pause`
pub(crate) async fn pause(printer: &PrusaLink) -> Result<()> {
    let job = current(printer, "Can't pause").await?;
    if job.state == JobState::Paused {
        tracing::info!("{} is already paused", name(&job));
        return Ok(());
    }
    printer
        .pause_job(job.id)
        .await
        .map_err(|e| refused("Can't pause the print", &e))?;
    tracing::info!("Pausing {}. Continue with `prusalink resume`", name(&job));
    Ok(())
}

/// `prusalink resume`
pub(crate) async fn resume(printer: &PrusaLink) -> Result<()> {
    let job = current(printer, "Can't resume").await?;
    if job.state == JobState::Printing {
        tracing::info!("{} is already printing", name(&job));
        return Ok(());
    }
    printer
        .resume_job(job.id)
        .await
        .map_err(|e| refused("Can't resume the print", &e))?;
    tracing::info!("Resuming {}", name(&job));
    Ok(())
}

/// `prusalink stop`
pub(crate) async fn stop(printer: &PrusaLink, args: &ArgMatches) -> Result<()> {
    let job = current(printer, "Can't stop").await?;
    ui::confirm(
        &format!(
            "Cancel {} at {:.0}%? This can't be undone.",
            name(&job),
            job.progress
        ),
        args.get_flag("yes"),
    )?;
    printer
        .stop_job(job.id)
        .await
        .map_err(|e| refused("Can't stop the print", &e))?;
    tracing::info!("Stopping {}", name(&job));
    Ok(())
}

/// The job in progress. Printers keep reporting the last job after it ends.
async fn current(printer: &PrusaLink, failed: &str) -> Result<Job> {
    let job = printer
        .job()
        .await
        .map_err(|e| CliError::api(format!("{failed}: the current job can't be read"), &e))?;
    match job {
        Some(job) if !matches!(job.state, JobState::Finished | JobState::Stopped) => Ok(job),
        _ => Err(CliError::new(format!("{failed}: nothing is printing"))
            .hint("`prusalink status` shows what the printer is doing.")),
    }
}

fn refused(message: &str, error: &Error) -> CliError {
    let e = CliError::api(message, error);
    if error.is_conflict() {
        e.hint(
            "The printer can't do this in its current state. It may be busy (heating or homing) \
             or waiting for an answer on its screen.",
        )
    } else if error.is_not_found() {
        e.hint("The job has just ended. `prusalink status` shows what the printer is doing.")
    } else {
        e
    }
}

fn name(job: &Job) -> String {
    clean(job.display_name().unwrap_or("the current print"))
}
