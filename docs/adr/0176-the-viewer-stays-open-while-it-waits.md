# 0176. The viewer stays open while it waits

- Status: Accepted
- Date: 2026-12-14
- Amends [ADR 0038](0038-viewer-reads-a-window-of-the-file.md), [ADR 0039](0039-errors-of-panels-in-dialogs.md), [ADR 0060](0060-the-question-about-a-taken-name.md), and [ADR 0080](0080-the-viewer-edits-opens-and-follows-its-file.md)

## Context

When the first read failed, the viewer closed before it asked what to do. Retry opened the file from the start, losing the line of a search result. A failed reload or step to a neighbour lost the file the user was reading. A comparison could show the panels between trying `diff` on a host and comparing local copies.

## Decision

- Open the viewer before the first read or comparison step. Show progress, errors and questions over it. When a disconnected panel still shows the file or pair, the viewer asks to connect and continues once connected. A host without `diff` changes how the comparison proceeds, not which viewer it belongs to ([ADR 0175](0175-f-d-shows-what-differs-in-the-viewer.md)).
- Retry resumes the failed read in place, including the requested line or the end of a log. Connect does the same once the host is back. The read uses the current connection. A viewer covered by the log waits until it is visible again.
- When replacing a view, keep the last readable text on screen with its own title, position and any warning. Switch them together once the new view reaches the requested position, including the parts needed to fill the screen at the end of a log. This also applies when reopening the log and switching diff columns. The old rows take no input.
- Cancel after a failed first read returns to what opened the viewer, including a question about a taken name. For `R`, a reread after editing or a change to the file, `] f` or `[ f`, it restores the last file shown, its position and the cursor of the panel or search. A later read that fails leaves what was read on screen. Cancel stops following the file so the next poll cannot repeat the same failure.

## Consequences

The last readable window of text stays in memory until its replacement is ready. Stepping several times before a read finishes keeps only one such window. After a failed reload the restored text is the previous version, which may no longer match the file on disk.
