# 0192. Disabled dialog buttons

- Status: Accepted
- Date: 2026-12-23
- Amends: [ADR 0033](0033-letters-in-dialogs.md), [ADR 0058](0058-the-window-of-checksums-filters-and-views-them.md), [ADR 0063](0063-errors-in-parts-and-the-order-of-buttons.md), [ADR 0073](0073-a-window-with-buttons-is-a-dialog.md), [ADR 0107](0107-the-list-of-jobs-pauses-the-selected-one.md), [ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md), [ADR 0129](0129-tab-puts-in-the-start-the-matches-share.md), [ADR 0158](0158-the-search-of-a-tree-has-the-same-buttons-in-both-tabs-and-refresh.md)

## Context

The list of jobs (`f j`) can open empty or lose its last job while it is open. In both cases **Show progress** still looked like the default, and **Abort** still took the focus. Neither could act on a job.

Find and the checksum results have a similar problem: a filter can hide every row. Removing buttons as the selection changes would move the remaining buttons under the pointer. Host settings also hid **Use current dir** unless a panel already showed a directory on that host, making the feature hard to discover.

Enter in an empty required field closed the dialog without doing the work. In **Save as…** after an F4 upload failed, this took the user back to recovery.

## Decision

- **Hide** a choice that does not apply to the operation or duplicates another choice. For example, omit **Skip** for the only entry and **Retry** when the same attempt is bound to fail ([ADR 0063](0063-errors-in-parts-and-the-order-of-buttons.md)). **Go up to parent** needs a distinct parent, and **Show in tab** on quit needs a temporary copy.
- **Replace** mutually exclusive actions in the same position: **Pause** and **Resume**, **Abort** and **Stop and recover…**, **Retry upload** and **Connect and upload**.
- **Disable** a regular action of the window when the required input or selection is missing, or the request is already in progress.
- **Keep enabled** an action that can still help the user. For example, **OK** explains invalid host settings, and a blank reply to an SSH prompt can be valid.
- A disabled button keeps its label and space in the row. The theme's `disabled` style covers the brackets and the whole label, including the letter that Alt would use. The focus skips it, and keys and clicks cannot press it.
- The dialog owner chooses the default. If that action is disabled, Enter from a field and Enter, Space or a double click on a row cannot activate it. The dialog never substitutes another action for it.
- Keep focus on the same action while it remains enabled, including across tabs. When **Pause** and **Resume** replace each other, focus follows the replacement. If the focused button becomes disabled, move focus to the enabled default, then to the rows if any, then to the first available control. If none is available, no control has focus.

### Where this applies

- The list of jobs shows `[ Show progress ] [ Abort ] { OK }` when it opens empty or loses its last job. Only **OK** is enabled. It has the focus and is the default. When jobs appear, the rows take the focus and **Show progress** becomes the default again.
- A waiting or paused job can still be aborted. Once a job is stopping, disable **Abort** in its window and in the list. If **Abort** had focus in the list, move it to **Show progress**. **Send to background** still works where offered. Omit **Pause** and **Resume** when no job is selected or the job cannot pause, including during cancellation.
- While a job is stopping, leave the F10 label blank and ignore clicks on its slot in the progress window. F10 still works in the confirmation, in F4 recovery and in dialogs over the job. An F4 transfer must stay in front: show `Aborting…` and a single dimmed `[ Abort ]` with no active button until it ends.
- On a short terminal, reserve the last row of the F4 progress window for **Stop and recover…**. Once the transfer is stopping, keep `[ Abort ]` there if `Aborting…` fits above it. With room for only one row, show `Aborting…` alone.
- In Find, disable **Go to result**, **View** and **Edit** until the cursor is on a result of the current search. This includes the wait while old results still show and a filter that hides every result. A directory enables **Go to result** alone among those three. Switching to a tab with a directory selected moves focus from **View** or **Edit** to **Go to result**. **Refresh** and **Cancel** always work. Refreshing from a result button moves the focus to the rows so `R` still works. A double click can only open a result of the search that received the first click.
- In checksum results, disable **Copy checksum** without a selected checksum and **Copy first checksum** if the first file was skipped. The filter affects only the selection. **Copy all lines**, **View all** (F3) and saving use every computed checksum, even those the filter hides. Disable these actions when there are no computed checksums. Keep the distinct button rows for a file, a comparison and a list.
- In host settings, disable **Use current dir** unless a panel shows a directory on that host when the dialog opens.

### Required fields

Disable **OK** until the field has the input its operation needs. Check the whole field when the form opens and whenever the text changes, including when completion inserts a match or restores the previous text.

- **Go to directory**, saving or renaming a workspace, and **Use another name…** require at least one character other than whitespace.
- Creating a directory, copying, duplicating, moving, creating or editing a link, saving checksums and **Save as…** in F4 recovery require a nonempty path. **Select** and **Unselect** require a nonempty pattern. Spaces alone can be a file name or a pattern.
- An expected checksum and host settings are optional. Keep **OK** available for empty SSH replies and for validation that explains an error.

## Consequences

With **OK** disabled, Enter from the field or a check box leaves the dialog open and the focus in place. The user can still cancel. Enter in a completion list still closes the list and keeps the text in the field. The next Enter confirms the dialog only if **OK** is enabled.

Enter and Space close the empty list, as Esc already did. When the buttons change, clicks on their old positions are ignored until the next draw. A double click on a job that just disappeared cannot activate **OK**.

Enter on a skipped file never copies all the checksums. When a comparison has no first checksum, the focus starts on **OK**. Tab skips disabled actions, so the number of steps to a button can change with the selection. The F-key bar leaves the labels of unavailable actions blank.
