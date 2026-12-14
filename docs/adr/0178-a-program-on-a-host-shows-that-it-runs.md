# 0178. A program on a host shows that it runs

- Status: Accepted
- Date: 2026-12-14
- Amends: [ADR 0028](0028-programs-on-hosts-without-a-terminal.md)

## Context

Noon Commander runs `rg`, `fd`, `fdfind`, `diff`, and `id` on hosts ([ADR 0028](0028-programs-on-hosts-without-a-terminal.md), [ADR 0175](0175-f-d-shows-what-differs-in-the-viewer.md)). A host that serves SFTP alone, with `ForceCommand internal-sftp` or a shell such as `nologin`, runs none of them: it prints nothing, or its refusal, and ends. `f /` and `f f` took that for a search that found nothing, and `diff` would take it for two files that are the same. That `id` answered once the host connected ([ADR 0097](0097-the-mode-and-the-owner-set-apart-what-is-ours.md)) would tell for the connection only over a master, whose sshd keeps the configuration it read; `id` runs only there, and without multiplexing each program connects anew, to an sshd that reads its configuration again, which an administrator may have changed meanwhile.

## Decision

- **Each program shows that it ran.** The remote command of `Session::spawn_in` starts with a line of its own, `printf '%s%s\n' 'noc-' '<marker>'`, before the `cd` and the `exec`, where the marker is 16 random hex digits (`runtime::random_hex`), new for each program. `noc-` and the marker are two words, so that a host that echoes the command prints no such line.
- **`spawn_in` gives the child once that line came first on its stdout**, which then holds what the program prints. Where something else comes, or nothing, `SshError::NoPrograms`; where ssh ends with 255 before the line, as when it cannot connect, `SshError::Exited` with ssh's last words. Meanwhile it reads what ssh says on stderr, which under `-vvv` could fill the pipe and hold ssh up before the line, and drops it once the line came; it reads stdout first, which ssh writes no later, so that what the program says on stderr stays for the caller. The check is in `noc-ssh`, for every program on a host, with multiplexing or without.
- **The host's task starts each program as it is asked** (`HostRequest::Spawn`) and gives it once it runs there, or why not; one whose asker no longer waits goes.
- **`f /` and `f f` say `The host runs no programs: it may serve SFTP alone`** in place of the rows; `fdfind` is not tried after `fd`.
- **`f d` runs `diff` on the host where both sides are on one**; a host that runs no programs needs the same copies as a host without `diff`, as its shell says with 127 (`Done::NoDiffOnHost`).
- `id` tells who the connection runs as, and nothing more.

## Consequences

- A program shows in the output only once the shell ran the line before it; a failed `cd` or a missing program still prints the marker first, so that 127 still tells a missing program, as fd's fallback to `fdfind` and `f d` need. bash, dash, and fish 4 run the line alike.
- Without multiplexing `f d` on one host runs `diff` there too, which connects once more, and may ask once more for a password.
- A host whose shell prints something on stdout before any command, as a `.bashrc` that echoes, runs no programs for Noon Commander; its output would have spoiled what ripgrep and fd print anyway.
- fake-ssh, the test double, runs no remote command under `FAKE_SSH_REFUSE`, which it prints in its place.
