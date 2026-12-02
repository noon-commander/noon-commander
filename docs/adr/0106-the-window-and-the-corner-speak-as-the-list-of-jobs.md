# 0106. The window and the corner speak as the list of jobs

- Status: Accepted
- Date: 2026-11-26
- Amends: [ADR 0104](0104-pause-holds-a-job-between-its-steps.md), [ADR 0105](0105-the-states-of-jobs-stand-out-by-what-they-ask.md)

## Context

ADR 0105 set apart the states of the list of jobs: what waits for the user or a host stands out as a warning, what does nothing and asks nothing is faint. The window of a job and the jobs in the corner did not follow:

- The window said `Waiting for other jobs to finish…` and `Aborting…` as it said `Copying`.
- A paused window said `Paused` and stood still, its time and gauge too, with nothing to tell a pause of a minute from one of an hour, or a held gauge from a moving one at a glance.
- Pause and Resume stayed while the job aborted, where they do nothing: a cancel ends the pause.
- The corner said `2 jobs 37%` whatever the jobs behind the panels waited for. A job whose question waited behind other dialogs, or that was paused and forgotten, or whose host was gone, showed nowhere until the list was opened.

## Decision

- **The first line of the window takes the shades of the list**: `Waiting for other jobs to finish…` and `Aborting…` are faint (`Text::Faint`, the theme's `disabled`); a lost host, a host that says nothing, and a pause are warnings; work is plain.
- **A pause says how long**, `Paused for 1:20`, as M:SS or H:MM:SS, its time running on seconds of its own while the job's time stands, as that of a host that says nothing does. Its gauge is faint (`Text::StillGauge`), bar and percentage, so that a held job reads as one at a glance.
- **Neither Pause nor Resume shows while the job aborts**: Background and Abort.
- **The corner says what the jobs behind the panels wait for**: while one waits for the user or a host, after how many run and how far, how many wait for the most pressing of that, in the order and the words of the list: `offline`, `no answer`, `asking`, `paused` (`2 jobs 37%, 1 asking`). All of it is then in bold and the colors of warnings (`warning_title`), its cut marks in those of warnings; otherwise it is as before, in the colors of the active panel's title.
- **One order for both**: what a job waits for (`progress::Awaits`) is worked out once, from its window's look, and the list and the corner take it from there.

## Consequences

- The corner is longer while jobs wait, and loses its end where the right panel is narrow, as before.
- Only the most pressing of what the jobs wait for is named; the list of jobs tells the rest.
- A paused window draws once a second, as its time runs.
