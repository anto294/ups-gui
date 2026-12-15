## What and why

## Checks

- [ ] One logical change per commit, messages in English
- [ ] Tests for the change; `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass
- [ ] Texts in both `i18n/en.toml` and `i18n/it.toml`
- [ ] Docs updated (`CHANGELOG.md`, `README.md`, the manual page) where the behavior changed
- [ ] Nothing weakens a protection listed in `SECURITY.md`
