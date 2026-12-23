# 0192. Disabled dialog buttons

- Status: Accepted
- Date: 2026-12-23
- Amends: [ADR 0033](0033-letters-in-dialogs.md), [ADR 0073](0073-a-window-with-buttons-is-a-dialog.md)

## Context

The list of jobs (`f j`) can open empty or lose its last job while it is open. In both cases **Show progress** still looked like the default, and **Abort** still took the focus. Neither could act on a job.

## Decision

- A disabled button keeps its label and space in the row. The theme's `disabled` style covers the brackets and the whole label, including the letter that Alt would use. The focus skips it, and keys and clicks cannot press it.
- The dialog owner chooses the default. If that action is disabled, Enter from a field and Enter, Space or a double click on a row cannot activate it. The dialog never substitutes another action for it.
- The empty list shows `[ Show progress ] [ Abort ] { OK }`. Only **OK** is enabled. It has the focus and is the default. When jobs appear, the rows take the focus and **Show progress** becomes the default again.
- **Pause** and **Resume** still depend on the selected job ([ADR 0107](0107-the-list-of-jobs-pauses-the-selected-one.md)). With no selection, neither appears.

## Consequences

Enter and Space close the empty list, as Esc already did. When the buttons change, clicks on their old positions are ignored until the next draw. A double click on a job that just disappeared cannot activate **OK**.
