# 0108. A job that waits asks too

- Status: Accepted
- Date: 2026-12-02
- Amends: [ADR 0102](0102-abort-asks-first.md)

## Context

ADR 0102 let Abort take a job that waits its turn away at once, as it had done nothing. Yet its window opens in front as the job is set up, `Waiting for other jobs to finish…`, and takes the keys of a user who goes on typing, as that of a job that runs does: one stray Esc or `q` threw away a copy chosen and set up, to be set up again.

## Decision

- **Abort of a job that waits its turn asks first**, as that of a job that runs, in its window and in the list of jobs: the job's title, `Abort the job? It has not started yet.`, and Yes and No, No the default, in the colors of warnings (`Purpose::Abort`). Yes takes it away; No lets it wait.
- **A job that starts while Abort asks about it is asked about again**, as one that runs, `Abort the job? What it has done is not undone.`, in place of the question, with the focus on No again (`App::start_queued`): what Yes would throw away is no longer nothing.

## Consequences

- Taking a job that waits away takes more keys: Esc, then Alt+y, as for one that runs.
- A focus moved to Yes goes back to No once the job starts.
