# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `docs/printer-setup.md`: how to enable PrusaLink, find the IP address and credentials on
  each printer model, plus troubleshooting.
- Connection errors now say what to check (IP address, PrusaLink enabled, password location),
  including macOS Local Network permission denials (os error 65).
- Examples load connection settings from a git-ignored `.env` file; `.env.example` documents
  the variables.

## [0.1.0] - Unreleased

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

[Unreleased]: https://github.com/jchultarsky/prusalink-rs/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/jchultarsky/prusalink-rs/releases/tag/v0.1.0
