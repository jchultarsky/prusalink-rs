//! The command-line interface, defined with clap's builder API.

use std::path::PathBuf;

use anstyle::{AnsiColor, Style};
use clap::builder::{EnumValueParser, Styles};
use clap::{Arg, ArgAction, ColorChoice, Command, value_parser};

use crate::ui::ORANGE;

const STYLES: Styles = Styles::styled()
    .header(ORANGE.bold())
    .usage(ORANGE.bold())
    .literal(AnsiColor::Cyan.on_default().bold())
    .placeholder(AnsiColor::Green.on_default())
    .valid(AnsiColor::Green.on_default().bold())
    .invalid(AnsiColor::Yellow.on_default().bold())
    .error(AnsiColor::Red.on_default().bold())
    .context(Style::new().dimmed());

const AFTER_HELP: &str = "\
Run `prusalink login` once to save your printer's address and password. Options win over
PRUSALINK_* variables (also read from a .env file), and those win over the saved login.
Set RUST_LOG to change how much is logged: error, warn, info (default), debug or trace.

Examples:
  prusalink login
  prusalink status
  prusalink upload benchy.bgcode --print
  RUST_LOG=debug prusalink status";

/// Build the full command.
pub(crate) fn command() -> Command {
    Command::new("prusalink")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Control a Prusa 3D printer over your local network")
        .after_help(AFTER_HELP)
        .styles(STYLES)
        .subcommand_required(true)
        .arg_required_else_help(true)
        .args(connection_args())
        .arg(
            Arg::new("color")
                .long("color")
                .value_name("WHEN")
                .value_parser(EnumValueParser::<ColorChoice>::new())
                .default_value("auto")
                .global(true)
                .help("When to use colors"),
        )
        .subcommand(login())
        .subcommand(Command::new("logout").about("Forget the saved printer address and password"))
        .subcommand(Command::new("status").about("Show the printer's state, temperatures and job"))
        .subcommand(
            Command::new("info").about("Show the printer's name, model details and firmware"),
        )
        .subcommand(monitor())
        .subcommand(mirador())
        .subcommand(files())
        .subcommand(upload())
        .subcommand(
            Command::new("print")
                .about("Print a file that is already on the printer")
                .arg(
                    printer_path("File to print, such as benchy.bgcode or /usb/Parts/lid.bgcode")
                        .required(true),
                ),
        )
        .subcommand(Command::new("pause").about("Pause the current print"))
        .subcommand(Command::new("resume").about("Resume a paused print"))
        .subcommand(
            Command::new("stop")
                .about("Cancel the current print (can't be undone)")
                .arg(yes()),
        )
        .subcommand(
            Command::new("delete")
                .about("Delete a file or folder from the printer (can't be undone)")
                .arg(printer_path("File or folder to delete").required(true))
                .arg(
                    Arg::new("recursive")
                        .short('r')
                        .long("recursive")
                        .action(ArgAction::SetTrue)
                        .help("Also delete folders that aren't empty"),
                )
                .arg(yes()),
        )
}

fn connection_args() -> [Arg; 6] {
    [
        Arg::new("url")
            .short('u')
            .long("url")
            .value_name("ADDRESS")
            .env("PRUSALINK_URL")
            .hide_env_values(true)
            .global(true)
            .help("Printer address, such as 192.168.1.50"),
        Arg::new("user")
            .long("user")
            .value_name("NAME")
            .env("PRUSALINK_USER")
            .hide_env_values(true)
            .global(true)
            .help("PrusaLink user name. Defaults to maker"),
        Arg::new("password")
            .long("password")
            .value_name("PASSWORD")
            .env("PRUSALINK_PASSWORD")
            .hide_env_values(true)
            .global(true)
            .help("PrusaLink password. Better: save it with `prusalink login`"),
        Arg::new("api-key")
            .long("api-key")
            .value_name("KEY")
            .env("PRUSALINK_API_KEY")
            .hide_env_values(true)
            .global(true)
            .help("API key, used instead of the password"),
        Arg::new("config")
            .long("config")
            .value_name("FILE")
            .env("PRUSALINK_CONFIG")
            .hide_env_values(true)
            .value_parser(value_parser!(PathBuf))
            .global(true)
            .help("File where `prusalink login` keeps the address and user name"),
        Arg::new("timeout")
            .long("timeout")
            .value_name("SECONDS")
            .value_parser(value_parser!(u64).range(1..=3600))
            .default_value("30")
            .global(true)
            .help("How long to wait for each answer (uploads get 30 minutes)"),
    ]
}

fn login() -> Command {
    Command::new("login")
        .about("Save the printer's address and password")
        .long_about(
            "Save the printer's address and password, after checking that they work.\n\n\
             Asks for whatever isn't given as an option or a variable. The password goes into the \
             system keychain: macOS Keychain, Windows Credential Manager, or the Secret Service \
             (GNOME Keyring, KWallet) on Linux. If there is none, it goes into the config file, \
             readable only by you.",
        )
        .arg(
            Arg::new("no-keychain")
                .long("no-keychain")
                .action(ArgAction::SetTrue)
                .help("Keep the password in the config file (plain text, readable only by you)"),
        )
}

fn monitor() -> Command {
    Command::new("monitor")
        .about("Watch the current print until it ends")
        .long_about(
            "Watch the current print until it ends.\n\n\
             Exits with an error if the print fails or is stopped, so it can be chained: \
             prusalink monitor && say done",
        )
        .arg(interval("2"))
}

fn mirador() -> Command {
    Command::new("mirador")
        .about("Show the printer in a panel of the Mirador dashboard")
        .long_about(
            "Show the printer in a panel of the Mirador terminal dashboard \
             (https://github.com/jchultarsky/mirador).\n\n\
             Mirador starts this command itself. Run `prusalink login` once, then add these \
             lines to Mirador's config (`mirador --config-path` shows where it is) and press w \
             in Mirador to switch the panel on:\n\n  \
             [[plugins]]\n  \
             id = \"printer\"\n  \
             command = [\"prusalink\", \"mirador\"]\n\n\
             The panel only reads from the printer. It can't pause or stop a print.",
        )
        .arg(interval("10"))
}

fn interval(default: &'static str) -> Arg {
    Arg::new("interval")
        .short('i')
        .long("interval")
        .value_name("SECONDS")
        .value_parser(value_parser!(u64).range(1..=3600))
        .default_value(default)
        .help("Time between updates")
}

fn files() -> Command {
    Command::new("files")
        .about("List the files on the printer")
        .arg(printer_path(
            "Folder to list, such as /usb/Parts. Lists every storage if left out",
        ))
}

fn upload() -> Command {
    Command::new("upload")
        .about("Upload a G-code file to the printer")
        .arg(
            Arg::new("file")
                .value_name("FILE")
                .value_parser(value_parser!(PathBuf))
                .required(true)
                .help("File on this computer (.gcode or .bgcode)"),
        )
        .arg(
            Arg::new("to")
                .long("to")
                .value_name("FOLDER")
                .help("Folder on the printer, such as /usb/Parts. Defaults to the first storage"),
        )
        .arg(
            Arg::new("print")
                .short('p')
                .long("print")
                .action(ArgAction::SetTrue)
                .help("Start printing when the upload finishes"),
        )
        .arg(
            Arg::new("overwrite")
                .long("overwrite")
                .action(ArgAction::SetTrue)
                .help("Replace a file with the same name"),
        )
}

fn printer_path(help: &'static str) -> Arg {
    Arg::new("path").value_name("PATH").help(help)
}

fn yes() -> Arg {
    Arg::new("yes")
        .short('y')
        .long("yes")
        .action(ArgAction::SetTrue)
        .help("Don't ask for confirmation")
}

#[cfg(test)]
mod tests {
    #[test]
    fn definition_is_valid() {
        super::command().debug_assert();
    }
}
