# Contributing

Thank you for helping. ups-gui tells people whether their computer survives a blackout, and may shut it down, so a change is judged first by what it says and does when the power is gone, then by what it adds.

## Before you start

- **A bug:** open an issue with the bug form: what happened, and the file that "Report a problem", in the menu of the window, saves. It has the rest, with names, serial numbers and addresses left out.
- **A vulnerability:** never in a public issue: see [SECURITY.md](SECURITY.md).
- **A feature:** open an issue with the feature form first, so we agree on the way before you write the code.

Changes come as pull requests against `main`. By sending one you agree that it is published under the project's license, [GPL-3.0-or-later](LICENSE).

## What a change must meet

- **The shutdown only on battery.** Nothing shuts the computer down, or starts a countdown, unless the UPS says it is on battery (`OB`), and nothing turns the shutdown on but the user.
- **Never more certain than the UPS.** A value the UPS did not report itself is marked with ≈, and what is not known is said to be unknown.
- **The UPS is only read.** ups-gui sends no command to it and changes none of its variables.
- **Native on each desktop.** The core and the tray icon carry no toolkit. What a window shows is made in `core/src/view.rs`; a change of it comes to both windows, KDE's and GNOME's, each in the manner of its desktop.
- **Easy and advanced.** The easy interface shows what everyone needs, in plain words; the rest goes in the advanced one.
- **Tests with the code.** New behavior comes with tests of it, and a fixed bug with a test that failed before the fix. They need no UPS and no network: `core/src/fake.rs` is a fake `upsd`.
- **Rust:** `cargo fmt --check` (max width 127) and `cargo clippy --all-targets -- -D warnings` (pedantic) clean, with Rust 1.87 too. No new `unsafe`.
- **Texts:** in `i18n/en.toml`, the reference, and in its translations beside it, a file for each language; none in the code. A new language is one more file there and one more line in `TRANSLATIONS`, in `core/src/i18n.rs`.
- **Style:** a banner comment above each section and a doc comment on every item, saying what it is for. Plain words, short sentences.
- **Commits:** one logical change each, its message in English: a first line that says what changed, then why.
- **Docs in the same pull request:** `CHANGELOG.md` (under Unreleased) for anything a user would notice, `README.md` and the manual pages (`packaging/linux/`) where the behavior is described, `SECURITY.md` when a protection changes.
- **Dependencies:** few, from crates.io, with a license `deny.toml` allows. A new one needs a reason in the pull request. GitHub Actions are pinned to a full commit.

## Build and test

What a build needs is in the [README](README.md#requirements), how the code is laid out in its [Development](README.md#development) section.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

`scripts/fake-upsd.py` is a fake `upsd` to see a blackout in the windows and in the notifications without pulling the plug. `ci/check-files.sh` checks the scripts and the packaging files, and `ci/fuzz.sh` fuzzes the reader of what a server answers. CI runs all of this, and more (CodeQL, cargo-deny, the packages installed in clean containers), on every pull request.

The screenshots are in `img/screenshots/`, taken with made-up data, never of a real computer.

## Review

Every pull request is reviewed before it is merged, and CI must pass. Expect questions about what a change does when something goes wrong: a server that is gone, a driver that is silent, a battery that drops all at once.
