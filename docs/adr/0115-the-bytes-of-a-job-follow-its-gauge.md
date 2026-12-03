# 0115. The bytes of a job follow its gauge

- Status: Accepted
- Date: 2026-12-03

## Context

The window of a job said its bytes done of all on the line of its counts, after its files and its directories, `Files 150/1,000   Dirs 12/234   1.2G/4.2G`, far from its gauge; the gauge of the file at hand ([ADR 0113](0113-the-file-at-hand-has-a-gauge-of-its-own.md)) said only a percentage, so a big file told neither how much of it was done nor its size.

## Decision

- **Under each gauge, on a line of its own**: the bytes of the job done of all under the gauge of the job, `25.0M/100M`, and those of the file at hand, of its size, under the gauge of the file, each against the left side. A gauge keeps its bar and its percentage alone, `█████░░░░░  25%`, so that its bar is as long in every job, whatever follows the bytes. The line of the counts keeps the files and the directories, `Files 150/1,000   Dirs 12/234`.
- **A delete too**, though its gauge follows its entries ([ADR 0109](0109-a-delete-counts-bytes-but-goes-by-its-entries.md)): its bytes stand where those of every job do, and its percentage says how far it is by its entries.
- **As `pair` writes them**: each pair starts its line, so the slashes of the two need not line up; what follows them stands in a column of its own, which does not move as they widen ([ADR 0116](0116-the-pace-of-a-job-follows-its-gauge.md)).
- **What none has**: a job of empty files has its bytes, of nothing, `0B/0B`. A move that renames what it was given has learned no sizes yet, so its gauge has no line under it, and its counts come right under it; the line comes once the move copies what it could not rename, as it counts that first. An empty file has a size of nothing, `0B/0B`, under its faint bar; a directory and a symlink have none, and the line under it stays blank, so that the window keeps its height. The faint bar ends where the others do, the room of the percentage blank.
- **At work only**: as a job waits or counts, its gauge has no percentage, and its bar takes the whole width; the faint bar of the file at hand, as a move counts what it could not rename, ends where it ends at work.
- A pause leaves the lines faint, as their gauges (`Text::Spans`, `faint`).
- **The Reading window of the viewer** does the same: how much of a part it has read stands under its gauge, `4.0M/16.0M`, on a line that has no bytes until they are known, so that the window keeps its height (`progress::under_gauges`, which both share).

## Consequences

- A gauge takes two rows: the window of a job is a row taller, two with the gauge of the file at hand, and the Reading window a row taller. Its bars are as long as the room of the percentage leaves: 67 cells in a terminal 80 wide.
- The line of the counts is shorter, and says nothing of bytes.
