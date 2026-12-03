# 0119. What a job left shows once there is some

- Status: Accepted
- Date: 2026-12-03
- Amends: [ADR 0117](0117-the-counts-of-a-job-share-one-line.md), [ADR 0118](0118-the-size-a-job-found-follows-its-gauge.md)

## Context

The line of a job's counts said what it skipped and its failures even at zero, `F: 150/1,000   D: 12/234   S: 0   E: 0`, so that no part came or went ([ADR 0117](0117-the-counts-of-a-job-share-one-line.md)). Nearly every job leaves nothing: the two zeros stood on every line, while job after job said nothing with them, and a job that waited its turn said them too, before it had done anything.

## Decision

- **Each once there is some**: `S:` once the job has skipped an entry, `E:` once it has skipped a failure, each alone too, `F: 150/1,000   D: 12/234   E: 2`. The number stands out as before, in bold, in the color of what warns or of errors.
- **The files and the directories still always show**, `D: 0/0` and `F: -   D: -` too: they tell what the job does, and their numbers keep their places.
- Nothing shifts as one comes: they follow the directories at the end of the counts, and the time stands against the right side.

## Consequences

- A job that leaves nothing has the shorter line of its files, its directories, and its time: `F: 150/1,000   D: 12/234        Time: 0:10`.
- `S:` and `E:` come as a job goes, which draws the eye to them; no zero needs reading past.
- On a narrow terminal, the counts of a job that leaves nothing fit sooner.
