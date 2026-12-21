# prusalink-cli

Control a Prusa 3D printer from the terminal: see its status, follow a print, upload
G-code, and pause, resume or stop a job. It talks to the printer over your local network
through [PrusaLink](https://help.prusa3d.com/article/prusalink-and-prusa-connect_369366),
without Prusa Connect or the cloud. The command is called `prusalink`.

![Output of prusalink status](https://raw.githubusercontent.com/jchultarsky/prusalink-rs/main/docs/images/cli-status.svg)

## Install

> The installers and binaries come with the first release after v0.1.0. Until then, use
> `cargo install --git https://github.com/jchultarsky/prusalink-rs prusalink-cli`.

**macOS and Linux**

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/jchultarsky/prusalink-rs/releases/latest/download/prusalink-cli-installer.sh | sh
```

**Windows** (PowerShell)

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/jchultarsky/prusalink-rs/releases/latest/download/prusalink-cli-installer.ps1 | iex"
```

There is also an `.msi` installer on the
[releases page](https://github.com/jchultarsky/prusalink-rs/releases/latest). It isn't
signed, so Windows SmartScreen may warn about it.

**With Cargo** (Rust 1.88 or newer)

```sh
cargo install prusalink-cli
```

The [releases page](https://github.com/jchultarsky/prusalink-rs/releases/latest) also has
plain archives with checksums:

| System | Archive |
|---|---|
| macOS, Apple silicon | `prusalink-cli-aarch64-apple-darwin.tar.xz` |
| macOS, Intel | `prusalink-cli-x86_64-apple-darwin.tar.xz` |
| Windows, 64-bit | `prusalink-cli-x86_64-pc-windows-msvc.zip` |
| Linux, x86-64 (glibc 2.35 or newer) | `prusalink-cli-x86_64-unknown-linux-gnu.tar.xz` |
| Linux, ARM64, such as a 64-bit Raspberry Pi OS (glibc 2.35 or newer) | `prusalink-cli-aarch64-unknown-linux-gnu.tar.xz` |

The macOS binaries aren't notarized. macOS blocks them if you download the archive with a
browser; the install script isn't affected.

**Uninstall:** run `prusalink logout`, then delete `prusalink` from `~/.cargo/bin`
(`%USERPROFILE%\.cargo\bin` on Windows), run `cargo uninstall prusalink-cli`, or remove it in
Windows Settings, depending on how you installed it.

## Set up

```sh
prusalink login
```

It asks for the printer's address and password, checks them, and saves them. On the
printer, both are under **Settings → Network → PrusaLink**. The
[printer setup guide](https://github.com/jchultarsky/prusalink-rs/blob/main/docs/printer-setup.md)
has the steps for each model.

## Use

| Command | What it does |
|---|---|
| `prusalink status` | State, temperatures and the current job |
| `prusalink info` | Name, serial number, nozzle and firmware |
| `prusalink monitor` | Follow the print until it ends |
| `prusalink files [FOLDER]` | List files |
| `prusalink upload FILE [--to FOLDER] [--print] [--overwrite]` | Upload G-code, optionally print it |
| `prusalink print PATH` | Print a file that is on the printer |
| `prusalink pause`, `resume`, `stop` | Control the current job |
| `prusalink delete PATH` | Delete a file, or a folder with `--recursive` |
| `prusalink login`, `logout` | Save or forget the printer's address and password |

`stop` and `delete` ask first. Pass `--yes` to skip the question, for example in a script.

Paths use the names you see in `prusalink files`. `/usb/Parts/lid.bgcode` starts at the
storage; `Parts/lid.bgcode` is looked up in the first storage.

`monitor` exits with an error if the print fails or is stopped, so you can chain it:

```sh
prusalink monitor && say "The print is done"
```

![Files, a descriptive error and a log message](https://raw.githubusercontent.com/jchultarsky/prusalink-rs/main/docs/images/cli-files.svg)

## Where your password is kept

`prusalink login` puts the password in the system keychain:

| System | Keychain |
|---|---|
| macOS | Keychain |
| Windows | Credential Manager |
| Linux | Secret Service (GNOME Keyring or KWallet) |

The address and user name go into `~/.config/prusalink/config.toml`
(`%APPDATA%\prusalink\config.toml` on Windows).

Servers and Raspberry Pis often have no keychain. `login` then warns you and keeps the
password in that config file as plain text; on macOS and Linux only your user can read the
file. `login --no-keychain` does the same on purpose.

macOS may ask again for access to the keychain item after you update `prusalink`. Choose
**Always Allow**.

### Without saving anything

For scripts and CI, pass the settings as environment variables. They are also read from a
`.env` file in the current folder or a parent folder.

| Variable | Option | Meaning |
|---|---|---|
| `PRUSALINK_URL` | `--url` | Printer address |
| `PRUSALINK_USER` | `--user` | User name (default `maker`) |
| `PRUSALINK_PASSWORD` | `--password` | Password |
| `PRUSALINK_API_KEY` | `--api-key` | API key, used instead of the password |
| `PRUSALINK_CONFIG` | `--config` | Another config file, for example one per printer |

Options win over variables, and variables win over the saved login. The saved password is
only used for the printer it was saved for. Avoid `--password` on shared computers: other
users can see it in the process list, and it stays in your shell history.

## Logs and colors

Results go to stdout. Messages, warnings and errors go to stderr. `RUST_LOG` sets how much
you see:

```sh
RUST_LOG=error prusalink pause           # only errors
RUST_LOG=prusalink=debug prusalink pause # also every request to the printer
```

The default is `info`, which shows info, warnings and errors.

Colors turn off by themselves in pipes and when `NO_COLOR` is set. `--color always` and
`--color never` override that.

Exit codes: `0` success, `1` something failed, `2` wrong usage.

## License

MIT or Apache-2.0, at your option. This is an independent project, not affiliated with
Prusa Research.
