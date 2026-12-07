# 0123. A rename to a free name replaces nothing

- Status: Accepted
- Date: 2026-12-04

## Context

F6, Shift+F6, and a copy written under a temporary name looked at the target first and renamed after: a name that was free when looked at was taken for a rename that replaces. Locally `rename(2)` replaces a file, and over SFTP so does `posix-rename@openssh.com`, which OpenSSH has and the client sends wherever the server has it. So two moves to the same free name, or a program that wrote there in between, lost the first file without the question about a taken name, and both said they had done their work.

The protocol's own rename replaces nothing, and OpenSSH's server makes it a link of a file to its new name and the removal of the old one, but the client sends `posix-rename` in its place and has no way to send the other.

## Decision

- **`Vfs::rename` takes `replace`**, as `create_file` does. Without it, anything at the target is `AlreadyExists`, the target untouched.
- **Locally, one step**: `renameat2` with `RENAME_NOREPLACE` on Linux, `renameatx_np` with `RENAME_EXCL` on macOS, both `rustix::fs::renameat_with`. A file system that has neither (NFS, SMB, some FUSE), which says `EINVAL`, `ENOTSUP`, or `ENOSYS`, has the target looked at first and then renamed.
- **Over SFTP, a link**: where the server has `posix-rename` and `hardlink@openssh.com`, a file is linked to its new name, which fails if that is taken, and its old name removed; should the removal fail, the link goes again. A server without `posix-rename` gets the protocol's rename. A directory, a symlink, or a file the server does not link (no links on its file system, or links only to their owner) has the target looked at first, then `posix-rename`.
- **Callers pass `replace` only where the target was asked about**: Overwrite (ADR 0060), or the entry under its own name spelled otherwise. Where a rename cannot replace, the target goes aside under a temporary name, the rename goes with `replace` off, and the target goes back if it fails, else away; a directory does not go aside.
- **A rename to a name taken since it was looked at** is the question about a taken name, in F5, F6, and Shift+F6, which the answers for the rest answer too. A copy written under a temporary name keeps it meanwhile, and renames it as answered: over what is there, to the name Rename… gave, which asks again if that is taken too, or not at all, removed.

## Consequences

- Two jobs, or a job and another program, that go to one free name no longer lose a file: the second asks.
- Where there is no one step, the name can still be taken in between and replaced: locally on file systems without `RENAME_NOREPLACE` or `RENAME_EXCL`, and over SFTP for symlinks and files that take no link. A directory replaces only an empty directory there.
- Over SFTP, a file renamed to a free name costs a `stat` and two requests in place of one, and is no longer one step: a job dropped, or a connection lost, between the link and the removal leaves the file under both names, nothing lost. A Retry then asks about the taken name, which SFTP cannot tell is the file itself, and Overwrite renames one name of the file to the other, which does nothing: the move says it is done, and the old name stays.
- Between the two requests, a file that another program puts at the old name, as an editor saves by renaming, is removed in place of the file linked; and one put at the new name before a removal that failed goes with the link. SFTP tells no inodes to check them by. The window is one round trip; OpenSSH's own rename has it too, on the host.
- A rename that fails after its target went aside loses nothing. A target that cannot go back, as when the connection is lost, stays under a name in sight beside its own, `name.noc-PID-N`, which the log tells, until the job puts it back once the failure is answered; Shift+F6, and a job dropped between the two renames, leave it there.
- `posix-rename` with `replace` replaces, so its plain failure is no taken name: it may be another file system, which a move copies across without putting the target aside.
- A copy written under a temporary name whose target was taken meanwhile is not written again. Rename… to a directory on another file system cannot take the temporary file there, which is a failure to rename: its Retry asks again and copies the file again. A copy written directly, without a temporary name, that finds its name taken as it creates the file is a failure to create, whose Retry asks.
