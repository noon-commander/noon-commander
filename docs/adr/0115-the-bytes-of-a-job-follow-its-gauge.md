# 0115. The bytes of a job follow its gauge

- Status: Accepted
- Date: 2026-12-03

## Context

The window of a job said its bytes done of all on the line of its counts, after its files and its directories, `Files 150/1,000   Dirs 12/234   1.2G/4.2G`, far from its gauge; the gauge of the file at hand ([ADR 0113](0113-the-file-at-hand-has-a-gauge-of-its-own.md)) said only a percentage, so a big file told neither how much of it was done nor its size.

## Decision

- **Right of each gauge, after its percentage**: the bytes of the job done of all after the gauge of the job, `25%   25.0M/100M`, and those of the file at hand, of its size, after the gauge of the file. The line of the counts keeps the files and the directories, `Files 150/1,000   Dirs 12/234`.
- **A delete too**, though its gauge follows its entries ([ADR 0109](0109-a-delete-counts-bytes-but-goes-by-its-entries.md)): its bytes stand where those of every job do, and its percentage says how far it is by its entries.
- **In a column**: the bytes of the two gauges line up their slashes, each part right-aligned in a column as wide as the widest of the two (`cells::PairColumns`, [ADR 0114](0114-a-part-of-a-whole-is-written-one-way.md)), `20.0M/50.0M` over `20.0M/ 100M`. The column is right-aligned in room for the widest sizes, so that the bars keep their length as sizes widen; within it, the pair moves left by a cell as a number grows by one.
- **What none has**: a job of empty files has its bytes, of nothing, `0B/0B`; a move that renames what it was given has learned no sizes yet, `-/-` (`job-unknown-size`). An empty file has a size of nothing, `0B/0B`, after its faint bar; a directory and a symlink have none, and the room stays blank. The faint bar ends where the others do.
- **At work only**: as a job waits or counts, its gauge has no percentage nor bytes, and the bars take the whole width, the faint bar of the file at hand too, as a move counts what it could not rename.
- A pause leaves the bytes faint, as their gauges.
- **The Reading window of the viewer** does the same: how much of a part it has read follows the percentage of its gauge, `25%   4.0M/16.0M`, in place of a line under it, so that it is a line shorter (`window::amounts`, which both share).

## Consequences

- The bars of a job's window are shorter by the room of the bytes, 13 cells with the formats of ISO, more where numbers are grouped.
- The line of the counts is shorter, and says nothing of bytes but while the job counts.
