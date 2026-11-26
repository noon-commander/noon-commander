# 0105. The states of jobs stand out by what they ask

- Status: Accepted
- Date: 2026-11-26
- Amends: [ADR 0104](0104-pause-holds-a-job-between-its-steps.md)

## Context

The list of jobs (`f j`) said how far each job was in a column of its own: a percentage, `counting`, `waiting`, `aborting`, `paused`, `offline`, or `no answer`. The last three stood out in bold and the color of what warns; the others looked alike, so a job waiting its turn or ending read as one at work.

A job behind the panels that asked about a failure or a taken name kept its percentage while it stood still waiting for the answer, as if it went on. Its question opens over whatever is on screen, in turn with other dialogs, so with several jobs it may wait behind another.

## Decision

- **A job whose question waits says `asking`**, in place of how far it is, from the moment it asks until the answer, before its first report too. A failure held while its host is lost says `offline`, as it waits for the host first.
- **The state takes one of three shades** (`progress::Shade`):
  - **Warning**, in bold and the color of what warns, for what waits for the user or a host: `asking`, `paused`, `offline`, `no answer`.
  - **Faint**, in the theme's `disabled`, for what does nothing and asks nothing: `waiting` and `aborting`.
  - **Plain** for work: a percentage and `counting`.
- **The order** is `aborting`, `offline`, `no answer`, `asking`, `paused`, then how far it is: a question asks more of the user than a pause, which the user chose.
- **Under the cursor** the state keeps the cursor's colors, as before.

## Consequences

- Faint is dim in the `terminal` theme, and warnings bold, so the shades read there too.
- The window of a job, the corner, and the keys stay as they were; only the column of the state in the list changes.
