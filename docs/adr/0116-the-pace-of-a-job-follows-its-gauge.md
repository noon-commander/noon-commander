# 0116. The pace of a job follows its gauge

- Status: Accepted
- Date: 2026-12-03

## Context

The bytes of a job stand under its gauge ([ADR 0115](0115-the-bytes-of-a-job-follow-its-gauge.md)), but its speed and its time left stayed on the line under its counts, `Time 0:10   ETA 0:40   2.0M/s`, two lines below the gauge they belong to, and the file at hand had neither.

## Decision

- **Under the gauge, after the bytes**: for a job that goes by its bytes, a copy, a move, or a checksum, its speed, then its time left against the right side, `25.0M/100M   Speed: 2.0M/s        ETA: 0:40`; the line under the counts keeps its time alone, `Time 0:10`.
- **A word before each**: `Speed:` and `ETA:`, as a line away from the bar says what its numbers are, and the line has room for them.
- **The speed stays in place**: it starts after room for the widest pair of sizes and the blanks between two counts, 16 cells from the left in English (`1,023K/1,023K`), so that it moves neither as the bytes before it widen nor from file to file.
- **The times line up their colons**: the times left of the lines are right-aligned in room for the widest of them, `ETA:  3:47` over `ETA: 17:55`, and the time the job has worked with them, under them ([ADR 0117](0117-the-counts-of-a-job-share-one-line.md)).
- **What is not known**: the speed is `-` and the time left `-:--` until they are, as before ([ADR 0100](0100-the-speed-of-a-job-that-stands-still-is-unknown.md)), `Speed: -` and `ETA: -:--`; a job that has no bytes to tell its pace by, as a move that renames or a copy of empty files, has neither, nor has a delete, which goes by its entries ([ADR 0109](0109-a-delete-counts-bytes-but-goes-by-its-entries.md)).
- **The file at hand too**, under its gauge, after its bytes, in the same columns: its speed over the last five seconds of the work on it, as the job's, which starts over with each file and with a retry, and its time left, what is left of it at that speed, counted down a second each second as the job's is ([ADR 0050](0050-time-left-of-a-job.md)). Both are unknown in its first second, so that a small file shows neither, and while the job stands still; an empty file, a directory, and a symlink, which have no data to move, have neither.
- As the bytes, they show only at work, and a pause leaves them faint, as they stand meanwhile ([ADR 0104](0104-pause-holds-a-job-between-its-steps.md)).
- **The Reading window of the viewer** does the same under its gauge, after what it has read, `4.0M/16.0M   Speed: 2.0M/s        ETA: 0:06`: the speed over the last five seconds as of the last report, once it has read for a second, and what is left of the part at that speed, each worked out once a second; both unknown until its first report, `Speed: -` and `ETA: -:--` with no bytes before them, and once no report has come for five seconds (`progress::Pacer`). Nothing pauses it, nor asks, so it needs none of what the time left of a job weighs.
- **The list of jobs** (`f j`) says the speed of a job that moves data too, between how far it is and its time left, in the order of its window: `37%  2.0M/s     ETA 1:30`. There the time left keeps its word, as nothing else in the row says what it is; the column of the speed is as wide as the widest, and blank until the speed is known, as that of the time left is, so a job that counts shows its row as before.

## Consequences

- The pace takes no room from the bars: they are as long in a job that goes by its bytes as in a delete.
- Over a file that takes longer than five seconds, the speed of the file and that of the job are the same, as the job moves one file at a time; they part as a file starts, where that of the job still takes in the files before it.
