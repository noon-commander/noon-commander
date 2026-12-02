# 0107. The list of jobs pauses the selected one

- Status: Accepted
- Date: 2026-12-02
- Amends: [ADR 0104](0104-pause-holds-a-job-between-its-steps.md)

## Context

ADR 0104 put Pause and Resume in the window of a job alone. The list of jobs (`f j`) showed which were paused, and the corner said so too ([ADR 0106](0106-the-window-and-the-corner-speak-as-the-list-of-jobs.md)), but holding or resuming a job behind the panels took Show, then the button, then Background: three steps for each, where the list already aborts the selected job in one.

## Decision

- **The list has Pause or Resume of the selected job**, between Show and Abort: `{ Show } [ Pause ] [ Abort ] [ OK ]`, Resume in place of Pause while the job is paused, neither for one that aborts or that stays in front, as in its window (`JobView::pause_button`). Alt+p and Alt+r press them.
- **The list stays open**, as after Abort, with the state of the job `paused` or as before.
- **The buttons follow the selected job.** A dialog whose buttons change keeps the focus on the same button where it is still there, else on the one in its place, as Resume in that of Pause (`Dialog::set_buttons`), so that a job that starts aborting does not move the focus from Abort to OK.

## Consequences

- Abort is a step further to the right of the rows: `3l`, or Alt+a, as before.
- A paused job waiting its turn starts held, as in its window.
