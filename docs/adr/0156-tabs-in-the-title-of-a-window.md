# 0156. Tabs in the title of a window

- Status: Accepted; amended by [ADR 0157](0157-each-tab-of-the-search-of-a-tree-keeps-what-it-found.md): each tab of the search of a tree keeps what it found, and [ADR 0158](0158-the-search-of-a-tree-has-the-same-buttons-in-both-tabs-and-refresh.md): the buttons stay the same across its tabs, and the focus no longer comes to the default in place of Cancel, and [ADR 0159](0159-tabs-in-a-title-take-the-colors-of-their-window.md): the tabs take the colors of their window, the one that shows tinted as a marked row, and since [ADR 0163](0163-one-look-for-the-cursor-without-the-focus.md) as a cursor without the focus
- Date: 2026-12-09
- Amends: [ADR 0018](0018-mouse-support.md), [ADR 0029](0029-files-and-directories-with-fd.md), [ADR 0033](0033-letters-in-dialogs.md), [ADR 0057](0057-combo-boxes.md)

## Context

The search of a tree has two modes, Files and dirs, with fd, and Text, with ripgrep (ADR 0029). Since ADR 0057 they were the choices of a combo box, `Mode: [Text ▼]`, on a line of its own above the fields: switching took Alt+M and then Alt+X or Alt+D, or Shift+Tab, Space, `j`, and Enter, which leave the field typed in, and the line gave the rows one row less. Two modes are not a setting chosen once among many, as an algorithm or a theme is: they are two views of one window, switched back and forth while typing, which tabs are for.

lazygit names the tabs of a panel in the top line of its frame; the panels of Noon Commander do too, with `ui.tab_bar` in the frame, each tab after its number, and Alt+1 … Alt+9 show the tab of the digit. vim goes through its tab pages with `g t` and `g T`, and the panels through their tabs with the same keys.

The names of the tabs among the line of the frame, `Find ═ Text ═ Files and dirs`, read as one title, and the tab that shows, in the colors of a button with the focus, as a second focus. What a mode does is the program it runs, whose name is short.

Other windows will want tabs, so they are a widget of their own rather than a part of the search.

## Decision

- **Tabs go at the end of the title line** of a window, before its right corner, between `╡` and `╞` (`┤` and `├` in single frames, `Lines::tab_ends`), parted by `│`: each its number and its label, `╡ 1 fd │ 2 rg ╞`. They take the colors of the line of tabs over a panel (`ui.tab_bar = "line"`): between the ends, which are the frame's, the others and the `│` on its dark (`tab`), the one that shows in those of a panel's tab that shows on the side with the keys (`tab_active`), and every number in the accent (`tab_number`), as on that side, as if the window were that panel. One code draws a tab in either place (`tabs::tab_styles`, `tabs::tab_spans`); no theme needs a color of its own for them. A strip in the colors of the panels' line of tabs reads as tabs, where a bold name alone read as a part of the title.
- **The title names the tab that shows**: the title, the tab's name, and its label, parted by `·`, as the line of the mode parts its sections (ADR 0032), centered on the window as other titles are, or as near as the tabs leave with a cell of the frame's line before them, `╔═══ Find · Files and dirs · fd ═══╡ 1 fd │ 2 rg ╞╗`. The line is cleared first, so nothing keeps the bold of the title the frame drew. Where they do not fit, the label goes from the title, then the name, then the title itself; then the tabs lose their end.
- **The tabs take no focus**: they are no stop of Tab, and what has the focus keeps it, in its mode, as a tab changes. So a mode switches while typing in a field, and the text goes on where it was.
- **The number of a tab is its letter** ([ADR 0033](0033-letters-in-dialogs.md)), as the digits of the categories of the Configuration dialog are, and as Alt and a digit show a panel's tab: Alt and it show the tab from anywhere, in every mode, while typing too; Alt and the number of the tab that shows does nothing. Binding Alt+1 … Alt+9 in `dialog` instead would take them from the Configuration dialog. In Normal mode, `g t` shows the next tab and `g T` the one before, round, and after a count `g t` the tab of that number and `g T` as many before, as vim's do with its tab pages, in the context `dialog`, so that a field in Normal mode and the rows of a dialog take them too. Ctrl+PgDn and Ctrl+PgUp do the same, as vim's `<C-PageDown>` and `<C-PageUp>`, in Insert mode too: in a text field of a dialog (`dialog_input`) and in the filter of the rows of the search (`find`), which go on taking text. The panels do not bind them, as mc and Far go into a directory and up with them there. A click on a tab shows it ([ADR 0018](0018-mouse-support.md)); on the title it does nothing.
- **One widget** draws and keeps them: `TitleTabs` (`tui/title_tabs.rs`), which draws over the frame that `window::draw_box` drew, with the dots of a wait in front of the title (ADR 0149), says which tab a click is on, and shows a tab by its index, its number, or the next; whoever holds it gives it the keys. `Dialog::with_tabs` puts them in a dialog, whose `tab()` says which shows.
- **The search of a tree has them** in place of its combo box: `1 fd`, Files and dirs, and `2 rg`, Text ([ADR 0029](0029-files-and-directories-with-fd.md), [ADR 0057](0057-combo-boxes.md)). The labels are the names of the programs, not the command that runs, which may be `fdfind` or a path: so the title does not change once a host answers. Its fields start right under the title. `f /` and `f f` still open it on either tab.

## Consequences

- Switching the mode of the search takes one key, Alt+1, Alt+2, Ctrl+PgDn, or Ctrl+PgUp, or `g t` in Normal mode, and leaves the focus where it was; the rows get the line of the combo box back.
- The title says which program searches; the name of the tab that does not show is not on the screen, only its number and program.
- The search has no combo box, so its keys never go to the list of one (`combo_box`); F3, F4, and `/` work wherever its focus is.
- `g t`, `g T`, Ctrl+PgDn, and Ctrl+PgUp are bound in every dialog, which shows them in the help and the key hints, also where it has no tabs, where they do nothing but close the list of completions, as any key it does not bind. Alt and the numbers are not in the preset, as no letter of a dialog is.
- Some terminals take Ctrl+PgDn and Ctrl+PgUp for their own tabs, and macOS may take Ctrl and the arrows that Fn makes the page keys; Alt and the numbers, and `g t`, still work there.
- Changing the buttons with the mode, the focus on one that goes, View or Edit, comes to the default, Go to, rather than to Cancel in its place, which Enter would press unawares (`Dialog::set_buttons`).
- A window with tabs and a long title on a narrow screen loses its title before its tabs.
