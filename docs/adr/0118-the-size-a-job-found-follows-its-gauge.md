# 0118. The size a job found follows its gauge

- Status: Accepted
- Date: 2026-12-03
- Amends: [ADR 0115](0115-the-bytes-of-a-job-follow-its-gauge.md), [ADR 0117](0117-the-counts-of-a-job-share-one-line.md)

## Context

As a job counted, the size of the files it found stood on the line of its counts, between its directories and what it skipped, `F: 1,000   D: 234   4.2G   S: 0   E: 1`, while its gauge, a bar that a shine crosses, took the whole width. At work, its bytes stand right of its gauge ([ADR 0115](0115-the-bytes-of-a-job-follow-its-gauge.md)): as the job started, the size left the counts for the gauge, and the bar shrank by the room of the bytes.

## Decision

- **Right of the gauge as the job counts**: the size of the files found so far follows the bar that the shine crosses, right-aligned where the size of all stands at work, so that it stays in place as it becomes the second of `1.2G/4.2G`. No percentage, as none is known.
- **A pace not known yet**: a job that goes by its bytes has `-` and `-:--` after the size, where its speed and its time left will stand, as its time says `Time: -:--`: `▒▒▒▒   4.2G   -   -:--`. A delete, which goes by its entries, has the size alone.
- **The bars keep their length**: the bar is as long while the job waits its turn or counts as at work, and the faint bar of the file at hand, as a move counts what it could not rename, ends where it does.
- **Dashes while it waits its turn**: the job knows nothing yet, so a dash stands for the size, `▒▒▒▒   -   -   -:--`, and for its files and its directories, `F: -   D: -   S: 0   E: 0`, then `Time: -:--`, in place of an empty line ([ADR 0117](0117-the-counts-of-a-job-share-one-line.md)). Nothing is skipped nor has failed yet: those say zero (`job-unknown-count`).
- **The counts lose the size**: `F: 1,000   D: 234   S: 0   E: 1`, then the time.
- `Text::UnknownGauge` has the text after its bar, as `Text::IdleGauge` has; `Text::Gauge` is the known gauge alone.

## Consequences

- The bar no longer shrinks as the job starts, and the size does not jump from one line to another.
- The window of a job that waits its turn has every line it will have, so nothing comes as it starts.
- The line of the counts says counts alone, as the job counts too.
- The Reading window of the viewer is as it was: until it knows how much it reads, its bar takes the whole width.
