<div align="center">

<img src="docs/images/banner.svg" alt="prusalink-rs" width="760">

**An async Rust client for Prusa 3D printers via the PrusaLink local API.**

[![CI](https://github.com/jchultarsky/prusalink-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/jchultarsky/prusalink-rs/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/prusalink.svg?logo=rust)](https://crates.io/crates/prusalink)
[![Docs.rs](https://img.shields.io/docsrs/prusalink?logo=docs.rs)](https://docs.rs/prusalink)
[![Downloads](https://img.shields.io/crates/d/prusalink.svg)](https://crates.io/crates/prusalink)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE.md)
<br>
[![MSRV](https://img.shields.io/badge/MSRV-1.88-orange.svg?logo=rust)](https://blog.rust-lang.org/)
[![Platforms](https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-lightgrey.svg)](#platform-support)
[![unsafe forbidden](https://img.shields.io/badge/unsafe-forbidden-success.svg)](https://github.com/rust-secure-code/safety-dance/)
[![PRs welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg)](CONTRIBUTING.md)
[![Built with Claude Code](https://img.shields.io/badge/built%20with-Claude%20Code-D97757.svg?logo=claude&logoColor=white)](#ai-assisted-development)

[Quick start](#quick-start) ·
[Command-line tool](#command-line-tool) ·
[Printer setup](docs/printer-setup.md) ·
[Examples](#examples) ·
[API coverage](#api-coverage) ·
[Documentation](https://docs.rs/prusalink) ·
[Contributing](CONTRIBUTING.md)

</div>

---

`prusalink` lets Rust programs talk to Prusa printers on your local network: read
temperatures and job progress, pause or stop prints, upload G-code, browse storage and
grab camera snapshots. It is a thin, typed layer over the
[PrusaLink HTTP API](https://github.com/prusa3d/Prusa-Link-Web/blob/master/spec/openapi.yaml)
built on [`reqwest`](https://crates.io/crates/reqwest).

<p align="center">
  <img src="docs/images/monitor.svg" alt="The monitor example showing a live progress bar, time remaining and temperatures" width="760">
</p>

## Features

- 🔌 **Async** API on `reqwest`, usable from Tokio and other runtimes
- 🔐 **Digest auth and API keys**, with digest challenges cached so each request costs one round trip
- 🧱 **Typed models** for status, jobs, files, storage, transfers and cameras
- 🛡️ **Forward compatible**: `#[non_exhaustive]` structs and `Unknown` enum variants keep working when new firmware adds fields or states
- 🧯 **Useful errors**: `is_not_found()`, `is_conflict()`, structured Prusa error bodies, and the raw body when decoding fails
- 🤫 **No secrets in logs**: passwords and API keys are redacted from `Debug` output
- 🧪 **Mock printer** included, so you can try every example without hardware
- 🦀 `#![forbid(unsafe_code)]`, tested on Linux, macOS and Windows

## Supported printers

| Printer | PrusaLink | Status |
|---|---|---|
| MK4 / MK4S, MK3.9, XL, MINI / MINI+, CORE One | Built into Buddy firmware | ✅ Primary target |
| MK3 / MK3S / MK3S+ / MK2.5 | PrusaLink on a Raspberry Pi | ✅ Same API |
| SL1 / SL1S | PrusaLink on the printer | ⚠️ Untested |

If you can test on hardware we haven't covered, please [open an issue](https://github.com/jchultarsky/prusalink-rs/issues/new/choose)
with what worked.

## Installation

```toml
[dependencies]
prusalink = "0.3"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Or with Cargo:

```sh
cargo add prusalink
cargo add tokio --features macros,rt-multi-thread
```

## Quick start

**First, get the printer's address and credentials.** On MINI, MK4, XL and CORE One
printers, open **Settings → Network → PrusaLink** on the printer: make sure **Enabled**
is on, then note the **IPv4 Address**, the **User** (`maker`) and the **Password**. On an
MK3 with a Raspberry Pi, use the user name and password you chose in the PrusaLink wizard.

📖 **[Connecting to your printer](docs/printer-setup.md)** has step-by-step instructions
for every model, including network setup and troubleshooting.

```rust
use prusalink::{Auth, PrusaLink};

#[tokio::main]
async fn main() -> prusalink::Result<()> {
    let printer = PrusaLink::new("http://192.168.1.50", Auth::digest("maker", "your-password"))?;

    let status = printer.status().await?;
    println!("Printer is {}", status.printer.state);
    println!("Nozzle: {:?} °C, bed: {:?} °C", status.printer.temp_nozzle, status.printer.temp_bed);

    if let Some(job) = printer.job().await? {
        println!("Printing {} ({:.0}% done)", job.display_name().unwrap_or("?"), job.progress);
    }
    Ok(())
}
```

### Controlling a job

```rust
if let Some(job) = printer.job().await? {
    printer.pause_job(job.id).await?;
    // ...
    printer.resume_job(job.id).await?;
}
```

### Uploading and printing a file

```rust
use prusalink::UploadOptions;

let gcode = std::fs::read("benchy.bgcode")?;
printer
    .upload("usb", "benchy.bgcode", gcode, UploadOptions::new().print_after_upload(true))
    .await?;
```

### Handling errors

```rust
use prusalink::Error;

match printer.pause_job(42).await {
    Ok(()) => println!("paused"),
    Err(e) if e.is_conflict() => println!("nothing to pause right now"),
    Err(e) if e.is_not_found() => println!("no job with that id"),
    Err(Error::Unauthorized) => println!("wrong password"),
    Err(e) => return Err(e),
}
```

### Custom configuration

```rust
use std::time::Duration;
use prusalink::PrusaLink;

let printer = PrusaLink::builder("prusa-mk4.local") // scheme defaults to http://
    .api_key("my-api-key")
    .timeout(Duration::from_secs(5))
    .build()?;
```

## Command-line tool

Don't need to write code? The `prusalink` command does the everyday things from a terminal:

```sh
prusalink login                          # save the address and password once
prusalink status
prusalink upload benchy.bgcode --print
prusalink monitor                        # follow the print until it ends
```

<p align="center">
  <img src="docs/images/cli-status.svg" alt="Output of prusalink status with a progress bar and temperatures" width="700">
</p>

There are installers and prebuilt binaries for macOS (Apple silicon), Windows and Linux, and the password is
kept in the system keychain. See **[the CLI guide](cli/README.md)** for installation and all
commands. From a clone of this repository, `cargo run -- status` works too.

### Printer panel for Mirador

[Mirador](https://github.com/jchultarsky/mirador) is a dashboard for the terminal, with clocks,
weather, tasks and more. `prusalink mirador` adds your printer to it: state, current file,
progress, time left and temperatures. It only reads from the printer.

<p align="center">
  <img src="docs/images/cli-mirador.svg" alt="A printer panel in the Mirador dashboard: the part filling up with color, 64% in large digits, and charts of the nozzle and bed temperature" width="700">
</p>

It takes three lines in Mirador's config. See
**[Panel for Mirador](cli/README.md#panel-for-mirador)** in the CLI guide.

## Examples

The [`examples/`](examples) directory has runnable programs. Each one reads its
connection settings from environment variables or a `.env` file
(see [`.env.example`](.env.example)):

| Variable | Meaning |
|---|---|
| `PRUSALINK_URL` | Printer address (default `http://127.0.0.1:8088`, the mock printer) |
| `PRUSALINK_PASSWORD` | Digest password (user defaults to `maker`, override with `PRUSALINK_USER`) |
| `PRUSALINK_API_KEY` | API key, used instead of the password if set |

| Example | What it does |
|---|---|
| [`status`](examples/status.rs) | One-shot summary: identity, state, temperatures, job |
| [`monitor`](examples/monitor.rs) | Live progress bar until the print ends |
| [`files`](examples/files.rs) | List storages and files |
| [`upload`](examples/upload.rs) | Upload a G-code file, optionally start printing |
| [`snapshot`](examples/snapshot.rs) | List cameras and save the latest snapshot |
| [`camera`](examples/camera.rs) | Save a picture from a Buddy3D Camera over RTSP (needs `ffmpeg`) |
| [`mock_printer`](examples/mock_printer.rs) | A fake printer with a simulated print, for trying the others |

**Nothing to print?** [`examples/gcode/`](examples/gcode) has small test files for the MINI and
MINI+, from a dry run without heat to a 7-minute print.

**No printer handy?** Start the mock printer and point the examples at it:

```sh
cargo run --example mock_printer      # terminal 1
cargo run --example status            # terminal 2
```

**With a real printer**, put your connection details in a `.env` file in the project
folder. It is git-ignored, so your password never ends up on GitHub:

```sh
cp .env.example .env      # then edit .env: PRUSALINK_URL, PRUSALINK_PASSWORD
cargo run --example status
cargo run --example monitor
```

Variables set in your shell override `.env`. To point the examples back at the mock
printer, run `PRUSALINK_URL=http://127.0.0.1:8088 cargo run --example status`, or move
`.env` aside.

<p align="center">
  <img src="docs/images/status.svg" alt="Output of the status example" width="49%">
  <img src="docs/images/files.svg" alt="Output of the files example" width="49%">
</p>

<sub>Screenshots show the examples running against the bundled mock printer.</sub>

## API coverage

| Area | Endpoint | Method |
|---|---|---|
| **Printer** | `GET /api/version` | [`version()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.version) |
| | `GET /api/v1/info` | [`info()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.info) |
| | `GET /api/v1/status` | [`status()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.status) |
| **Jobs** | `GET /api/v1/job` | [`job()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.job) |
| | `PUT /api/v1/job/{id}/pause` | [`pause_job()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.pause_job) |
| | `PUT /api/v1/job/{id}/resume` | [`resume_job()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.resume_job) |
| | `PUT /api/v1/job/{id}/continue` | [`continue_job()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.continue_job) |
| | `DELETE /api/v1/job/{id}` | [`stop_job()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.stop_job) |
| **Files** | `GET /api/v1/storage` | [`storage()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.storage) |
| | `GET /api/v1/files/{storage}/{path}` | [`file()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.file) |
| | `HEAD /api/v1/files/{storage}/{path}` | [`file_state()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.file_state) |
| | `PUT /api/v1/files/{storage}/{path}` | [`upload()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.upload) |
| | `POST /api/v1/files/{storage}/{path}` | [`start_print()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.start_print) |
| | `DELETE /api/v1/files/{storage}/{path}` | [`delete()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.delete) |
| | thumbnails & downloads | [`download_ref()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.download_ref) |
| **Transfers** | `GET /api/v1/transfer` | [`transfer()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.transfer) |
| | `DELETE /api/v1/transfer/{id}` | [`stop_transfer()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.stop_transfer) |
| **Cameras** | `GET /api/v1/cameras` | [`cameras()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.cameras) |
| | `GET /api/v1/cameras/snap` | [`snapshot()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.snapshot) |
| | `GET /api/v1/cameras/{id}/snap` | [`camera_snapshot()`](https://docs.rs/prusalink/latest/prusalink/struct.PrusaLink.html#method.camera_snapshot) |

### Roadmap

- [ ] Camera configuration (`/api/v1/cameras/{id}/config`)
- [ ] Folder creation and streaming uploads with progress callbacks
- [ ] Legacy OctoPrint-compatible endpoints for older firmware
- [ ] A `blocking` client feature
- [ ] Polling helper that yields a `Stream` of status updates

Ideas and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md).

## Cargo features

| Feature | Default | Description |
|---|---|---|
| `rustls` | ✅ | HTTPS via rustls. PrusaLink speaks plain HTTP, so this only matters behind an HTTPS reverse proxy. |
| `native-tls` | | HTTPS via the OS TLS stack (SChannel, Secure Transport, OpenSSL). |

Plain HTTP works with `default-features = false`.

## Platform support

CI builds and tests every commit on **Linux**, **macOS** and **Windows** with stable Rust,
plus beta Rust on Linux and a minimum supported Rust version (**MSRV 1.88**) check. Raising
the MSRV is treated as a minor-version change.

## Security

PrusaLink is meant for trusted local networks and is served over plain HTTP. Digest auth
protects the password but not the traffic. Don't expose a printer to the internet; use a VPN
or an HTTPS reverse proxy. To report a vulnerability in this crate, see [SECURITY.md](SECURITY.md).

## AI-assisted development

This crate is developed with substantial help from AI, mainly
[Claude Code](https://claude.com/claude-code) by Anthropic. Most of the code, tests and
documentation were drafted by AI. The maintainer decides what gets built, reviews every
change before it is merged, and tests it against a real printer (an Original Prusa MINI+).
CI runs the full test suite, Clippy and dependency audits on every change.

If you find a bug, please [open an issue](https://github.com/jchultarsky/prusalink-rs/issues).

## Contributing

Contributions are welcome! Read [CONTRIBUTING.md](CONTRIBUTING.md) for setup, testing
(no printer needed) and the release process. This project follows the
[Contributor Covenant](CODE_OF_CONDUCT.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. See [LICENSE.md](LICENSE.md).

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this crate by you, as defined in the Apache-2.0 license, shall be dual
licensed as above, without any additional terms or conditions.

---

<sub>Prusa, PrusaLink and Prusa Connect are trademarks of Prusa Research a.s. This is an
independent community project, not affiliated with or endorsed by Prusa Research.</sub>
