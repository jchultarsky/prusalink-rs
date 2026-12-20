# Contributing to prusalink-rs

Thanks for your interest in improving `prusalink-rs`! Bug reports, feature requests,
documentation fixes and code are all welcome.

## Ground rules

- Be kind. This project follows the [Code of Conduct](CODE_OF_CONDUCT.md).
- For anything bigger than a small fix, please [open an issue](https://github.com/jchultarsky/prusalink-rs/issues/new/choose)
  first so we can agree on the approach before you spend time on it.
- By contributing you agree that your work is dual-licensed under MIT and Apache-2.0
  (see [LICENSE.md](LICENSE.md)).

## Development setup

You need a recent stable Rust toolchain (install via [rustup](https://rustup.rs)). The
minimum supported Rust version (MSRV) is listed in `Cargo.toml` as `rust-version`.

```sh
git clone https://github.com/jchultarsky/prusalink-rs
cd prusalink-rs
cargo test
```

No printer is needed: the test suite runs against a mock HTTP server
([wiremock](https://crates.io/crates/wiremock)). To try the examples without hardware,
start the bundled mock printer:

```sh
cargo run --example mock_printer   # terminal 1
cargo run --example status         # terminal 2
```

To run against a real printer, copy `.env.example` to `.env` and fill in
`PRUSALINK_URL` and `PRUSALINK_PASSWORD` (see [docs/printer-setup.md](docs/printer-setup.md)).
`.env` is git-ignored. **Never commit real credentials**, and scrub serial numbers and
passwords from fixtures and logs.

## Before you open a pull request

CI runs these on Linux, macOS and Windows. Running them locally saves a round trip:

```sh
cargo fmt --all
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features
```

Please also:

- Add or update tests. New endpoints need a wiremock test in `tests/client.rs`, ideally
  with a JSON fixture captured from a real printer in `tests/fixtures/` (scrub serial
  numbers and names).
- Document every public item. The crate has `#![warn(missing_docs)]`.
- Add a line to the `Unreleased` section of [CHANGELOG.md](CHANGELOG.md).
- Keep commits focused; we use [Conventional Commits](https://www.conventionalcommits.org/)
  style messages (`feat:`, `fix:`, `docs:`, `ci:`, ...).

## Design principles

- **Async first**, built on `reqwest` and runtime-agnostic at the API level (tests and
  examples use Tokio).
- **Forward compatible models.** All public structs are `#[non_exhaustive]` and enums have
  an `Unknown` variant, so new firmware fields or states never break decoding.
- **No panics** on printer input. Unexpected responses surface as `Error::Decode` with the
  raw body attached.
- **Secrets stay secret.** Passwords and API keys never appear in `Debug` output or logs.

## Capturing fixtures from a real printer

```sh
curl --digest -u maker:PASSWORD http://PRINTER_IP/api/v1/status | jq . > tests/fixtures/status_mk4_printing.json
```

Fixtures from printers we don't cover yet (XL, MINI, CORE One, MK3 with Raspberry Pi) are
especially valuable.

## Releasing (maintainers)

1. Update the version in `Cargo.toml` and move `Unreleased` entries in `CHANGELOG.md`
   under the new version.
2. Commit, then tag: `git tag v0.2.0 && git push origin v0.2.0`.
3. The `Release` workflow verifies the tag matches `Cargo.toml`, publishes to crates.io
   (requires the `CARGO_REGISTRY_TOKEN` repository secret) and creates a GitHub release.
