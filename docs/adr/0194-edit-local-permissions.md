# 0194. Edit local permissions in File → Attributes…

- Status: Accepted
- Date: 2026-12-25

## Context

Changing permissions on a selection often means changing one bit, such as making scripts executable by their owner. Assigning the first file's mode to the whole selection can expose private files. A symlink can also lead outside the selected directory, and another process may change a name while the dialog is open.

## Decision

- `f E` edits attributes, alongside `f e` for editing contents ([ADR 0187](0187-file-commands-under-f.md)). The first operation is `chmod` on local regular files and directories. Use the marked entries, the Visual selection, or the entry under the cursor. On `..` use the directory shown. Leave its contents alone.
- Show Read, Write and Execute for Owner, Group and Others, with the octal digit below each column. A mixed bit keeps each entry's own value until the user sets or clears it. A mixed column has no single digit. The check boxes, octal field and symbolic mode describe the same change.
- Three digits set only the nine ordinary permissions. For example, entering `755` for `2750` yields `2755`. Four digits set all twelve bits, including setuid, setgid and sticky: `0755` clears them. Apply the mask to each object's own mode.
- Show **Follow symlinks** unchecked each time the dialog opens. Enable it only when the selection contains symlinks. With the box clear, show a single symlink's own mode read-only and skip symlinks in a larger selection. Never change a symlink's own permissions on macOS or Linux.
- Keep the title **Attributes**. For a single symlink, show its name and stored path with the panel status line's arrow and layout, without a file icon. The path may be relative or name another link. When showing the link's own mode, put the name in bold, disable editing and **OK**, and explain in an info callout that the link's permissions are read-only. Checking **Follow symlinks** removes the notice and puts the path in bold.
- Read the targets' modes only when the user checks **Follow symlinks**, in a new background task each time. Disable permission edits and **OK** during the read. Remove the targets from the selection when the user clears the check. Cancel any pending read on clearing the check or closing the dialog. Keep edits across toggles and ignore replies from earlier reads.
- Skip dangling links, cycles and special files. Put status messages in inline callouts below the plain file name, link row or selection summary and above the permissions. Report the first read error and count skipped links and unsupported entries. For several entries, also count the links included. Scroll the callouts with the summary. Keep the separate error callout beside **Octal** for an invalid mode.
- Use a single `noc-ops` job, even for one entry. Check the original selection against the opened object before changing it, including the link and target when following a symlink. Change permissions through the verified descriptor ([ADR 0136](0136-jobs-work-through-what-they-opened.md)). An open failure is a job error. Read back the mode because a successful system call can leave a special bit clear.

## Consequences

- All hard links to the same file share permissions. A job changes an object once. When following links and removing search permission, handle files first, then directories deepest first. At equal depth take links first, since a link can pass through a selected directory. This ordering reduces the chance of losing access during the job. The original selected name and the verified descriptor govern the change.
- The worker checks cancellation before writing. Aborting waits for an operation already in progress and leaves completed changes in place.
- The descriptor keeps a later rename from redirecting the change. Comparing the old mode and setting the new one are separate system calls, so a concurrent change to that same inode can still be overwritten.
- On Linux, if read access is denied, use `O_PATH` and change the pinned object through the process's own file descriptor directory on procfs. This path requires `openat2` and a usable `/proc`. Refuse the change if the directory or the identity of the handle cannot be verified.
- On macOS an owner who removes read access, for example by setting `000`, may need the system `chmod` to restore it. Changing permissions by the original pathname after an open failure would allow a replacement to take the change.
- SFTP v3 cannot provide the same identity checks for the selected objects. The command stays local and leaves the shared `Vfs` interface unchanged.
