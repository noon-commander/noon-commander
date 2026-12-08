# 0136. A delete removes in the directories it opened

- Status: Accepted
- Date: 2026-12-08

## Context

F8 counts the entries of a tree first, by their paths, then removes them by those paths, the deepest first. A program that can write in a directory of the tree could put a symlink in place of a directory below it, after it was counted or before: the removals of what it held then went through the symlink, so `remove_file("tree/sub/name")` removed `/outside/name`, and a delete of one tree removed files of another that the user could write. `rm -rf` and `std::fs::remove_dir_all` had this hole too, and close it by removing relative to directories they hold open (CVE-2022-21658).

## Decision

- **`Vfs::open_dir` opens a directory to remove in**, without following a symlink there, and **`Vfs::remove_in` removes an entry in it**. Locally, the directory is a file descriptor (`LocalDir`): `openat` with `O_DIRECTORY | O_NOFOLLOW` in the directory above, and `unlinkat` in it, with `AT_REMOVEDIR` for a directory. Whatever takes the path later, removals stay in the directory opened.
- **A delete keeps the directories from the target down open**, to the one whose entries go now. Its entries come one directory at a time, so each directory is opened once, in the one above it, and closed before it is removed. A target goes by its path, as the user named it.
- **A directory that cannot be opened asks once**, as one that cannot be listed (`Step::List`): Skip keeps it with all in it, without asking again; one gone counts as deleted, with all in it.
- **Over SFTP, a directory is looked at once** (`lstat`) as it is opened, and refused if it is not a directory. SFTP v3 removes by path only, so the path is all `SftpFs` keeps of it.
- Counting stays by path: a directory swapped before it is listed lists what the symlink leads to, which only makes the totals wrong.

## Consequences

- Locally, a directory swapped for a symlink while a delete runs keeps what the symlink leads to: the delete asks about the directory (`Too many levels of symbolic links` on macOS, `Not a directory` on Linux), and Skip keeps it.
- Over SFTP, a directory swapped after its look, while what it holds goes, still has its removals go where the symlink leads: the protocol has nothing to hold a directory by. The window is the time it takes to remove what is in the directory; a look before each removal would only narrow it, at a request for each.
- Locally, a delete holds a descriptor for each level of the tree it is in, as `remove_dir_all` does; a tree deeper than the limit of open files (256 by default on macOS) fails there with `Too many open files`, and removes nothing outside it.
- The directories above a target are resolved by their path, as `rm -rf path` resolves them.
- A move removes its sources by path still; it is to take the same way.
