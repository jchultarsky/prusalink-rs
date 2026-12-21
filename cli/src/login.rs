//! `login` and `logout`.

use std::io::{IsTerminal, stdin};

use clap::ArgMatches;
use prusalink::Auth;

use crate::error::{CliError, Context, Result};
use crate::settings::{self, Place, Settings};
use crate::ui;

/// `prusalink login`
pub(crate) async fn login(args: &ArgMatches) -> Result<()> {
    let path = settings::config_path(args)?;
    let interactive = stdin().is_terminal();
    let missing = |what: &str, how: &str| {
        CliError::new(format!(
            "The {what} is missing, and there is no terminal to ask on"
        ))
        .hint(format!("Pass {how}."))
    };

    if interactive {
        tracing::info!("The printer shows these under Settings > Network > PrusaLink");
    }
    let url = match settings::non_empty(args, "url") {
        Some(url) => url.to_owned(),
        None if interactive => ui::ask("Printer address (such as 192.168.1.50):")?,
        None => return Err(missing("address", "--url or set PRUSALINK_URL")),
    };
    let url = settings::normalize(&url)?;
    let user = settings::user(args).to_owned();
    let password = match settings::non_empty(args, "password") {
        Some(password) => password.to_owned(),
        None if interactive => ui::ask_password(&format!("Password for {user} (hidden):"))?,
        None => return Err(missing("password", "--password or set PRUSALINK_PASSWORD")),
    };
    if password.is_empty() {
        return Err(CliError::new("The password can't be empty"));
    }

    // Check before saving, so that a typo is caught now.
    let printer = crate::connect(
        args,
        Settings {
            url: url.clone(),
            auth: Auth::digest(&user, &password),
        },
    )?;
    printer
        .version()
        .await
        .context("Can't log in, so nothing was saved")?;

    let place = settings::save(
        &path,
        url.clone(),
        user,
        password,
        !args.get_flag("no-keychain"),
    );
    match place.await? {
        Place::Keychain => {
            tracing::info!("Logged in to {url}. The password is in the system keychain");
        }
        Place::File => {
            tracing::info!("Logged in to {url}. The password is in {}", path.display());
        }
    }
    Ok(())
}

/// `prusalink logout`
pub(crate) async fn logout(args: &ArgMatches) -> Result<()> {
    let path = settings::config_path(args)?;
    let Some(saved) = settings::load(&path)? else {
        tracing::info!("No login is saved");
        return Ok(());
    };
    settings::remove(&path, &saved).await?;
    tracing::info!("Forgot the login for {}", saved.url);
    Ok(())
}
