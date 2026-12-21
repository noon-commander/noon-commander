# 0182. Cancelling a viewer operation keeps partial results

- Status: Accepted
- Date: 2026-12-18
- Amends [ADR 0073](0073-a-window-with-buttons-is-a-dialog.md) and [ADR 0143](0143-a-viewer-opens-over-the-one-on-screen.md)

## Context

Abort in a directory comparison discarded differences the user could already read. Cancel in F3 could leave an empty viewer waiting for a slow host to send another block. The progress gauge alone cannot tell what the viewer can show.

## Decision

- Cancelling an operation closes the viewer only when there is nothing to show. Esc in the viewer itself still closes it.
- In F3, interrupt the wait and return the part read so far, even on the first read. A read stopped before its first byte returns no part. A successful read of an empty file still opens it.
- If another viewer opens after Cancel, let the stopped read deliver its last reply under that viewer. Dropping the reply could lose the fragment or leave a reload waiting for a part it will never request again.
- Keep the differences already delivered by `f c` and mark the comparison as aborted. A progress report may arrive before the first difference.
- Keep the requested position if the fragment already contains it. If a reload or a step to another file has no new result, restore the previous view and its position, as after a failed read ([ADR 0176](0176-the-viewer-stays-open-while-it-waits.md)).

## Consequences

The user can scroll the partial result and start a fresh read or comparison with `R`. A second Esc is needed to leave the viewer only when it has a result to keep.
