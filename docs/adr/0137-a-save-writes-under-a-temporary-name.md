# 0137. A save writes under a temporary name

- Status: Accepted
- Date: 2026-12-08
- Amends: [ADR 0059](0059-one-dialog-saves-a-file.md)

## Context

The dialog of saving ([ADR 0059](0059-one-dialog-saves-a-file.md)) wrote straight into the file: a new one, or after Overwrite the one there, emptied first. A write that failed, as on a full disk or on a host that refused the rest, left that file cut short or empty, and what it held was gone. Copies have had a temporary name for this all along, unless `transfer.atomic_upload` is off.

The app kept the bytes of a save by its path alone. Two saves to one file, as Save… in two windows of checksums, or a Retry while another save there was under way, took each other's place: the end of the first took the bytes of the second, whose own end then found nothing and was dropped, so Retry or Overwrite could write what the other save had. Both wrote into the same file at once too.

## Decision

- **A save writes under a temporary name and renames it to its name once complete**, as an atomic copy does (`noc_ops::write`): `.name.noc-PID-N` beside it, then the rename that replaces a file only after Overwrite and never a directory ([ADR 0123](0123-a-rename-to-a-free-name-replaces-nothing.md)). A failure leaves the file there whole and removes the temporary one.
- **A file replaced gives the new one its permission bits**, without setuid, setgid, and sticky, before any byte goes in. A symlink there is replaced, not what it leads to, as an atomic copy does.
- **A directory there is an error at once**, `A directory has that name`, rather than a question whose Overwrite could only fail.
- **`transfer.atomic_upload` off writes directly**, as before, for a server where the rename fails, or that refuses to set the permissions of a file: a directory there is then asked about first, as a file is, and Overwrite fails on it.
- **A temporary file that may be left is remembered**: one whose removal failed, and one whose making failed, as a host may make it though its answer is lost.
- **Saves to one file go one after another.** The app keeps a queue for each path (`App::saving`): the first save writes, and the others wait until it ends, each with its own bytes and whether it replaces. A Retry or an Overwrite joins the queue as any save does.
- **What a failed save could not remove, the next save there removes first.** On a host whose connection was lost, the temporary file stays; the tasks keep its name for the path (`Tasks::unsaved`), and the next save to that path, as its Retry, removes it before it writes, as a copy does with what it left ([ADR 0064](0064-jobs-wait-for-a-lost-host.md)).

## Consequences

- A full disk, a quota, or a host that refuses the rest no longer loses the file a save was to replace. Locally the file is flushed, not synced, as a copy's is: a network file system that tells of a full quota only as the file closes still has the rename go over the file.
- A file saved over is a new file: its owner is the user who saved it, and its hard links and ACLs stay with the old one. Writing it needs the right to write in its directory, not only in the file.
- A save over a file makes the new one with the default mode and narrows it to the old one's before any byte goes in; another user may open it in between.
- What a save left on a host stays, hidden, if no save to that path comes again in that run, as when its question was answered with Cancel or Rename….
- Quitting waits for a save under way, then makes those that wait for it, asking nothing: a name taken by then is told on the terminal ([ADR 0138](0138-quitting-says-what-it-waits-for.md)).
- A save whose write hangs, as on a host that says nothing, holds the saves to that file behind it, with no window to tell. Connection asks about the host after `ssh.sftp_timeout_secs` ([ADR 0099](0099-connection-asks-about-a-host-that-says-nothing.md)), and Reconnect or Cancel ends the write. A window of its own, with Cancel, is on the roadmap.
