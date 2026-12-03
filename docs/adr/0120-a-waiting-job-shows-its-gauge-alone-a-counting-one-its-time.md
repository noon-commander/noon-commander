# 0120. A waiting job shows its gauge alone, a counting one its time

- Status: Accepted
- Date: 2026-12-03
- Amends: [ADR 0117](0117-the-counts-of-a-job-share-one-line.md)

## Context

A job that waited its turn had an empty line for its counts ([ADR 0117](0117-the-counts-of-a-job-share-one-line.md)), which said nothing that `Waiting for other jobs to finish…` does not. As it counted, its time said `Time: -:--`, as an unknown time left, though counting a large tree, or one on a slow host, can take minutes, and how long is known.

## Decision

- **A waiting job has its gauge alone**: under the line across, the bar that the shine crosses takes the whole width, with no line under it, and the line of the counts takes no row. They come as the job starts, and the window grows by two rows.
- **Its time runs as it counts**: `Time: 0:12` is how long it has counted, and at work it goes on from there, so that the time of a job is that of its counting and of its work, as a move that counts again after its renames shows too. It stands as the clock of the work does: while the job waits its turn, asks, or Pause holds it. The clock of the work, which the speed and the time left are worked out over, still stands while the job counts ([ADR 0050](0050-time-left-of-a-job.md)).

## Consequences

- The window of a waiting job says what it does and what it will work on, and nothing it does not know.
- The time of a job counts its counting, while its speed and its time left keep to its work. The speed and the time left change with the second that its time shows, as before.
- The row of the job in the list of jobs and the corner are as they were: `counting` and `waiting` there.
- `job-unknown-time` no longer stands for the time of a job that counts.
