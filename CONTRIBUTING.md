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

## Branches

We follow [GitFlow](https://nvie.com/posts/a-successful-git-branching-model/). Two branches
are permanent and are never deleted:

- `main` holds released code. Every release tag points at a commit on it.
- `develop` collects finished work for the next release.

Everything else is short-lived:

| Branch | Starts from | Merges into |
|---|---|---|
| `feature/*`, `fix/*`, `docs/*` | `develop` | `develop` |
| `release/X.Y.Z` | `develop` | `main`, then `main` back into `develop` |
| `hotfix/X.Y.Z` | `main` | `main`, then `main` back into `develop` |

GitHub suggests `main` as the base of a new pull request, so change it to `develop`. Squash or
merge pull requests into `develop` as you like, but always use a **merge commit** for releases,
hotfixes and merging `main` back. Squashing those makes the two branches drift apart.

## Before you open a pull request

CI runs these on Linux, macOS and Windows. Running them locally saves a round trip:

```sh
cargo fmt --all
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features
```

None of them may print a warning, including Cargo's own about `Cargo.toml`. Newer toolchains
warn about more, so run `rustup update stable` first. `CARGO_BUILD_WARNINGS=deny` turns every
warning into an error, as in CI.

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

## Repository layout

- The root is the `prusalink` library.
- [`cli/`](cli) is `prusalink-cli`, which builds the `prusalink` command. `cargo run -- status`
  runs it. Its tests never touch your system keychain.

Both crates share one version.

## Releasing (maintainers)

1. Create `release/X.Y.Z` from `develop`. In `Cargo.toml`, update `version` under
   `[workspace.package]` and the `prusalink` version under `[workspace.dependencies]`. Move the
   `Unreleased` entries in `CHANGELOG.md` under the new version and add its compare link. Update
   the version in the README's install snippet and in `SECURITY.md`.
2. Open a pull request from it to `main` and merge it with a merge commit.
3. Tag that commit on `main`:

   ```sh
   git fetch origin
   git tag vX.Y.Z origin/main
   git push origin vX.Y.Z
   ```

   The `Release` workflow checks that the tag matches both crates, runs the tests, builds the
   CLI binaries and installers, creates the GitHub release, and publishes the library and the
   CLI to crates.io.
4. Open a pull request from `main` to `develop` and merge it with a merge commit. Then delete the
   release branch.

For an urgent fix to a released version, do the same with a `hotfix/X.Y.Z` branch that starts
from `main`.

Publishing needs the `CARGO_REGISTRY_TOKEN` secret in the `crates-io` environment. The token
must cover both crates, and publishing `prusalink-cli` for the first time needs the
`publish-new` scope.

`release.yml` and `cli/wix/main.wxs` are generated by
[dist](https://axodotdev.github.io/cargo-dist/). Don't edit them: change
`dist-workspace.toml`, then run `dist generate`.
