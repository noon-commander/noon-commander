# 0181. Diff compares trees as it walks them through the VFS

- Status: Accepted
- Date: 2026-12-17
- Amends [ADR 0175](0175-f-d-shows-what-differs-in-the-viewer.md)

## Context

`diff -r` follows symlinks inside directories. When comparing copies of remote trees, an absolute link led to a local path, and a relative link could lead outside the copy. Two hosts could appear to agree because both copies pointed to the same local file. Even copying just the paired files together would leave the viewer waiting through a whole directory walk and all the downloads, with little indication of what was happening.

## Decision

- Walk both directories through the VFS, locally, on one host and across machines. A symlink under the cursor still stands for its target. Inside a tree, list entries without looking up link targets. Match names byte for byte and descend only into pairs of directories.
- Report a one-sided entry once, even a directory. Report a type mismatch without opening either side. An unreadable entry or a pair of special or unknown files makes the comparison incomplete.
- Compare the stored bytes of two symlinks, including dangling links and cycles. Show a change as a one-line unified hunk with the two paths, escaping line breaks and non-text bytes. This gives it the same highlighted rows as file text and keeps it in the raw comparison.
- Run `diff -u -- left right` only for pairs of regular files. On one host, run it there. If the host cannot run it, or the sides are on different machines, ask before downloading paired files. No pairs means no question, transfer or external command.
- Use one worker for the walk and comparison. Start comparing pairs as soon as the first directory is listed. On the first download, ask once for the comparison and create a private directory. Use `left` and `right` for the remote sides of the current pair. Remove the files before advancing. Keep the original timestamps and show the original paths in headers, messages and errors. Set mode `0600` so a file readable through group permissions on the host stays readable by its new owner.
- The same restriction to regular files applies to a download of a single selected file. If it changed to a directory or link after selection, the job reports a change. A failed or cancelled copy cannot supply a comparison. Even on disconnect, wait for the worker to confirm that it created the directory before removing it.
- For both kinds of comparison, create and open the private directory through a handle to the runtime directory. Check the opened directory against the device and inode recorded immediately after creation. Create and remove downloads through the private directory's handle. Keep a handle to each file created exclusively, even during a partial transfer. Check the names against the handles without following symlinks before running `diff` and before removing each file or the empty directory.
- A walk keeps the directory open across pairs. A single-file download hands it to `Tasks` before reporting completion, so quitting can remove the copy even if the viewer never receives the report.
- When quitting, stop comparisons and wait for cleanup within the jobs' five-second limit ([ADR 0138](0138-quitting-says-what-it-waits-for.md)). Remove copies waiting for the next download or comparison. A download that finishes after shutdown starts removes its own copy.
- Open one Diff job dialog over the viewer as soon as the walk starts. Keeping progress over the text lets the dialog open and close without shifting the rows. Show the operation, path, bytes of the current download, elapsed time and counts of directories listed, file pairs compared and differing entries. The gauge stays indeterminate because the walk has no known total.
- Background, the default, hides the dialog. The only other button is Abort. Esc in the dialog asks before aborting ([ADR 0102](0102-abort-asks-first.md)). Esc in the viewer closes it and stops the walk, including any pending transfer or comparison.
- On Abort, keep the differences already shown in the current layout and position, with a `Comparison aborted.` warning. Before the first differences arrive, restore the previous result on `R` or close a new viewer. The same applies when the user declines a download or gives up a host ([ADR 0182](0182-cancelling-viewer-operations.md)).
- While the walk runs, `f j` in its viewer brings the same dialog back with the latest progress and the focus on Background. In the panels `f j` still lists all jobs. To leave `f` free to start this sequence, the viewer drops the whole-page shortcuts `f` and `b`. Space scrolls like Ctrl+f.
- A download question can arrive while the user presses Enter for Background. Accept Copy only once the question has appeared in full. Confirming Abort dismisses any pending download question immediately, including one that arrived behind the confirmation.
- Append complete groups of differences in walk order. After Background the reader can scroll, switch wrapping and use F6 and F8 as differences arrive. After the usual 150 ms the spinner takes the place of the viewer's title icon until the walk ends. Use `(MORE)` at the end of the available text. Only successful completion can say `No differences.`. Prepare both formatted layouts for each batch, retaining one copy of the raw text. Release the inactive layout on completion.
- When a host cannot run `diff`, retry the current file using local copies and continue the same walk. `R` after completion starts a fresh walk and asks permission if it needs the first download. A failed reload before the first result restores the previous comparison. Errors after results leave them visible with a warning.

## Consequences

- The result for links is independent of the installed `diff`. `--no-dereference` would require support in every program and would still transfer whole trees.
- There is one program invocation per file pair, including a separate SSH command on a host. This costs more on trees with many matching files. Storage for downloads is bounded by the largest pair. An exact comparison over SFTP can still transfer every matched file. Memory use depends on pending directory entries, the accumulated differences and their layouts.
- Before a file is copied or compared, check the entries below the selected root again. SFTP and external commands open paths by name; a replacement between the check and the open is still possible.
- Creating a directory and reading its identity take separate system calls, as do checking a name and removing it. Another local process with write access can still change an entry between those calls.
- A crash, a forced kill, a filesystem error or an expired shutdown deadline can still leave copies. Startup does not search for them: a directory name alone cannot establish ownership.
