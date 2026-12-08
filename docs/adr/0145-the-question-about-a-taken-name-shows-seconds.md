# 0145. The question about a taken name shows seconds

- Status: Accepted
- Date: 2026-12-08
- Amends: [ADR 0035](0035-formats-of-the-region.md), [ADR 0060](0060-the-question-about-a-taken-name.md)

## Context

Every time showed one way, its date and its time of day to the minute (ADR 0035). The question about a taken name compares two files by their sizes and times, and so does the question of an edited copy whose file changed on the host meanwhile (ADR 0142), which asks even where the time differs by a second. Two files changed within one minute showed the same time, and the question could not tell which was newer, nor why it asked.

## Decision

- **The times of the question about a taken name show their second**, in each of its forms: a copy or a move, a rename or a save, and an edited copy going back. `Formats::date_time_seconds` writes them: `2025-10-17 14:05:07` in `iso`, ICU4X's hour, minute, and second in the hour cycle of the region, and on macOS the system's medium style of a time, which has the second, numeric fields padded for columns as in the short one.
- **What is unknown is dashes, as in the window of a job** (`-`, `-:--`), where it was blank: a size, as from a server that tells none, is `-`, where `bytes` stood alone; a time, as from such a server or of what a save of checksums writes, which has none yet, is the shape of a time of the region with each digit and letter a dash, `---------- --:--:--`, in as many cells as the widest time (`Formats::time_seconds_width`), so that the sizes still line up. Not zeros: a file of 0 bytes is common, and a time of zeros reads as one.
- **Everywhere else a time stays to the minute**, in the panels' column above all, whose width counts.

## Consequences

- Times a second apart tell apart where a file is to be replaced; SFTP keeps none finer.
- On macOS the time with the second comes from another style of the system than the one without, which a region may write otherwise beyond the second.
