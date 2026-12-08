# 0140. A copy between hosts replaces through a temporary name

- Status: Accepted
- Date: 2026-12-08

## Context

With `transfer.atomic_upload` off, a copy writes straight into its target, emptied first after Overwrite. Before that, a copy checks that the target is not its source by device and inode (`Metadata::same_object`), which SFTP does not report. So on a host nothing showed that the target was the source under another name: a hard link of it, or the file itself through another alias of the same host. The copy opened the source, then emptied the target, which was the same file, and read nothing: after the Overwrite the user had confirmed, both names were left empty. The same went for a copy between a host and the local file system where that reaches the host's files: on this machine through `localhost`, a home on NFS that both share, or an sshfs mount.

A temporary name alone does not save the file from F6. A move between two hosts copies, then removes its source, and the source is removed without a look where no inode tells what it was. F6 of a file to its own path through another alias, `atomic_upload` on or off, put the copy in the source's place and then removed it. A symlink went the same way, and so did the empty directories of a directory moved into itself.

A file that a copy replaces through a temporary name is a new file. Without Preserve it got the server's default permission bits, so a file of mode `0600` became `0644` under the usual umask. A file written directly keeps its own, as does one that a save replaces ([ADR 0137](0137-a-save-writes-under-a-temporary-name.md)).

## Decision

- **A file that may be its source goes through a temporary name**, with `atomic_upload` off too: `.name.noc-PID-N` beside the target, then the rename over it. Between hosts it may always be. Between a host and the local file system it may be where the two agree in size and in time to the second, which SFTP keeps, as looked at again just before the write. Elsewhere `atomic_upload` off still writes directly: new files, local copies, which compare inodes, and uploads, downloads, and a file that F4 sends back, whose size or time differ from what they replace. That is what the setting is for (ADR 0137): a server where the rename fails, or that refuses to set the permissions of a file.
- **The temporary file shows whether the target is the source.** Where no inode tells, the copy looks for the temporary name in the source's directory. If it is there, the target is in that directory. If the target's name there leads to the source, under the same name or one spelled otherwise, the copy fails with `SameFile` and removes the temporary file, as where inodes tell. A hard link of the source is a file of its own there, and the copy replaces it.
- **A move where no inode tells makes a symlink that replaces something under a temporary name** too, so that it can look the same way.
- **A move that goes into a directory already there, where no inode tells, looks first.** It makes an empty directory under a temporary name in the source and looks for it in the target. If it is there, the target is the source, and the move fails at once with `SameFile`, keeping all in it. Where it cannot be made, nothing shows, and each file within is looked at as it is copied.
- **A file that a copy replaces through a temporary name takes the permission bits of the file it replaces**, without setuid, setgid, and sticky, before any byte goes in, unless the copy preserves those of its source. This holds with `atomic_upload` on too, and for local copies. A server that refuses to set them, as some that keep files in object storage do, leaves the default ones, as before, and the log tells; the copy goes on, since it did before, and `atomic_upload` off would not spare a copy between hosts the temporary name.

## Consequences

- Overwrite of a hard link of the source on a host replaces the link with a copy of the file, and the source stays whole; nothing shows that it was a link.
- A copy that may replace its source needs, even with `atomic_upload` off, a rename that works and the right to make files in the target's directory, and a server without `posix-rename` puts the target aside first. The file it replaces is a new file, whose owner is the user who copied it, and the hard links stay with the old one.
- Each file that replaces something where no inode tells costs one more look in the source's directory, and each that a copy without Preserve replaces through a temporary name a request more to set its permission bits. A move into a directory already there costs a directory made, looked for, and removed, and that changes the time of the source's directory.
- A copy, not a move, into a directory that is its own source asks about each file in it and fails at each, rather than once.
- Size and time are no proof. A file written to between the two looks, or whose attributes NFS or sshfs keep from before, shows other ones, and a copy with `atomic_upload` off writes into it directly. Two files alike in both go through a temporary name and need a rename that works.
- Where a cache keeps the source's directory from before, as sshfs may for a few seconds, the temporary file may not show there, and the copy goes on as for another file.
