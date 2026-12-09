# 0158. The search of a tree has the same buttons in both tabs, and Refresh

- Status: Accepted
- Date: 2026-12-09
- Amends: [ADR 0029](0029-files-and-directories-with-fd.md), [ADR 0156](0156-tabs-in-the-title-of-a-window.md), [ADR 0157](0157-each-tab-of-the-search-of-a-tree-keeps-what-it-found.md)

## Context

By name, the search of a tree had only Go to and Cancel (ADR 0029), as a directory has no line to view or edit at; F3 and F4 still viewed and edited a file found by name, from its start. Since its modes are tabs (ADR 0156), each switch changed the buttons, and the focus on one that went came to another: to Go to, rather than to Cancel in its place. The tabs are two views of one window, which the focus crosses where it is.

Since each tab keeps what it found (ADR 0157), rows shown again may be older than the files, and searching again took a change of the fields. mc's results of Find File have Again, which asks for the search again, and Far's New search; ranger's and the panels' `R` read the directory again, and the viewer's `R` the file.

## Decision

- **Both tabs have the same buttons**: Go to, View, Edit, Refresh, and Cancel, so that a switch leaves the focus on the button it is on (`find::buttons`), which no longer calls `Dialog::set_buttons`. By name, View and Edit view and edit a file found from its start, as F3 and F4 did; on a directory they do nothing.
- **Refresh searches again** for what the fields ask in the tab that shows, as a change of the fields does: after 150 ms, the rows, their cursor, and the filter staying until the new search finds something or ends; with no rows too, as after a host connects. The other tab keeps what it found.
- **Its keys**: Alt+r, its letter, from anywhere in the dialog, while typing too; `R` off the fields, in Normal mode, as in the panels and the viewer (`Action::Reload` in `find`), where vim's `R`, Replace mode, has no text to replace. In a field, `R` stays the field's.
- **`Dialog::set_buttons` no longer puts the focus on the default in place of Cancel** (ADR 0156): no other dialog whose buttons change has Cancel, the windows of jobs and their list neither. The focus on a button that goes comes to the one in its place, as before ADR 0156, as Resume in that of Pause.

## Consequences

- The row of buttons is one longer, `{ Go to } [ View ] [ Edit ] [ Refresh ] [ Cancel ]`, in either tab; the large window has room for it.
- Rows kept by a tab need no change of the fields to search again.
- The focus no longer moves as the tabs switch.
- A dialog whose buttons change and that has Cancel would bring the focus to Cancel in the place of a button that goes, where Enter presses it; such a dialog needs the rule of ADR 0156 back.
