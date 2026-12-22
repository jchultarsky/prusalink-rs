//! `prusalink`: control a Prusa 3D printer from the terminal.
//!
//! Results go to stdout. Progress messages, warnings and errors go through `tracing` to
//! stderr, where `RUST_LOG` controls how much is shown (default: `info`).

mod cli;
mod error;
mod files;
mod job;
mod logging;
mod login;
mod mirador;
mod monitor;
mod settings;
mod status;
mod ui;

use std::process::ExitCode;
use std::time::Duration;

use clap::ArgMatches;
use prusalink::{Auth, PrusaLink};

use crate::error::{Context, Result};
use crate::settings::Settings;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // Loaded before parsing, because clap reads the PRUSALINK_* variables.
    let dotenv = dotenvy::dotenv();

    let matches = cli::command().get_matches();
    if let Some(color) = matches.get_one::<clap::ColorChoice>("color") {
        ui::set_color(*color);
    }
    logging::init();
    report_dotenv(dotenv);

    match run(&matches).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            e.log();
            ExitCode::FAILURE
        }
    }
}

async fn run(matches: &ArgMatches) -> Result<()> {
    let (name, args) = matches
        .subcommand()
        .expect("clap requires a known subcommand");
    match name {
        "login" => return login::login(args).await,
        "logout" => return login::logout(args).await,
        "mirador" => return mirador::run(args).await,
        _ => {}
    }

    let settings = settings::resolve(args).await?;
    let has_credentials = !matches!(settings.auth, Auth::None);
    let printer = connect(args, settings)?;

    let result = match name {
        "status" => status::status(&printer).await,
        "info" => status::info(&printer).await,
        "monitor" => monitor::run(&printer, args).await,
        "files" => files::list(&printer, args).await,
        "upload" => files::upload(&printer, args).await,
        "print" => files::print(&printer, args).await,
        "delete" => files::delete(&printer, args).await,
        "pause" => job::pause(&printer).await,
        "resume" => job::resume(&printer).await,
        "stop" => job::stop(&printer, args).await,
        other => unreachable!("subcommand {other} is declared but not handled"),
    };

    result.map_err(|e| {
        if e.is_unauthorized() && !has_credentials {
            e.hint(
                "There is no password for this printer. Run `prusalink login` to save it, or set \
                 PRUSALINK_PASSWORD. The printer shows it under Settings > Network > PrusaLink.",
            )
        } else {
            e
        }
    })
}

/// Build the client for a printer.
fn connect(args: &ArgMatches, settings: Settings) -> Result<PrusaLink> {
    let timeout = Duration::from_secs(*args.get_one::<u64>("timeout").expect("has a default"));

    let printer = PrusaLink::builder(settings.url)
        .auth(settings.auth)
        .timeout(timeout)
        .connect_timeout(timeout.min(Duration::from_secs(10)))
        .user_agent(concat!("prusalink-cli/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Can't use this printer address")?;
    tracing::debug!(url = %printer.base_url(), "Using printer");
    Ok(printer)
}

fn report_dotenv(result: dotenvy::Result<std::path::PathBuf>) {
    match result {
        Ok(path) => tracing::debug!(path = %path.display(), "Loaded .env file"),
        Err(e) if e.not_found() => {}
        // The error quotes the bad line, which may hold the password, so leave it out.
        Err(dotenvy::Error::LineParse(..)) => tracing::warn!(
            hint = "Each line must look like NAME=value. Put quotes around values with spaces.",
            "The .env file has a line that can't be read. That line and those after it are ignored."
        ),
        Err(e) => tracing::warn!("Can't read the .env file: {e}"),
    }
}
