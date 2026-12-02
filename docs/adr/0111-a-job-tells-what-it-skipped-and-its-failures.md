# 0111. A job tells what it skipped and its failures

- Status: Accepted
- Date: 2026-12-02

## Context

The window of a job counted what it skipped among what it had done, `Files 150 of 1,000`, and said nothing more of it. After Skip every failure, or Skip failures with the same code, failures go by without a question, and nothing on screen showed how many there were, nor that the job was leaving anything behind.

## Decision

- **Two counts, on a line of their own under the time**: `Skipped 3   Errors 2`, in the style of the lines above it. A part that is zero is left out; the line is empty while both are.
- **Skipped** are the entries the job left as they were, as its outcome counts them: skipped after a failure, skipped as their names were taken, or directories kept because something in them was.
- **Errors** are the failures the job skipped, asked about or not (`Reporter::ask`, the one place every job asks). A failure that a retry put right is none, nor is one that waited for a lost host, which tries again by itself. The two counts are apart: a name skipped as it was taken is no failure, and a failure may skip nothing, as a source a move could not remove, whose copy is done, or attributes that could not be set.
- **Failures stand out**: once there is one, the line is in bold and the color of what warns, as a pause is. Names skipped alone do not: Skip on taken names is how a copy leaves what is there already.
- **The line is always there**, empty until the job first leaves something, so that the window does not grow under the user's eyes, as the line of the time is while the job counts.
- The counts come with `Scanning` and `Progress` (`skipped`, `errors`), so they show while the job counts too, as listing a directory may fail.
- Neither the row of the list of jobs nor the corner says them, and nothing is said once the job ends; Show brings its window, with the line.

## Consequences

- The window of every job is a line taller.
- A failure skipped shows with the job's next report, as it goes on to the next entry; one left at the very end of a job shows nowhere, as its window closes.
