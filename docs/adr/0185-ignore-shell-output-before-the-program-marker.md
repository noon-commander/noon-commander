# 0185. Ignore shell output before the program marker

- Status: Accepted
- Date: 2026-12-21
- Amends [ADR 0178](0178-a-program-on-a-host-shows-that-it-runs.md)

## Context

A remote shell can print a greeting from a startup file such as `.bashrc` before it runs a command. Requiring the marker at the very start of stdout made `f /` and `f f` report that the host ran no programs. `f d` offered to download files even when the host had `diff`, and the panels lost the identity reported by `id`.

## Decision

`Session::spawn_in` discards stdout through the exact `noc-<16 random hex digits>\n` marker for this invocation. The greeting can contain arbitrary bytes and end without a newline. The remote command still prints the two parts of the marker with `printf` before `cd` and `exec`, so an echo of the command cannot stand in for the marker.

Keep only the longest suffix that could start the marker. Each read asks for at most the bytes still missing, since the caller reads the program's output straight from the same pipe. Continue draining stderr while waiting.

Allow up to 64 KiB before the marker. Once the first byte is discarded, allow 10 seconds for the complete marker, even if the shell keeps printing. This bounds the wait after a greeting without timing out a password prompt on a separate connection.

## Consequences

Exceeding the byte limit returns `SshError::NoPrograms`. Reaching EOF without the marker also returns `NoPrograms` unless ssh exits with 255, in which case `SshError::Exited` carries its diagnostics. The time limit returns `SshError::Timeout`. After the marker, the caller still sees the program's exit status, including 127 for a missing program.

This applies to `rg`, `fd`, `fdfind`, `diff` and `id`. Everything after the marker belongs to the program. The SFTP channel and commands typed at the command line use separate paths.
