# 0120. A waiting job shows its gauge alone, a counting one its time

- Status: Accepted
- Date: 2026-12-03
- Amends: [ADR 0117](0117-the-counts-of-a-job-share-one-line.md), [ADR 0118](0118-the-size-a-job-found-follows-its-gauge.md)

## Context

A job that waited its turn had every line it would have, with dashes for all it did not know yet: `▒▒▒▒   -   -   -:--` and, under a line across, `F: -   D: -` and `Time: -:--` ([ADR 0118](0118-the-size-a-job-found-follows-its-gauge.md)). The dashes said nothing that `Waiting for other jobs to finish…` does not. As it counted, it had `-   -:--` after the size it found, where its speed and its time left would stand, and `Time: -:--` ([ADR 0117](0117-the-counts-of-a-job-share-one-line.md)), though counting a large tree, or one on a slow host, can take minutes, and how long is known.

## Decision

- **A waiting job has its gauge alone**: the bar that the shine crosses takes the whole width, with nothing after it, and neither the line across nor the line of the counts takes a row. They come as the job starts, and the window grows by two rows.
- **A line across with nothing under it takes no row** (`Dialog::with_line`): the buttons have a line of their own, so a dialog leaves it out while every part under it is a text with no lines.
- **A counting job has its size alone after its gauge**, where the size of all will stand, as a delete has: the bar runs up to it, and the speed and the time left shorten it once the job works.
- **Its time runs as it counts**: `Time: 0:12` is how long it has counted, and at work it goes on from there, so that the time of a job is that of its counting and of its work, as a move that counts again after its renames shows too. It stands as the clock of the work does: while the job waits its turn, asks, or Pause holds it. The clock of the work, which the speed and the time left are worked out over, still stands while the job counts ([ADR 0050](0050-time-left-of-a-job.md)).

## Consequences

- The bars no longer keep one length from the wait to the work: the bar shrinks as the job counts, by the room of the size, and again as it works, by that of its speed and its time left.
- The window of a waiting job says what it does and what it will work on, and nothing it does not know.
- The time of a job counts its counting, while its speed and its time left keep to its work. The speed and the time left change with the second that its time shows, as before.
- The row of the job in the list of jobs and the corner are as they were: `counting` and `waiting` there.
- `job-unknown` no longer stands for the size and the counts of a waiting job, nor `job-unknown-time` for the time of one that counts.
