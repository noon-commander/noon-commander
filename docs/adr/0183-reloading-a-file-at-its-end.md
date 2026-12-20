# 0183. Reloading a file at its end

- Status: Accepted
- Date: 2026-12-20
- Amends [ADR 0080](0080-the-viewer-edits-opens-and-follows-its-file.md)

## Context

After a distant `G`, the viewer estimates the byte offset of the top line because the lines before the jump have no count. Rounding down both ways could move the screen up one line on `R` and hide `(EOF)` even in an unchanged file. A line number alone also loses the position within a wrapped line.

## Decision

When `(EOF)` is visible, reload the file to its end. If the file grew, show the new end once. Only `F` starts following. Keep the existing target of a jump still in progress.

Elsewhere, including at `(MORE)`, keep the top line. When its number is unknown, return to the start of its part and count lines from there. A jump to an estimated byte inside a line could skip it. A comparison on `R` and a file read again after editing still keep their top line ([ADR 0175](0175-f-d-shows-what-differs-in-the-viewer.md), [ADR 0080](0080-the-viewer-edits-opens-and-follows-its-file.md)).

## Consequences

Scrolling up to hide `(EOF)` before `R` keeps the reader's place. Reloading still reads the first part for the file's current size, modification time and binary check before jumping to a distant end.
