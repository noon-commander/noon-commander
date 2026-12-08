# 0136. Jobs work through what they opened

- Status: Accepted
- Date: 2026-12-08

## Context

F8 counts the entries of a tree first, by their paths, then removes them by those paths, the deepest first. A program that can write in a directory of the tree could put a symlink in place of a directory below it, after it was counted or before: the removals of what it held then went through the symlink, so `remove_file("tree/sub/name")` removed `/outside/name`, and a delete of one tree removed files of another that the user could write. A move that copies, across file systems or hosts, or into a directory of the same name, removed each source by its path once copied, with the same hole. `rm -rf` and `std::fs::remove_dir_all` had it too, and close it by removing relative to directories they hold open (CVE-2022-21658).

A copy had the like by reading: a source directory swapped for a symlink had the files it leads to copied, maybe into a directory others read, and without `preserve` with the mode a new file gets. And by its attributes: `chmod` and `utimes` by path follow a symlink, so a copy, or a directory the copy made, swapped for one had them go to the file it leads to, as `cp -p` once did.

## Decision

- **`Vfs::open_dir` opens a directory**, without following a symlink there, and **`Vfs::remove_in` removes an entry in it**. Locally, the directory is a file descriptor (`LocalDir`): `openat` with `O_DIRECTORY | O_NOFOLLOW` in the directory above, and `unlinkat` in it, with `AT_REMOVEDIR` for a directory. Whatever takes the path later, removals stay in the directory opened.
- **A delete, and a copy or a move, keep the directories from an entry they were given down open**, to the one whose entries they read or remove now (`open_dirs.rs`, which they share). Their entries come one directory at a time, and all within a directory together, so each directory is opened once, in the one above it, and closed before it is removed. An entry they were given goes by its path, as the user named it.
- **A copy reads the files within a source in their open directory** (`Vfs::open_file_in`), without following a symlink there, and only as a regular file: a FIFO there opens without waiting for a writer, and anything else, a symlink too, is `VfsError::Changed`. A symlink within a source is read there too (`Vfs::read_link_in`). A file the user named is opened by its path, which follows a symlink, so it must be what the path names once it is open, by device and inode, else it is `Changed` too.
- **A move removes a file only while its name leads to the file the copy read, as it was when opened** (`FileReader::metadata`, `Vfs::symlink_metadata_in`), and a symlink to the one counted: the same device and inode, kind, size, mode, time, and owner. Else it asks, `It is not what the job found there` (`VfsError::Changed`), and Skip keeps the source.
- **Attributes go through what is open.** A file gets its permissions and time through the file being written, before it closes (`FileWriter::set_attributes`: `fchmod` and `futimens`, over SFTP `fsetstat`), and a directory the copy made through the directory opened at its path without following a symlink (`Vfs::set_dir_attributes`). The attributes set by path, which follow a symlink, go from `Vfs` (`set_permissions`, `set_modified`).
- **A directory that cannot be opened asks once**, as one that cannot be listed (`Step::List`): Skip keeps it with all in it, without asking again; one gone counts as removed, with all in it.
- **Over SFTP, a directory is looked at once** (`lstat`) as it is opened, and refused if it is not a directory. SFTP v3 reads, removes, and sets the attributes of a directory by path only, so the path is all `SftpFs` keeps of it, and a host tells no inodes to look by.
- Counting stays by path: a directory swapped before it is listed lists what the symlink leads to, which only makes the totals wrong.
- A copy writes its targets by path, into what a symlink to a directory there leads to, as [ADR 0123](0123-a-rename-to-a-free-name-replaces-nothing.md) has it: a target directory swapped for one meanwhile has the copy go where it leads, as one there before would.

## Consequences

- Locally, a directory swapped for a symlink while a job reads or removes in it keeps what the symlink leads to: the job asks about the directory (`Too many levels of symbolic links` on macOS, `Not a directory` on Linux), and Skip keeps it, copied no further.
- A file saved anew while a move runs, as an editor saves, moves as it is when the copy opens it; one saved, or written to in place, after stays, and the move asks about it, as it does about one whose mode or owner changed meanwhile.
- A symlink put in the place of a copy, or of a directory the copy made, no longer takes their attributes to another file: a directory's are a failure to set them, which asks.
- Over SFTP, a directory swapped after its look, while what it holds goes, still has its reads and removals go where the symlink leads: the protocol has nothing to hold a directory by. The window is the time it takes to work through what is in the directory; a look before each operation would only narrow it, at a request for each.
- Locally, a job holds a descriptor for each level of the tree it is in, as `remove_dir_all` does; a tree deeper than the limit of open files (256 by default on macOS) fails there with `Too many open files`, and reads and removes nothing outside it.
- The directories above an entry the job was given are resolved by their path, as `rm -rf path` resolves them.
- A copy into a directory that others can write lets them send part of it elsewhere, with a symlink to a directory put there before or while it runs, as `cp -r` does: new files go where the symlink leads, with the mode a new file gets unless the copy keeps attributes, and taken names ask as anywhere. Following only one's own symlinks, as Linux's `protected_symlinks`, would close that for symlinks there before; writing in the directories held open would close it while the copy runs, but not over SFTP, and would leave no way into one's own symlinked directories.
- Between the look at a name and its removal, a step apart, another file can still take the name and go in place of the one copied; no system call removes a file by its handle.
- Locally, each file a move removes costs an `fstatat` more, each file a copy reads an `fstat`, and each file the user named an `lstat`. Over SFTP the copy looks at nothing more: a host tells no inodes, and a look at what the reader opened would take a request more.
