# 0163. One look for the cursor without the focus

- Status: Accepted
- Date: 2026-12-10
- Amends: [ADR 0061](0061-a-picker-is-a-part-of-a-dialog.md), [ADR 0159](0159-tabs-in-a-title-take-the-colors-of-their-window.md)

## Context

The cursor of a list that has not the keys showed in a look of its own in each place. The inactive panel lays a background of its own under its row, `cursor_inactive`, and the row keeps the colors of its names. The rows of a dialog, as those of the search of a tree, the checksums, and the list of jobs, kept the cursor's colors and dimmed its text (ADR 0061): a terminal dims the text, not the background, so in mc-classic, black on cyan, the row looked nearly as the cursor with the focus. The sidebar of the Configuration dialog and of the help drew its chosen row bold in the color of titles, the line the help's search marked kept the colors of the focus while the sidebar had it, and the settings of the Configuration dialog showed no cursor at all while the focus was on the sidebar.

## Decision

- **The row under a cursor without the focus is drawn as any other row, on a background of its own**, as the inactive panel's: the rows of a dialog, the chosen row of a sidebar, the line the help's search marked, which `n` and `N` move as the cursor of the text, and the setting under the cursor of the Configuration dialog, its name and its check box; a combo box and a text field in it keep the colors of fields. What has a background of its own, as what a search found, keeps it (`Theme::unfocused_cursor`).
- **The background is a role of its own, `dialog_cursor_inactive`**, apart from the dialog's, its fields', and the focus's, in 256 colors too: the panels' `cursor_inactive` is the dialogs' `surface0` in the Catppuccin themes and the fields' blue in noon-dark. White in mc-classic, as cyan is the focus and the fields there, dimmed reverse video in `terminal`, as in the panels, `mantle` in the Catppuccin themes, and in the Noon themes `panel`, the panels' background, darker than the dialogs in noon-dark and lighter in noon-light: in the Catppuccin themes on the side away from the fields, where the text and the brackets of check boxes read; on `surface2`, tried first, they hardly did in Latte. `deep`, the color of the F-key bar, tried first in the Noon themes, read as a hole in the dialog.
- **The tab that shows in the title of a window takes it too**, in every theme, in place of the color of marks faint over the window or, where the theme had none, as mc-classic and `terminal`, the focus's colors (ADR 0159): it is chosen among the tabs as a row is under a cursor that has not the keys, and in the focus's colors it read as what has them. Bold, its number in the color of letters, as before. On a warning or an error, where the background is not the plain dialog's, it takes the focus's colors.

## Consequences

- A cursor without the focus looks the same in the panels and in the windows, and never as one with it.
- In mc-classic the colors of what warns, dark yellow, read less on white than on gray, in the state of a job under that cursor.
- In noon-light the cursor is a step from the white of fields, so a combo box or a text field on the row of a setting under it hardly stands apart.
- Lists that have the keys whatever has the focus, as the history and the location menu, are as before.
- `Theme::title_tab`, the tint of the tab, goes; the tint of marks stays for marked rows and callouts.
