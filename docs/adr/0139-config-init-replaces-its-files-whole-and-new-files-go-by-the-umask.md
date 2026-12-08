# 0139. Config init replaces its files whole, and new files go by the umask

- Status: Accepted
- Date: 2026-12-08

## Context

`noc config init --force` opened `config.toml` and `hosts.toml` emptied, then wrote the defaults into them. A write that failed after that, as on a full disk, left a file that worked empty or cut short, though the command said it failed: the attempt to reset the settings lost them. It also wrote without the lock on the directory that every change of those files holds, so a change that the Configuration dialog was saving at that moment could write its old text over the defaults.

Every other write of the files of `noc-config` replaces the file atomically (`write_atomic`), and a new file got mode 0600 there, whatever the file. That was meant for `history.toml`, whose commands may hold secrets, but it reached `config.toml` and `hosts.toml` when the Configuration dialog or F4 in the location menu made them, while `noc config init` made them by the umask, 0644 under the usual one; `workspaces.toml` and `recent.toml` were 0600 too. One file had a mode by how it came to be.

## Decision

- **`noc config init --force` replaces each file atomically**, as every change of it does: a temporary file beside it, then a rename; a failure leaves the file there whole. A symlink there is followed, so what it leads to is replaced and the link stays, and the file keeps its permission bits. Without `--force`, a file there is still an error, and a new one is made in one step that fails if one appeared meanwhile.
- **`noc config init` holds the lock on the directory** while it writes each file, as a change of the file does.
- **A new file goes by the umask**, as any program's: `config.toml`, `hosts.toml`, `workspaces.toml`, and `recent.toml`, however it came to be. **`history.toml` alone is made with mode 0600**, as its commands may hold passwords and tokens; so are the logs, which `noc-config` does not write ([ADR 0067](0067-a-log-file-for-each-run.md)).
- **A file there keeps its permission bits**, whatever it is, as before.

## Consequences

- A failed `noc config init --force` leaves the settings as they were.
- A file that `--force` replaces is a new file, as one that a save replaces ([ADR 0137](0137-a-save-writes-under-a-temporary-name.md)): its owner is the user who ran it, and its hard links, ACLs, and extended attributes stay with the old one. It needs the right to write in the directory, not in the file, so it replaces a read-only file, and fails in a directory that cannot be written to; a broken symlink there becomes a file of its own, by the umask.
- On a new install, `workspaces.toml` and `recent.toml` can be read by other users where the umask and the directories above them let them: the directories of the workspaces, the mount points of the volumes used, and the aliases of the hosts. Files made before keep their 0600.
