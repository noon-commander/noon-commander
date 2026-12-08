# 0136. Jobs remove in the directories they opened

- Status: Accepted
- Date: 2026-12-08

## Context

F8 counts the entries of a tree first, by their paths, then removes them by those paths, the deepest first. A program that can write in a directory of the tree could put a symlink in place of a directory below it, after it was counted or before: the removals of what it held then went through the symlink, so `remove_file("tree/sub/name")` removed `/outside/name`, and a delete of one tree removed files of another that the user could write. A move that copies, across file systems or hosts, or into a directory of the same name, removed each source by its path once copied, with the same hole. `rm -rf` and `std::fs::remove_dir_all` had it too, and close it by removing relative to directories they hold open (CVE-2022-21658).

## Decision

- **`Vfs::open_dir` opens a directory to remove in**, without following a symlink there, and **`Vfs::remove_in` removes an entry in it**. Locally, the directory is a file descriptor (`LocalDir`): `openat` with `O_DIRECTORY | O_NOFOLLOW` in the directory above, and `unlinkat` in it, with `AT_REMOVEDIR` for a directory. Whatever takes the path later, removals stay in the directory opened.
- **A delete, and a move as it removes its sources, keep the directories from an entry they were given down open**, to the one whose entries go now (`open_dirs.rs`, which both share). Their entries come one directory at a time, and all within a directory together, so each directory is opened once, in the one above it, and closed before it is removed. An entry they were given goes by its path, as the user named it.
- **A move removes a source only where its path still leads to it.** The copy reads each source by its path, which may lead elsewhere than the directory open by then, or to a file saved anew; so before it removes a source that is no directory, it looks at the path (`lstat`), which must lead to what was counted there, by device and inode. Else the source stays, which the log tells. A host tells no inodes, and removes by path, as it reads.
- **A directory that cannot be opened asks once**, as one that cannot be listed (`Step::List`): Skip keeps it with all in it, without asking again; one gone counts as removed, with all in it.
- **Over SFTP, a directory is looked at once** (`lstat`) as it is opened, and refused if it is not a directory. SFTP v3 removes by path only, so the path is all `SftpFs` keeps of it.
- Counting stays by path: a directory swapped before it is listed lists what the symlink leads to, which only makes the totals wrong.

## Consequences

- Locally, a directory swapped for a symlink while a job removes keeps what the symlink leads to: the job asks about the directory (`Too many levels of symbolic links` on macOS, `Not a directory` on Linux), and Skip keeps it.
- Over SFTP, a directory swapped after its look, while what it holds goes, still has its removals go where the symlink leads: the protocol has nothing to hold a directory by. The window is the time it takes to remove what is in the directory; a look before each removal would only narrow it, at a request for each.
- Locally, a job holds a descriptor for each level of the tree it is in, as `remove_dir_all` does; a tree deeper than the limit of open files (256 by default on macOS) fails there with `Too many open files`, and removes nothing outside it.
- The directories above an entry the job was given are resolved by their path, as `rm -rf path` resolves them.
- A copy still reads its sources, and writes its targets, by path: a source directory swapped meanwhile has what the symlink leads to copied, and nothing removed, and a target directory swapped has the copy written where that leads.
- A source that changed while a move ran, as a file an editor saved anew, stays: only what was counted goes. A path swapped away before the read and back before the look still passes, which reading sources in their open directories would close. Locally, each file a move removes costs an `lstat` more.
