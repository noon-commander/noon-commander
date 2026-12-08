# 0144. F4 on a host edits the file a symlink leads to

- Status: Accepted
- Date: 2026-12-08
- Amends: [ADR 0080](0080-the-viewer-edits-opens-and-follows-its-file.md)

## Context

F4 on a host copies the file to the runtime directory, runs the editor on the copy, and sends the copy back ([ADR 0142](0142-an-edited-copy-asks-before-it-replaces-a-file-changed-meanwhile.md)). The copy job copies a symlink as a symlink, so F4 on a symlink to a file copied the link, with its text as stored, and the editor followed it on this machine. A relative link, or one to a path this machine does not have, failed with `Cannot edit`. One to an absolute path this machine has, as `/etc/hosts` or a dotfile under the same home, opened the local file: its changes stayed here, the copy that went back was the same link again, or, where the editor saved by a rename, a file that took the link's place on the host. The look at the file before the copy (`Effect::Sniff`) followed the link, so nothing showed.

## Decision

- **The look at the file resolves a symlink.** It reads the entry's own kind (`symlink_metadata`); a symlink is resolved by the host's SFTP server, `realpath` (`Vfs::canonicalize`), and the file there is looked at in its place: its kind, size, and start. Locally the same is done, and the editor still gets the path as it is.
- **On a host, F4 copies the file the symlink leads to and sends the copy back to it** (`Sniffed::real`). The copy keeps the symlink's name, by which the editor knows its kind, as `.bashrc`, and the symlink stays as it is. The question about a file changed meanwhile, and the error of one that did not go back, name the file it leads to. Panels on the symlink's directory and on that file's read them again; so do viewers on either.
- **A file on a host that cannot be looked at is not copied.** An error says why, under `Cannot edit` and its path, with Retry, which looks again. Copied anyway, a symlink that could not be resolved, as one that leads nowhere, would come here as a symlink again. A local file still goes to the editor all the same.
- **A directory is not copied**, nor what a symlink to one leads to, which the search of a tree may offer, as fd does not mark such a symlink as a directory: `Is a directory`, as F4 would copy all in it. A local one still goes to the editor.
- **A server whose realpath leaves the symlink**, as Go's pkg/sftp, gets that error: `The host does not tell where the symlink leads.` Following the link's text step by step would work there, at two round trips a step, for servers that are few.
- **`e` and F4 in the viewer on a file on a host look at it as F4 in the panels does**, rather than take what the viewer read, which does not tell where a symlink leads. A local file is still edited at once from what the viewer knows.

## Consequences

- F4 on a symlink on a host costs two round trips more before the copy; on any other file, none.
- `e` and F4 in the viewer on a file on a host read its start once more.
- A symlink to a symlink resolves to the last file, as realpath does; one in a loop is that error.
