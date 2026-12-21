//! Where the printer's address and credentials come from.
//!
//! Each setting is looked up in this order: command-line option, environment variable
//! (`.env` files count as environment), then what `prusalink login` saved. `login` keeps
//! the address and user name in a small config file and the password in the system
//! keychain: macOS Keychain, Windows Credential Manager, or the Secret Service on Linux.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::ArgMatches;
use clap::parser::ValueSource;
use etcetera::BaseStrategy;
use prusalink::{Auth, PrusaLink};
use serde::{Deserialize, Serialize};

use crate::error::{CliError, Context, Result};

const KEYCHAIN_SERVICE: &str = "prusalink";
const DEFAULT_USER: &str = "maker";

/// What `prusalink login` saved. No `Debug`, because it can hold the password.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Saved {
    /// Normalized address, such as `http://192.168.1.50/`.
    pub(crate) url: String,
    pub(crate) user: String,
    /// Only set when the password isn't in the keychain.
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<String>,
}

/// The printer to talk to.
pub(crate) struct Settings {
    pub(crate) url: String,
    pub(crate) auth: Auth,
}

/// Combine options, environment and saved settings.
pub(crate) async fn resolve(args: &ArgMatches) -> Result<Settings> {
    let given_url = non_empty(args, "url");
    let given_auth = given_auth(args);
    // Don't touch the config file when it isn't needed, so that a broken one can't get in
    // the way of someone who passes everything.
    let saved = if given_url.is_some() && given_auth.is_some() {
        None
    } else {
        load(&config_path(args)?)?
    };

    let url = match (given_url, &saved) {
        (Some(url), _) => url.to_owned(),
        (None, Some(saved)) => saved.url.clone(),
        (None, None) => {
            return Err(CliError::new("No printer is set up yet").hint(
                "Run `prusalink login` once to save the address and password, or pass --url. The \
                 printer shows them under Settings > Network > PrusaLink.",
            ));
        }
    };
    let auth = match (given_auth, saved) {
        (Some(Given::ApiKey(key)), _) => Auth::api_key(key),
        (Some(Given::Password(password)), saved) => {
            let user = non_empty(args, "user").map(str::to_owned);
            let user = user
                .or_else(|| saved.filter(|s| same_printer(&s.url, &url)).map(|s| s.user))
                .unwrap_or_else(|| DEFAULT_USER.to_owned());
            Auth::digest(user, password)
        }
        // Only use the saved password for the printer it belongs to.
        (None, Some(saved))
            if same_printer(&saved.url, &url)
                && non_empty(args, "user").is_none_or(|user| user == saved.user) =>
        {
            let password = saved_password(&saved).await?;
            Auth::digest(saved.user, password)
        }
        (None, _) => Auth::None,
    };
    Ok(Settings { url, auth })
}

enum Given<'a> {
    ApiKey(&'a str),
    Password(&'a str),
}

/// Credentials from options or the environment. An option typed on the command line beats
/// a variable; otherwise the API key wins, as in the library's examples.
fn given_auth(args: &ArgMatches) -> Option<Given<'_>> {
    let typed = |id| args.value_source(id) == Some(ValueSource::CommandLine);
    match (non_empty(args, "api-key"), non_empty(args, "password")) {
        (Some(_), Some(password)) if typed("password") && !typed("api-key") => {
            Some(Given::Password(password))
        }
        (Some(key), _) => Some(Given::ApiKey(key)),
        (None, password) => password.map(Given::Password),
    }
}

/// An option's value, treating blank ones (such as `PRUSALINK_PASSWORD=` in a copied
/// `.env.example`) as missing.
pub(crate) fn non_empty<'a>(args: &'a ArgMatches, id: &str) -> Option<&'a str> {
    args.get_one::<String>(id)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
}

/// The user name to log in with.
pub(crate) fn user(args: &ArgMatches) -> &str {
    non_empty(args, "user").unwrap_or(DEFAULT_USER)
}

/// The address in the form the client uses, so that `192.168.1.50` and
/// `http://192.168.1.50/` count as the same printer.
pub(crate) fn normalize(url: &str) -> Result<String> {
    PrusaLink::new(url, Auth::None)
        .map(|p| p.base_url().to_string())
        .context("Can't use this printer address")
}

fn same_printer(a: &str, b: &str) -> bool {
    matches!((normalize(a), normalize(b)), (Ok(a), Ok(b)) if a == b)
}

// ----- config file ------------------------------------------------------------------------

/// Path of the config file: `--config`, or the usual place for the platform.
pub(crate) fn config_path(args: &ArgMatches) -> Result<PathBuf> {
    if let Some(path) = args.get_one::<PathBuf>("config") {
        return Ok(path.clone());
    }
    let base = etcetera::choose_base_strategy().map_err(|e| {
        CliError::new("Can't find your home folder")
            .cause(&e)
            .hint("Pass --config FILE or set PRUSALINK_CONFIG.")
    })?;
    Ok(base.config_dir().join("prusalink").join("config.toml"))
}

/// Read the config file. `None` if there isn't one.
pub(crate) fn load(path: &Path) -> Result<Option<Saved>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(CliError::new(format!("Can't read {}", path.display())).cause(&e));
        }
    };
    tracing::debug!(path = %path.display(), "Loaded saved settings");
    toml::from_str(&text).map(Some).map_err(|e| {
        // The full error quotes the file, which may hold the password.
        CliError::new(format!("{} isn't valid", path.display()))
            .cause(&e.message())
            .hint("Run `prusalink login` to replace it.")
    })
}

/// Save the login, replacing any earlier one.
pub(crate) async fn save(
    path: &Path,
    url: String,
    user: String,
    password: String,
    use_keychain: bool,
) -> Result<Place> {
    let old = load(path).unwrap_or_default();
    let mut saved = Saved {
        url,
        user,
        password: None,
    };
    let mut place = Place::File;
    if use_keychain {
        match keychain(&saved, KeychainAction::Set(password.clone())).await {
            Ok(_) => place = Place::Keychain,
            Err(e) => tracing::warn!(
                cause = %keychain_problem(&e),
                "The system keychain isn't available, so the password goes into a file that only \
                 you can read"
            ),
        }
    }
    if place == Place::File {
        saved.password = Some(password);
    }
    write(path, &saved)?;

    // Don't leave the previous printer's password behind.
    if let Some(old) = old.filter(|old| {
        old.password.is_none() && (place == Place::File || account(old) != account(&saved))
    }) && let Err(e) = keychain(&old, KeychainAction::Delete).await
    {
        tracing::debug!(error = %e, "Couldn't remove the previous password");
    }
    Ok(place)
}

/// Where the password was saved.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Keychain,
    File,
}

/// Forget the saved login.
pub(crate) async fn remove(path: &Path, saved: &Saved) -> Result<()> {
    if saved.password.is_none() {
        match keychain(saved, KeychainAction::Delete).await {
            Ok(_) | Err(keyring::Error::NoEntry) => {}
            Err(e) => {
                return Err(
                    CliError::new("Can't remove the password from the system keychain")
                        .cause(&e)
                        .hint("Unlock the keychain and try again."),
                );
            }
        }
    }
    fs::remove_file(path)
        .map_err(|e| CliError::new(format!("Can't delete {}", path.display())).cause(&e))
}

fn write(path: &Path, saved: &Saved) -> Result<()> {
    let failed = |e: io::Error| CliError::new(format!("Can't save {}", path.display())).cause(&e);
    let text = toml::to_string(saved).expect("the settings are plain strings");
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(failed)?;
    }
    // Write a new file and move it into place: it is private from the start, whatever the
    // permissions of an existing file are, and a crash can't leave half a file.
    let temporary = path.with_extension(format!("tmp{}", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let result = options
        .open(&temporary)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(failed)
}

// ----- keychain ---------------------------------------------------------------------------

async fn saved_password(saved: &Saved) -> Result<String> {
    if let Some(password) = &saved.password {
        return Ok(password.clone());
    }
    match keychain(saved, KeychainAction::Get).await {
        Ok(password) => Ok(password),
        Err(keyring::Error::NoEntry) => Err(CliError::new(
            "The saved password is no longer in the system keychain",
        )
        .hint("Run `prusalink login` again.")),
        Err(e) => Err(
            CliError::new("Can't read the saved password from the system keychain")
                .cause(&keychain_problem(&e))
                .hint("Unlock the keychain and try again, or set PRUSALINK_PASSWORD."),
        ),
    }
}

/// Say why the keychain failed, in words that make sense outside the keychain library.
fn keychain_problem(error: &keyring::Error) -> String {
    match error {
        keyring::Error::NoDefaultStore => {
            "no keychain service is running (on Linux: GNOME Keyring or KWallet)".to_owned()
        }
        other => other.to_string(),
    }
}

enum KeychainAction {
    Get,
    Set(String),
    Delete,
}

/// The keychain entry's account name. It includes the address, so the entry is easy to
/// recognize in Keychain Access and similar apps.
fn account(saved: &Saved) -> String {
    format!("{} at {}", saved.user, saved.url)
}

/// Run a keychain action. The call can block while the system asks the person to unlock
/// the keychain. Returns the password for `Get`, otherwise an empty string.
async fn keychain(saved: &Saved, action: KeychainAction) -> keyring::Result<String> {
    let account = account(saved);
    tokio::task::spawn_blocking(move || {
        if let Err(e) = keyring::Entry::store_status() {
            // More telling than the error `Entry::new` returns in this case.
            tracing::debug!(error = %e, "The keychain can't be opened");
        }
        let entry = keyring::Entry::new(KEYCHAIN_SERVICE, &account)?;
        match action {
            KeychainAction::Get => entry.get_password(),
            KeychainAction::Set(password) => entry.set_password(&password).map(|()| String::new()),
            KeychainAction::Delete => entry.delete_credential().map(|()| String::new()),
        }
    })
    .await
    .expect("the keychain call doesn't panic")
}
