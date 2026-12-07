# 0133. One description of the app

- Status: Accepted
- Date: 2026-12-07
- Amends: [ADR 0005](0005-rename-to-noon-commander.md)

## Context

The app said what it is in three ways. The README and the README of the release tarball: "A two-panel terminal file manager for macOS and Linux, written in Rust, where SFTP hosts work just like the local disk." Help → About: "A two-panel terminal file manager in the style of Midnight Commander, for local files and SFTP alike, through the system's OpenSSH client." `noc --help`, the packages, `docs/architecture.md`, and the doc comment of `crates/noc/src/main.rs` said ADR 0005's "A Rust-based terminal file manager for macOS and Linux, focused on seamless local and SFTP file operations." Each was written on its own, and nothing told them to agree.

## Decision

- **The description is the first sentence of the README**: "A two-panel terminal file manager for macOS and Linux, written in Rust, where SFTP hosts work just like the local disk." It replaces the one of ADR 0005.
- **It says it word for word** in `help-about-description` (Help → About), in the `description` of the root `Cargo.toml` (`noc --help`, and the doc comment of `crates/noc/src/main.rs`, which takes it from there), in `packaging/tarball/README.md`, and, after "is a", in `docs/architecture.md`.
- **The packages say it short**: "Two-panel terminal file manager where SFTP hosts work just like the local disk", in the `desc` of Homebrew and the `pkgdesc` of the AUR, which add what sets them apart after it. Homebrew wants a `desc` of at most 80 characters that starts with no article; the AUR shows it in one line of a list.
- **A test checks it**, in `crates/noc/src/tui/help.rs`: About against `Cargo.toml`, the files above against About, the short form against About without its middle, and the templates of the packages against the short form.
- **The project description at the top of `AGENTS.md` stays its own**: it tells agents how the app is built, not users what it is.

## Consequences

- A change of the description changes them all at once, or the tests fail.
- The packages get the new description with the next release.
