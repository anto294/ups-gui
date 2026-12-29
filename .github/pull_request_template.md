## What and why

## Checks

- [ ] One logical change per commit, messages in English
- [ ] Tests for the change; `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass
- [ ] Texts in `i18n/en.toml` and in every translation beside it
- [ ] Docs updated (`CHANGELOG.md`, `README.md`, the manual page) where the behavior changed
- [ ] Nothing weakens a protection listed in `SECURITY.md`
