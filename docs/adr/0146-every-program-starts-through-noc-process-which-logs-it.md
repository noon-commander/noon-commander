# 0146. Every program starts through noc-process, which logs it

- Status: Accepted
- Date: 2026-12-09
- Amends: [ADR 0012](0012-external-tools-and-zoxide.md), [ADR 0067](0067-a-log-file-for-each-run.md)

## Context

Noon Commander runs many programs: ssh for the master, each SFTP channel, `ssh -G`, `ssh -V`, `ssh -O exit`, and the programs of a host (`rg`, `fd`, `id`); zoxide, ripgrep, fd, the editor, the opener, and the shell of the command line. The log said almost nothing of them: the span of a master and its end, nothing of the others. Where a search found nothing, a host did not connect, or the editor did not open, the log could not tell what ran, with which arguments, in which directory, and how it ended; the only way to see the command line of ssh was to read the code that builds it.

`noc-ssh` and `noc-tools` start their programs each on its own, and neither may depend on the other.

## Decision

- **A crate of its own, `noc-process`**, which depends on no other `noc-*` crate, starts every child process outside tests: `noc_process::spawn(&mut Command)`. `noc-ssh`, `noc-tools`, and the binary, for the ssh of the command line, call it in place of `Command::spawn`, `output`, and `status`; `output` becomes `spawn` and `wait_with_output`.
- **It logs at `debug`**, under the target `noc_process`, in the span of whatever started it: `spawned` with the pid, the program, the arguments, and the working directory, or `cannot spawn` with why. Never the environment, which holds the token of the askpass bridge (ADR 0003). The text of a command of the command line goes in as typed, a command that starts with a space too, which the history leaves out: the log is the user's own, mode 0600, off at the default `info`.
- **`noc_process::Child` wraps tokio's** and logs, once, how the program ended, as soon as it is known: `exited` with the pid and the exit code or the signal, from `wait`, `try_wait`, `kill`, and `wait_with_output`. Dropped while the program runs, it says `dropped and killed`, for a `kill_on_drop` command or after `start_kill`, or `dropped and left running`, as for the opener that outlives its timeout and a command of the command line let go. `Running`, which kills the group of the editor or the shell itself, calls `start_kill` too, so that the log says so. Everything else of tokio's child is there through `Deref`.
- The line `ssh master exited` of `noc-ssh` goes: the end of the master is logged as that of any program, in its span `ssh_master`.

## Consequences

- `log.level = "debug"`, or `log.filter = "info,noc_process=debug"` for the programs alone, shows every program that ran and how it ended; at the default `info` the log is as it was.
- A program started without `noc_process::spawn` goes unlogged; review catches it, as it catches a program started outside `noc-ssh` and `noc-tools`.
- A search with ripgrep or fd logs a start and an end for each query typed: its lines grow fast at `debug`.
