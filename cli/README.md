# prusalink-cli

Control a Prusa 3D printer from the terminal: see its status, follow a print, upload
G-code, and pause, resume or stop a job. It talks to the printer over your local network
through [PrusaLink](https://help.prusa3d.com/article/prusalink-and-prusa-connect_369366),
without Prusa Connect or the cloud. The command is called `prusalink`.

![Output of prusalink status](https://raw.githubusercontent.com/jchultarsky/prusalink-rs/main/docs/images/cli-status.svg)

## Install

**macOS (Apple silicon) and Linux**

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/jchultarsky/prusalink-rs/releases/latest/download/prusalink-cli-installer.sh | sh
```

**Windows** (PowerShell)

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/jchultarsky/prusalink-rs/releases/latest/download/prusalink-cli-installer.ps1 | iex"
```

If `prusalink` isn't found afterwards, open a new terminal. The installer adds `~/.cargo/bin`
to your `PATH`, and terminals that are already open don't see the change.

There is also an `.msi` installer on the
[releases page](https://github.com/jchultarsky/prusalink-rs/releases/latest). It isn't
signed, so Windows SmartScreen may warn about it.

**With Cargo** (Rust 1.88 or newer; also the way to go on Intel Macs)

```sh
cargo install prusalink-cli
```

The [releases page](https://github.com/jchultarsky/prusalink-rs/releases/latest) also has
plain archives with checksums:

| System | Archive |
|---|---|
| macOS, Apple silicon | `prusalink-cli-aarch64-apple-darwin.tar.xz` |
| Windows, 64-bit | `prusalink-cli-x86_64-pc-windows-msvc.zip` |
| Linux, x86-64 (glibc 2.35 or newer) | `prusalink-cli-x86_64-unknown-linux-gnu.tar.xz` |
| Linux, ARM64, such as a 64-bit Raspberry Pi OS (glibc 2.35 or newer) | `prusalink-cli-aarch64-unknown-linux-gnu.tar.xz` |

The macOS binaries aren't notarized. macOS blocks them if you download the archive with a
browser; the install script isn't affected.

**Uninstall:** run `prusalink logout` first, then remove the command the way you installed it:

- **Install script:** delete `prusalink` from `~/.cargo/bin` (`%USERPROFILE%\.cargo\bin` on
  Windows). On macOS and Linux, also delete the folder `~/.config/prusalink-cli` and the file
  `~/.config/fish/conf.d/prusalink-cli.env.fish`. On Windows, delete
  `%LOCALAPPDATA%\prusalink-cli`.
- **Cargo:** `cargo uninstall prusalink-cli`
- **`.msi`:** remove it in Windows Settings.

On macOS and Linux, the install script also adds the line `. "$HOME/.cargo/env"` to shell
profiles such as `.profile` and `.zshrc`. Rust's own installer uses the same line, so remove it
only if you don't have Rust installed.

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
| `prusalink mirador` | Printer panel for the [Mirador](#panel-for-mirador) dashboard |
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

## Panel for Mirador

[Mirador](https://github.com/jchultarsky/mirador) is a dashboard for the terminal.
`prusalink mirador` adds a panel to it with the printer's state, the current file, progress,
time left and temperatures. When a print ends, Mirador's Watch Log gets a line.

With enough room, the panel also draws the model. The part that is printed has the color of the
filament, the rest is a shadow, and the layer being printed glows. After the print, the model
stays until the next one.

![A printer panel in Mirador, with a model that is 40% printed](https://raw.githubusercontent.com/jchultarsky/prusalink-rs/main/docs/images/cli-mirador.svg)

Run `prusalink login` once, then add this to Mirador's config (`mirador --config-path` shows
where it is):

```toml
[[plugins]]
id = "printer"
command = ["prusalink", "mirador"]
```

Restart Mirador and press `w` to switch the `printer` panel on. If the panel says it could not
start the plugin, use the full path of `prusalink`, such as
`"/Users/you/.cargo/bin/prusalink"`.

| Size of the panel | What it shows |
|---|---|
| 60 × 9 characters or more | The model next to large digits for the time left. From 13 rows on, also graphs of the last hour's temperatures |
| 30 × 12 or more | The model above the text |
| Smaller | Four lines of text |

To draw the model, the panel loads the print file from the printer once per print. A MINI sends
about 100 KB per second, so a long print can take a minute or two to appear. Until then, a
drawing of the printer takes its place on a MINI. Files over 100 MB are not loaded. The last print is
kept in the `prusalink` folder of your cache folder (`PRUSALINK_CACHE` sets another folder).

The panel only reads from the printer; it can't pause or stop a print. It asks for news every
10 seconds (`"--interval", "30"` changes that), and at most once a minute while the printer
doesn't answer. It then says when the printer was last seen instead of showing old numbers.
Mirador never sees the password.

macOS may ask for access to the keychain the first time. The panel says so while it waits; the
window can be hidden behind the terminal.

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
