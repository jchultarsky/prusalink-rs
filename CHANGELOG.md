# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- `prusalink mirador` uses the space it gets: large numbers, the time a print will be done,
  charts of the nozzle and bed temperature, and a picture of the part that fills up with color
  during the print. The last print stays visible afterwards. Small panels look as before.

## [0.3.0] - 2026-12-21

The library API is unchanged. This release adds a printer panel for
[Mirador](https://github.com/jchultarsky/mirador).

### Added

- `prusalink mirador`: a read-only printer panel for the
  [Mirador](https://github.com/jchultarsky/mirador) terminal dashboard. See
  [Panel for Mirador](https://github.com/jchultarsky/prusalink-rs/blob/main/cli/README.md#panel-for-mirador)
  for how to set it up.

## [0.2.0] - 2026-12-21

The library API is unchanged. This release adds the command-line tool.

### Added

- `prusalink-cli`, a command-line tool: `status`, `info`, `monitor`, `files`, `upload`,
  `print`, `pause`, `resume`, `stop` and `delete`, with colored output and `RUST_LOG` control.
- `prusalink login` and `logout` keep the printer's password in the system keychain.
- Releases include CLI binaries and installers for macOS (Apple silicon), Windows and Linux.
- The mock printer accepts stop and delete requests, and has a folder to list.
- Sample G-code files for the MINI and MINI+ in `examples/gcode`.

## [0.1.0] - 2026-12-20

### Added

- Async `PrusaLink` client with builder, configurable timeouts and custom `reqwest::Client`.
- HTTP Digest authentication (with challenge caching) and `X-Api-Key` authentication.
- Printer endpoints: `version`, `info`, `status`.
- Job control: `job`, `pause_job`, `resume_job`, `continue_job`, `stop_job`.
- Files: `storage`, `file`, `file_state`, `upload`, `start_print`, `delete`, `download_ref`.
- Transfers: `transfer`, `stop_transfer`.
- Cameras: `cameras`, `snapshot`, `camera_snapshot`.
- Typed, forward-compatible models with `Unknown` enum fallbacks.
- Support for Buddy firmware responses that differ from the API spec (checked on a MINI+
  with firmware 9.2.0).
- Examples: `status`, `monitor`, `files`, `upload`, `snapshot`, `mock_printer`.
- `camera` example: save a picture from a Buddy3D Camera with `ffmpeg`.
- `docs/printer-setup.md`: how to enable PrusaLink, find the IP address and credentials on
  each printer model, plus troubleshooting.
- Connection errors now say what to check (IP address, PrusaLink enabled, password location),
  including macOS Local Network permission denials (os error 65).
- Examples load connection settings from a git-ignored `.env` file; `.env.example` documents
  the variables.

[Unreleased]: https://github.com/jchultarsky/prusalink-rs/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/jchultarsky/prusalink-rs/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/jchultarsky/prusalink-rs/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/jchultarsky/prusalink-rs/releases/tag/v0.1.0
