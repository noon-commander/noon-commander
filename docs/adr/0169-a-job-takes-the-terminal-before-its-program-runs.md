# 0169. A job takes the terminal before its program runs

- Status: Accepted
- Date: 2026-12-11
- Amends: [ADR 0003](0003-askpass-bridge.md), [ADR 0054](0054-shell-run.md)

## Context

ADR 0054 runs a command of the command line and the editor of F4 as a job, in a process group of its own. Noon Commander gave that group the terminal once `spawn` returned, then sent it SIGCONT, so that a shell that had found itself in the background and stopped itself went on. Until that hand-over the group is in the background, and two things went wrong there:

- A program that stopped itself at once, as `sh -c 'kill -TSTP $$; …'`, was continued by that SIGCONT, and on Linux a child that was continued no longer reports its stop to `waitid`: `[stopped]` never showed, and the test of jobs failed now and then on Arch Linux.
- Without that SIGCONT, a program of the group other than its first, as the child of a shell without `-i`, or of a wrapper of the editor that does not `exec` it, that used the terminal before the hand-over stopped with SIGTTOU or SIGTTIN. Its SIGCHLD goes to its parent, not to Noon Commander, so nothing continued it: the screen hung until Ctrl+z and Enter.

Shells close that gap so: the child of a job takes the terminal itself, with SIGTTOU blocked, before it runs the program. In Rust that runs in a hook of `CommandExt::pre_exec`, which is `unsafe`; neither std, tokio, nor rustix starts a child in the foreground of a terminal. `unsafe` was denied but for `setsid` in the hook of `noc-ssh` ([ADR 0003](0003-askpass-bridge.md)).

## Decision

- **The child of a job takes the terminal before its program runs** (`job::take_terminal` in `noc-tools`): a hook of `pre_exec`, which std runs after the `setpgid` of `process_group(0)`, blocks SIGTTOU in its thread, gives its own group the terminal of fd 0 with `tcsetpgrp`, and puts the mask back. std's `spawn` returns once the program runs, so the group has the terminal before anything of it runs and before Noon Commander waits for it. A hook that fails, fails the start, as any error of `spawn`. A start that fails after the hook, as when the program is not there, takes the terminal back for Noon Commander's group, as a shell does once its child exits with 127; otherwise Noon Commander, left in the background, would stop with SIGTTOU at raw mode.
- **Noon Commander neither gives the terminal nor sends SIGCONT at the start.** A program that stops itself, at once or later, shows `[stopped]`. One that stops itself with SIGTTIN or SIGTTOU all the same goes on in front once `Running::wait` hears of it, as before.
- **It is the second exception to the ban on `unsafe`**, beside `setsid` in `noc-ssh`, and of the same kind: one hook of `pre_exec`, which calls only functions that are safe after `fork` (`sigemptyset`, `sigaddset`, `pthread_sigmask`, `getpgrp`, `tcsetpgrp`), allocates nothing, and returns errors as raw codes.

## Consequences

- No program of a job's group stops for the terminal before the group has it, and none that stops on its own is continued without Noon Commander hearing of it.
- std forks a child with a hook of `pre_exec` rather than start it with `posix_spawn`: a little slower, which a shell that reads its rc files does not show.
- `noc-tools` has `unsafe` code; AGENTS.md names both exceptions.
