# 0104. Pause holds a job between its steps

- Status: Accepted; amended by [ADR 0148](0148-callouts-look-as-marked-rows.md): a pause is an info callout
- Date: 2026-11-26
- Amends: [ADR 0073](0073-a-window-with-buttons-is-a-dialog.md)

## Context

A job could go on or be aborted, nothing in between. A long copy over a slow link takes the link from everything else on it, and a copy to a disk that is filling up throws its work away if it is aborted to make room. Total Commander and Far pause their copies; mc has no pause.

A job already stops where it checks for a cancel: between two entries, between two chunks of a file, and between the tries of a failure. What it has open stays open between those, and over SFTP the requests it sent are answered and wait in memory.

## Decision

- **Pause holds the job at its next check for a cancel**, in `noc-ops`: `Reporter::cancelled` waits there while the `watch` channel the reporter takes (`Reporter::paused_by`) holds `true`. A cancel, a UI that stops listening, or a dropped sender ends the wait. Files and directories it has open stay open; a chunk already on its way still arrives.
- **The window of a job has Pause**, between Background and Abort; once pressed, Resume takes its place, and Pause comes back after it. Alt+p and Alt+r press them, as any button's letter. The jobs of F4 keep Abort alone: they stay in front, and the editor waits for them.
- **A paused job says so**: `Paused` in place of what it does, in bold and the color of what warns (`Text::Warning`), as a lost host is, since the job does nothing until Resume; below what is wrong with a host and above everything else; `paused` in the list of jobs, which stands out there as `offline` does ([ADR 0105](0105-the-states-of-jobs-stand-out-by-what-they-ask.md)). The shine over a gauge not known yet stands still.
- **Its clock stands**, as while it asks: the time, the speed, and the time left stay as they were, and the time it is held is no pace of its work. Reports that come after Pause, from the step under way, start nothing.
- **It keeps its place** among the jobs that `transfer.parallel_jobs` lets run: a job waiting its turn does not start because another is held. A job paused while it waits starts held.

## Consequences

- A paused job holds its files open as long as it is held. A host lost meanwhile shows over `Paused`, and the job waits for it as any job does, held still once it is back.
- `Reporter::cancelled` is async, so every check for a cancel in `noc-ops` is a point where a job can be held.
- Debug builds take `--slow-jobs SECONDS`: a job waits that long at each of those points, before a pause holds it (`Reporter::paced_by`), so that its counting, its gauge, Pause, and Abort can be watched on a fast disk; a cancel ends the wait. Release builds have neither the flag nor the code, in `noc-ops` too.
- Pause is only in the window of a job; the list of jobs shows a paused one but has no Pause. [ADR 0107](0107-the-list-of-jobs-pauses-the-selected-one.md) gives the list Pause too.
