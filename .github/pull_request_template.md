## Summary

<!-- What does this change and why? Link the issue it closes, e.g. "Closes #12". -->

## Checklist

- [ ] Targets `develop` (only `release/*` and `hotfix/*` branches target `main`)
- [ ] `cargo fmt --all` and `cargo clippy --all-targets --all-features -- -D warnings` pass
- [ ] Tests added or updated (`cargo test --all-features`)
- [ ] Public items are documented
- [ ] `CHANGELOG.md` updated under *Unreleased*
