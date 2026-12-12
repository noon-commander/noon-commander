# 0172. Links are made in the dialog of copies

- Status: Accepted
- Date: 2026-12-12
- Amends: [ADR 0043](0043-one-dialog-for-copy-and-move.md)

## Context

Noon Commander made no links. mc makes them with Ctrl+x s, Ctrl+x v, and Ctrl+x l, an absolute symlink, a relative one, and a hard link, for the entry under the cursor alone, in a dialog of two fields: what the link points to and where it goes; Ctrl+x Ctrl+s changes what a symlink holds. Far's Alt+F6 links the marked entries into the other panel, in one dialog for every kind. yazi and ranger link the entries yanked into the directory shown. The panels keep mc's letters of Ctrl+x under `f`, and the dialog of F5 already takes marked entries to the other panel, with completion, Ctrl+x, and Visual mode.

## Decision

- **`f s`, `f v`, and `f l` make an absolute symlink, a relative symlink, and a hard link** to the marked entries, or the one under the cursor, or on `..` the directory shown, as F5 takes them: in Visual mode the rows selected, after Ctrl+x those of the other panel.
- **They open the dialog of F5** (`tui/transfer.rs`): one field, which opens with the other panel's directory, where the links go, and Tab completes. Its words alone differ, `transfer-*` with `$kind` `symlink`, `relative-symlink`, or `hard-link`, and it has no Preserve attributes, which a link has no use for, and which keeps its setting for copies. The key decides the kind, as F5 and F6 decide theirs.
- **A link goes where a copy would**: into a directory, or a symlink to one, under the name of its source; a single source's link is the path typed, which names it; several make the directory. A link goes on the machine of what it leads to: a target on another host than the sources, or local for those of a host, is an error with Change….
- **What a symlink holds.** An absolute one, the path of its source as the panel shows it, as mc writes it. A relative one, the path to its source from where the link is, once the directories of both are resolved by the file system or the host's SFTP server (`Vfs::canonicalize`), as `ln -sr` writes it; the source itself is not resolved, so a link to a symlink leads to that symlink. A hard link is another name of the source: locally of a symlink itself, on a host through `hardlink@openssh.com`, without which the server makes none (`VfsError::Unsupported`, `The SFTP server cannot do this`), with no Retry, which would fail again; the system refuses a directory.
- **A job makes them** (`noc_ops::link`), as a copy is made: its window, with Background, Pause, and Abort, and its gauge by entries, as a delete's; a failure asks with Retry, Skip, and Abort. A taken name asks as a copy's does ([ADR 0060](0060-the-question-about-a-taken-name.md)): Overwrite, Skip, Rename…, Abort; its combo box offers to ask about each name after it or do the same, not to weigh sizes or times, which a link has none of its own. Overwrite makes the link under a temporary name beside the name and renames it over what is there (`noc_ops::rename`), so that the name never goes; what a server without `posix-rename` put aside, and could not put back, comes back once the failure is answered. A directory there fails, and so does the source itself: by device and inode, a hard link of it too, or where no inode tells, as on a host, once the link made under a temporary name shows in the source's directory and the name is the source's there, or it spelled otherwise. One by its own path fails before the job reports, and goes back to the dialog, as for a copy.
- **`f S` changes what the symlink under the cursor holds**, or on `..` the directory shown, if it is a symlink, as mc's Ctrl+x Ctrl+s: a dialog whose field holds its text as stored, which Tab completes from the symlink's directory, but for `~`, which a symlink holds as typed. OK makes a symlink of what is typed under a temporary name beside it and renames it over the old one, so that the name never goes (`noc_ops::retarget`); quitting waits for it, as for a rename. Anything else under the cursor, and a text that is not UTF-8, say so; a failure has Retry. `S`, as Ctrl after `f` would leave the group's letters.
- **`g s` goes where the symlink under the cursor leads**, or on `..` the directory shown: to the directory of what it leads to, all the symlinks on the way resolved by the file system or the host's SFTP server, as ranger's `g L`, with the cursor on it there, as a jump, which Ctrl+o comes back from; a panel that went elsewhere meanwhile stays there. A directory too, which Enter opens through the symlink. One that leads nowhere fails with Retry; a server whose realpath leaves symlinks, as Go's pkg/sftp, says so, as F4 does ([ADR 0144](0144-f4-on-a-host-edits-the-file-a-symlink-leads-to.md)). vim's `g s` sleeps; yazi's `g f` views here.
- **The menus**: File has Symlink…, Relative symlink…, Hard link…, and Edit symlink…; Go has Follow symlink.

## Consequences

- A relative symlink costs a round trip on a host for each directory a job resolves, once a job.
- A host whose realpath resolves no symlinks gets a relative symlink through a symlinked directory wrong.
- mc's dialog takes any text for a new symlink, as one to what is not there yet; `f s` links to what is there, and `f S` changes the text after.
- Links may go into a directory within a source, as `ln -s` lets them, where a copy fails.
