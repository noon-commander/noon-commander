# 0118. The size a job found follows its gauge

- Status: Accepted
- Date: 2026-12-03
- Amends: [ADR 0115](0115-the-bytes-of-a-job-follow-its-gauge.md), [ADR 0117](0117-the-counts-of-a-job-share-one-line.md)

## Context

As a job counted, the size of the files it found stood on the line of its counts, between its directories and what it skipped, `F: 1,000   D: 234   4.2G   S: 0   E: 1`, while its gauge, a bar that a shine crosses, took the whole width. At work, its bytes stand under its gauge ([ADR 0115](0115-the-bytes-of-a-job-follow-its-gauge.md)): as the job started, the size left the counts for the line under the gauge.

## Decision

- **Under the gauge as the job counts**: the size of the files found so far stands on the line under the bar that the shine crosses, against the left side, where the bytes of the job start at work, `1.2G/4.2G`. No percentage, as none is known.
- **The size alone**: its speed and its time left are not known yet, so nothing stands for them, in a job that goes by its bytes as in a delete.
- **The counts lose the size**: `F: 1,000   D: 234   S: 0   E: 1`, then the time.

## Consequences

- The size does not jump from one line to another as the job starts, and does not shrink the bar.
- The line of the counts says counts alone, as the job counts too.
- In the Reading window of the viewer, until it knows how much it reads, its bar takes the whole width too, over `Speed: -` and `ETA: -:--`, its speed and its time left not known yet ([ADR 0116](0116-the-pace-of-a-job-follows-its-gauge.md)).
