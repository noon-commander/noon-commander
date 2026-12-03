# 0113. The file at hand has a gauge of its own

- Status: Accepted
- Date: 2026-12-03

## Context

The window of a job had one gauge, of the whole job. Copying a big file among many, it said nothing of how far that file was, nor whether it moved at all within the gauge of the job; mc and Far show a gauge of the file and one of the whole. The job reported only its own bytes, so the window could not tell those of the file at hand.

## Decision

- **The job reports the file**: `Progress::file`, the bytes of the entry at hand done, of its size, which grows as the file does, as `bytes_total` does, and starts over with each try. None for an entry with no data to move: a directory, a symlink, a rename; a delete reports none.
- **Jobs that go by their bytes**, whose files take as long as their bytes: a copy, a move, a checksum, and any to come that goes by them, as a shred would, with no more than its reports of `file`. A delete goes by its entries, as removing a file takes as long whatever its size, so a gauge of its file would tell nothing (`JobView::paced_by_entries`, [ADR 0109](0109-a-delete-counts-bytes-but-goes-by-its-entries.md)).
- **Over the gauge of the job**, right under the entry at hand, or where a copy puts it, so that the gauge of the file goes with its name, as in Far, with its bytes on the line under it ([ADR 0115](0115-the-bytes-of-a-job-follow-its-gauge.md)). A line across the frame comes under them, over the gauge of the job, so that what the job does now stands apart from the job as a whole ([ADR 0117](0117-the-counts-of-a-job-share-one-line.md)). In whole percent, as the gauge of the job.
- **Only with more than one file**, as the count of the job has them, directories apart: for one, alone or in directories, both gauges would say the same. Its lines take no row rather than blank ones until they show, from the first report of the work on, as soon as the job has counted its files: not while it counts, and not while a move renames what it was given, whose files it cannot tell from its directories.
- **Once there, it stays** until the end, so that the window grows once and no more: for an entry with no data, a directory, a symlink, an empty file, and as a move counts what it could not rename, it is a faint bar with no percentage that no shine crosses, ending where the bar of a gauge with its percentage does (`Text::Gauge`, `still` with no `fill`), over a blank line, or `0B/0B` for an empty file, so that it neither flickers between a gauge and nothing among small files nor looks like a gauge that counts. A pause leaves it still and faint, as the gauge of the job.
- The row of the list of jobs and the corner stay as they were.

## Consequences

- The window of a job of more than one file grows two rows as Counting… turns to its work, the gauge of the file and the line under it: being centered, it moves a row.
- The size of the file at hand shows nowhere but in its gauge.
