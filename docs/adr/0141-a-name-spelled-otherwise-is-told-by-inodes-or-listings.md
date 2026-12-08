# 0141. A name spelled otherwise is told by inodes or listings

- Status: Accepted
- Date: 2026-12-08

## Context

F5 and F6 within one file system refuse a target that is a source or in one. They tell so by where the paths lead, the symlinks on the way resolved (`Vfs::canonicalize`), compared byte for byte. That misses one place under two paths that realpath does not make one:

- A file system that ignores case where realpath keeps the case as typed: locally on Linux, as vfat, exFAT, SMB, or ext4 with casefold, and on any host whose OpenSSH server resolves paths itself and keeps them as typed. Moving `Photos` into `photos/sub` went into itself; where its rename failed as crossing file systems, the copy that took over removed the source as it went.
- A bind mount, or another mount of the same tree, which no path shows to be the source.
- A symlink in the target whose text spells the source otherwise, which a host keeps as written.

## Decision

- **Where the backend tells inodes, as locally, they decide.** Before it counts, the job takes the device and inode of the target's directory and of each directory it is in, one `stat` each, and a source among them fails as in it (`IntoItself`). As it copies, a directory that it goes into and that is one of those the sources hold, by device and inode, fails at any depth: `SameFile` if it is a source the job was given, else `IntoItself`.
- **Where no inode tells, as over SFTP, names spelled otherwise are suspected, and listings decide.** Two paths whose names agree, component by component, once folded as `noc_pattern::fold` folds them (NFC, then Unicode's case folding), but not byte for byte, may be one. They are one where both are there and the directory of each pair of names spelled otherwise does not list both: a file system that ignores case keeps one entry for both, under one spelling, maybe neither of the two typed, and one that minds case lists both where both are there. The job asks for both entries at once and then lists those directories, only where the names agree so, and keeps for the rest of the job each pair a directory lists both of, as a merge goes into many directories below the same two. Attributes would not do: a copy made with Preserve agrees with its source in all of them.
- **What is told so:** a target's directory in a source spelled otherwise, before the job counts; and a directory that the copy would go into, as it does: where the copy reached it from a directory it went into, which was told so, only at the depth of a source, so that the directories below cost nothing more. A file whose target is the source spelled otherwise is told by the question about its name and its temporary file ([ADR 0140](0140-a-copy-between-hosts-replaces-through-a-temporary-name.md)), not before the job counts, which would cost a host a request for each.
- **One entry under its own name spelled otherwise is told so too**, as where a rename gives it that spelling (`spelling.rs`): where no inode tells, the two names agree once folded, the two entries in their metadata, and the directory lists one entry alone whose name agrees with them so, not under the name typed. Metadata alone took for it another file alike in all of it, as an empty one, and Shift+F6 to that file's name in another case replaced it without asking.
- **`noc-ops` depends on `noc-pattern`**, which folds names for the searches already, so that a name compares the same here as in the panels' searches. `noc-pattern` depends on no other `noc-*` crate.

## Consequences

- Locally a job costs one `stat` for each directory the target's directory is in, and one `lstat` for each source; on a host, one look at the target's directory. Names spelled otherwise cost two looks and a listing of each directory where they differ, once for each pair of them that a directory lists both of, and each time for a pair it does not, which fails the copy.
- A file system that folds names otherwise than Unicode does, as some that fold ASCII alone, may take for one a name that the job does not suspect, and the other way round.
- A server whose realpath resolves no symlinks, as Go's `pkg/sftp`, still shows nothing of a symlink into a source.
