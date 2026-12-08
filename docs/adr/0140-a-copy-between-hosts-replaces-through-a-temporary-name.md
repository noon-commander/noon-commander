# 0140. A copy between hosts replaces through a temporary name

- Status: Accepted
- Date: 2026-12-08

## Context

With `transfer.atomic_upload` off, a copy writes straight into its target, emptied first after Overwrite. Before that, a copy checks that the target is not its source by device and inode (`Metadata::same_object`), which SFTP does not report. So on a host nothing showed that the target was the source under another name: a hard link of it, or the file itself through another alias of the same host. The copy opened the source, then emptied the target, which was the same file, and read nothing: after the Overwrite the user had confirmed, both names were left empty.

## Decision

- **A file that replaces something, where neither side reports inodes, goes through a temporary name**, as with `atomic_upload` on: `.name.noc-PID-N` beside the target, then the rename over it. That covers a copy within one host and one between two hosts.
- **Elsewhere, `atomic_upload` off still writes directly**: new files on a host, local copies, which compare inodes, uploads, downloads, and a file that F4 sends back to its host. Those are what the setting is for ([ADR 0137](0137-a-save-writes-under-a-temporary-name.md)): a server where the rename fails, or that refuses to set the permissions of a file.

## Consequences

- Overwrite of a hard link of the source on a host replaces the link with a copy of the file, and the source stays whole; nothing shows that it was a link.
- A copy between hosts that replaces a file needs, even with `atomic_upload` off, a rename that works and the right to make files in the target's directory, and a server without `posix-rename` puts the target aside first. The replaced file is a new file, with the owner and hard links that ADR 0137 describes, and, without Preserve, the server's default permission bits rather than those of the file it replaces.
- F6 of a file to its own path through another alias of its host still loses it, with `atomic_upload` on too: the copy arrives whole, then the move removes its source, which is that copy. Telling two aliases of one server apart is outside this decision.
- A host whose files the local file system reaches too, as this machine through `localhost`, a home on NFS that both share, or an sshfs mount, is not told from another: a copy between it and the local file system, with `atomic_upload` off, still writes directly and still empties a source that the target leads to.
