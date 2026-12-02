# 0102. Abort asks first

- Status: Accepted
- Date: 2026-11-26
- Amends: [ADR 0073](0073-a-window-with-buttons-is-a-dialog.md)

## Context

The window of a job aborted it at once, as mc does, on Abort and on every key of the way out of a dialog: Esc, Ctrl+[, Ctrl+c, `q`, and F10 ([ADR 0073](0073-a-window-with-buttons-is-a-dialog.md)). Abort in the list of jobs did the same. The window opens in front as the job starts, and takes the keys of a user who goes on typing, so one stray Esc or `q` threw away an hour of a copy over a slow link, and a move left its entries split between two places. Far asks before it stops a copy on Esc; F10 here already asks before it stops the jobs that run.

The failure of a job and the question about a taken name end in Abort too, which Esc presses. There the job already stands and waits for an answer, and Abort is one of the answers the question offers.

## Decision

- **Abort of a job that runs asks first**, in the window of the job and in the list of jobs, whether by the button, a key, or the mouse: the job's title, `Abort the job? What it has done is not undone.`, and Yes and No, No the default, in the colors of warnings (`Purpose::Abort`). Yes aborts it; No, as Esc, lets it go on.
- **A job that waits its turn goes at once**, as it has done nothing. One that is aborting already asks nothing more. [ADR 0108](0108-a-job-that-waits-asks-too.md) has a job that waits ask too.
- **A job that ends takes the question with it**, as it does its other questions.
- **The questions of a job stay as they are**: Abort in a failure or a taken name answers at once.

## Consequences

- Aborting takes more keys: Esc, then Alt+y, or Left and Enter.
- The keys of the window of a job do not change, nor its buttons; the question opens over it, and the list of jobs stays open under it.
