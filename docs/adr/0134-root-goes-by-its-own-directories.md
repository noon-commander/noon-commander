# 0134. Root goes by its own directories

- Status: Accepted
- Date: 2026-12-07
- Amends: [ADR 0098](0098-owners-by-name-where-known.md)

## Context

Noon Commander took its directories from `HOME`, `XDG_*`, and `TMPDIR`, whoever ran it. `sudo` on macOS keeps `HOME` (`env_keep += "HOME MAIL"` in its `sudoers`), and `sudo -E` keeps `XDG_*` and `TMPDIR` too, on Linux as well, where `HOME` is set again. So `sudo noc` wrote `history.toml`, `recent.toml`, and its logs among the files of the user who ran it, each a new file renamed over the old one, root's with mode 0600, which that user could then not read: the next Noon Commander of that user failed on them. With `XDG_RUNTIME_DIR` kept, root made `/run/user/1000/noc`, which the user's next run refused as not its own. And ssh, run as root, takes its home from the user database, not from `HOME`: the location menu listed the user's hosts from their `~/.ssh/config`, and ssh connected to them with root's config and keys.

## Decision

- **Root goes by its own directories.** While the effective uid is 0, `HOME`, each `XDG_*`, and `TMPDIR` count only where root owns the directory they name, or, if it does not exist yet, the nearest directory above it, where it would be created. The others count as unset, and so do those whose directory cannot be read, as a mount closed to root: the home directory then comes from the user database, as ssh takes it, and the rest from that home, or `/tmp`. Other users go by the environment as before.
- **It is decided once, at start**, in `crates/noc/src/commands/mod.rs`, before anything is read. `noc-config` resolves the directories from the home directory and the variables it is given (`Paths::resolve`), and needs no `nix`.
- **`nix` reads root's home directory** (`getpwuid_r` through its `User`), besides the names of users and groups and the signal mask. rustix has no lookup of the user database, and `std::env::home_dir` reads `HOME` first.

## Consequences

- `sudo noc` has root's settings, workspaces, history, and logs, in `/var/root` on macOS and `/root` on Linux, and none of the user's; a `config.toml` to share is copied there. `--config` with the user's file is taken as given: root writes `hosts.toml` beside it, and the settings it changes, as its own.
- Noon Commander leaves none of its files in the user's directories. The files that earlier runs left there stay root's until `chown` gives them back.
- The programs it runs keep the environment `sudo` gave, `HOME` among it: the shell of the command line expands `~` to the user's home, where Tab completes `~/` from root's, and the editor and zoxide keep their files where `HOME` says. Giving them root's `HOME` is a decision of its own.
- The location menu lists root's hosts, those that ssh, run as root, connects to.
- Root that names a directory of its own, as `sudo XDG_CONFIG_HOME=/etc/noc noc`, or a home of its own in `HOME`, keeps it. One of another uid is not used, a bind mount into a container among them; `noc config paths` shows what is.
