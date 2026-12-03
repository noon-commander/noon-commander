# 0116. The pace of a job follows its gauge

- Status: Accepted
- Date: 2026-12-03

## Context

The bytes of a job stand right of its gauge ([ADR 0115](0115-the-bytes-of-a-job-follow-its-gauge.md)), but its speed and its time left stayed on the line under its counts, `Time 0:10   ETA 0:40   2.0M/s`, two lines below the gauge they belong to, and the file at hand had neither.

## Decision

- **Right of the gauge, after the bytes**: for a job that goes by its bytes, a copy, a move, or a checksum, its speed, then its time left, each in a column of its own, `25%   25.0M/100M   2.0M/s   0:40`; the line under the counts keeps its time alone, `Time 0:10`.
- **No word before the time left**: where it stands says what it is, as the speed says by its `/s`; the time the job has worked is on its own line, with its word. The room it saves goes to the bars.
- **Columns of fixed room**: each is right-aligned in room for the widest, a speed of the widest size, `1023B/s`, and a time left under a hundred hours, `99:59:59`, so that the bars keep their length as the job goes on; a longer time left takes a cell of the bar.
- **What is not known**: the speed is `-` and the time left `-:--` until they are, as before ([ADR 0100](0100-the-speed-of-a-job-that-stands-still-is-unknown.md)); a job that has no bytes to tell its pace by, as a move that renames or a copy of empty files, leaves the room blank. A delete, which goes by its entries ([ADR 0109](0109-a-delete-counts-bytes-but-goes-by-its-entries.md)), has neither column, and its bar is as long as before.
- **The file at hand too**, after its bytes, in the same columns: its speed over the last five seconds of the work on it, as the job's, which starts over with each file and with a retry, and its time left, what is left of it at that speed, counted down a second each second as the job's is ([ADR 0050](0050-time-left-of-a-job.md)). Both are unknown in its first second, so that a small file shows neither, and while the job stands still; an empty file, a directory, and a symlink, which have no data to move, leave the room blank.
- As the bytes, they show only at work, and a pause leaves them faint.
- **The Reading window of the viewer** does the same after what it has read, `25%   4.0M/16.0M   2.0M/s   0:06`: the speed over the last five seconds as of the last report, once it has read for a second, and what is left of the part at that speed, each worked out once a second; both unknown once no report has come for five seconds (`progress::Pacer`). Nothing pauses it, nor asks, so it needs none of what the time left of a job weighs.
- **The list of jobs** (`f j`) says the speed of a job that moves data too, between how far it is and its time left, in the order of its window: `37%  2.0M/s     ETA 1:30`. There the time left keeps its word, as nothing else in the row says what it is; the column of the speed is as wide as the widest, and blank until the speed is known, as that of the time left is, so a job that counts shows its row as before.

## Consequences

- The bars of a job that goes by its bytes are shorter by the room of both columns, 19 cells with the formats of ISO: 35 cells in a terminal 80 wide.
- Over a file that takes longer than five seconds, the speed of the file and that of the job are the same, as the job moves one file at a time; they part as a file starts, where that of the job still takes in the files before it.
