# 0174. An empty program setting finds the program

- Status: Accepted
- Date: 2026-12-12
- Amends: [ADR 0012](0012-external-tools-and-zoxide.md), [ADR 0029](0029-files-and-directories-with-fd.md)

## Context

The settings that name a program, `ssh.program`, `zoxide.program`, `search.program`, and `search.fd`, defaulted to its usual name, `fd` for fd. Debian and Ubuntu install fd as `fdfind`, so `f f` said that fd was not installed where it was, unless the user set `search.fd`; on a host, fd already ran as `fdfind` where the shell did not find `fd` (ADR 0029). The editor of F4 was `$VISUAL`, else `$EDITOR`, else `vi`, with no setting, and ran even where `PATH` had none of them.

A word such as `auto` cannot stand for "find it", since a program may have that name.

## Decision

- **An empty program setting finds the program, and is the default.** `noc_tools::resolve` takes the first of the program's names that `PATH` has: `fd`, then `fdfind`; `rg`, `zoxide`, and `ssh` have one name each, which runs without a look in `PATH`. Where `PATH` has none, the first name runs, and fails as not installed.
- **A program that is set runs as it is**, a name in `PATH` or a path, never another in its place: `search.fd = "fd"` runs no `fdfind`.
- **`edit.editor` names the editor**, a list of a program and its arguments, as `shell.run` does: `["code", "-w"]`. Empty, the default, it is the first of `$VISUAL`, `$EDITOR`, `editor` (Debian's choice of an editor), `vi`, and `nano` whose program `PATH` has; a variable is split at spaces, as before. Where `PATH` has none, `$VISUAL` or `$EDITOR` runs, else `vi`. A leading `~/` in its program stands for the home directory, as in the other programs.
- **`ssh.config_file` is empty as well where it is not set**, as `config.toml` writes it: `config_file = ""` reads ssh's own files.
- **Programs are found each time they run**, in a blocking task where there is more than one name to look for, so that one installed meanwhile counts. About and `noc debug version` show the program that was found, and where; the Configuration dialog takes an empty field.
- On a host nothing changes: fd runs as each of `fd::NAMES` in turn, while the shell says 127.

## Consequences

- fd works on Debian and Ubuntu with no setting, as on a host.
- A `config.toml` that `noc config init` wrote before names each program, and keeps doing so: such a user finds `fdfind` only after clearing `search.fd`.
- A program named `auto`, or any other word, can still be set.
- The editor runs as one that `PATH` has, where before a `$VISUAL` that named none failed; one of `$VISUAL` and `$EDITOR` that is set but missing is passed over for `editor`, `vi`, or `nano`.
- `editor = [""]` names no program and fails to run.
