# 0170. Panels read their directories again as they change

- Status: Accepted
- Date: 2026-12-11

## Context

A panel showed its directory as it was read last: a file another program made, removed, or renamed showed only after `R`, or after a job of Noon Commander's own read the directory again. mc reads a directory again when the panel gets the focus; Far and file managers of desktops watch it. Watching has costs of its own:

- Every listing of a directory opens it, and on Linux every open and read is an event of inotify: a panel that reads its directory again on every event reads it forever.
- inotify and FSEvents see what this machine does. On a network file system (NFS, SMB, sshfs, rclone) a change made on the server or by another client tells nothing here. SFTP has no notifications at all.
- Starting to watch a directory looks it up: `inotify_add_watch` on Linux, `realpath` for FSEvents on macOS. On a network file system that does not answer the lookup hangs, and nothing interrupts it.
- kqueue, which `notify` can use on macOS, holds a descriptor of each directory watched, so that its volume cannot be unmounted, and tells nothing of files changed in place.

## Decision

- **Every tab watches the directory it shows, and the one it goes to**, local or on a connected host. Nothing turns it off; `R` still reads a directory at once.
- **A local directory is watched through `notify` 9**, inotify on Linux, FSEvents on macOS, not recursively, for the events that change something alone (`EventKindMask::CORE`: create, remove, modify, rename), not those of access, so neither the panel's own listings nor a program reading files there tell of a change; inotify is not even asked for them. `notify` 9 pulls in `xxhash-rust`, for its poll watcher, which we do not use; its BSL-1.0, approved by the OSI and the FSF and compatible with the GPL, asks for its text with sources alone, so `cargo-deny` allows it.
- **Each local directory has a thread of its own** (`noc-watch`), which starts its watcher; the task that watches them all never waits for one. A directory on a file system that does not answer holds its thread alone, and is not tried again while that thread has not come back; it ends once it comes back, if no tab shows the directory any more.
- **The thread starts its watcher again when the directory at its path is another one**: inotify watches the inode it found, which `rm -rf dist && mkdir dist`, a rename, or an unmount leaves behind. Every 5 seconds it compares the device and inode at the path with those it watches, and the watcher tells when the directory itself was removed or renamed, as the inode may go to the directory made in its place; then the panels read it again too.
- **A directory on a network file system is also looked at every 5 seconds**, as KDE's `NFSPollInterval`: its size and modification time, through `stat`, in its thread. One on a host is looked at every 5 seconds through its connection, one request after the other, while the host is connected. A look that differs from the one before is a change; one that cannot tell, as without a session, is none. A directory gone, or one that cannot be read, is a change once.
- **Changes go as one**: 200 ms after the first, and at least a second after the last that went for that directory.
- **A panel reads its directory again as `R` would, without being asked**, the one it shows or the one it goes to, once it got there: no dots in its title (an exception to [ADR 0149](0149-dots-in-a-title-wait-for-what-the-window-shows.md), as the user waits for nothing), and its cursor stays on the entry it is on when the rows come, not when they were asked for. Esc does not stop that listing, and a new tab opened meanwhile reads its directory as quietly. It waits while the panel waits for a listing, which may have read the directory before the change, and while quick search runs, which goes by rows; a listing that comes during quick search is dropped, and asked again once the search ends. A hidden tab reads its directory once it shows, as after a job, but on a host no longer connected it connects only once asked, as a panel that shows. No change starts a connection. While another program has the terminal, changes only mark the panels.
- **A local directory the system would not watch is marked in the title of its panels**, as past the limits below: a crossed eye (nf-md-eye_off), `!` without icons, in the color of warnings, in place of the icon of the directory, which dots still take while it is listed. Not one on a network file system, which is looked at all the same, nor one not there, whose thread sees it come back. Its thread tries to watch it again once another thread let go of its watcher, and on Linux also every 5 seconds, as inotify's limits count every program of the user; on macOS the limit counts this process alone, and `notify` logs an error at each refusal. Once it watches, the panels read it again, and the mark goes. No dialog, no line of its own: the mark stays as long as it is true, and costs no room.
- **A directory gone, or that cannot be read, opens the dialog that `R` would**: `Cannot open the directory`, with Up as the default where the panel has nothing to show.
- **Panels on or in what a job moves or deletes are not read again** while the job runs: they follow it once it ends ([ADR 0122](0122-dotdot-stands-for-the-directory-shown.md)).

## Consequences

- Panels show what other programs do in their directories within a second, locally; on a network file system and on a host within about 5 seconds, of the directories that tabs show alone.
- On a network file system or a host, a file changed in place, which leaves the directory's time as it was, shows only after `R`. SFTP's times are whole seconds, and NFS keeps the attributes of a directory for up to `acdirmax` (30 to 60 seconds) unless mounted with `actimeo` or `noac`: a change may show late, or, in the second of the last look, not until the next change.
- On macOS FSEvents tells that a file was written only once it is closed, as XNU posts the change as it closes: a file kept open as it is written, as a download of Safari, shows as it grows only on `R`, or once it is closed. kqueue would tell of each write, but holds a descriptor of each file. On Linux inotify tells of each write.
- A change between the panel's listing and the first look at its directory is not seen until the next change.
- On Linux a directory made again at the path a panel shows is watched again within 5 seconds, and read again then; changes before that show then.
- Each local directory watched costs a thread, and on Linux an inotify instance, of the 128 a user has by default (`fs.inotify.max_user_instances`). On macOS `notify` watches at most a twelfth of the soft limit of open files, across the process (21 at the 256 that macOS gives programs started from the Dock or launchd), as FSEvents closes descriptor 0, the terminal, past about a tenth. One that cannot be watched goes to the log, and its panel, marked, reads it on `R` as before; network directories and hosts are still looked at. The limit is not raised, as the programs Noon Commander runs would get it too.
- A host gets one request every 5 seconds for each directory that tabs show on it.
- A directory that keeps changing is read about once a second, and back to back where a listing takes longer.
- Noon Commander's own operations, such as F7, read their directory again as before, and the change they made reads it once more.
