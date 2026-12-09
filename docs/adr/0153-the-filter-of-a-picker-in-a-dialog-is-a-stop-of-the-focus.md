# 0153. The filter of a picker in a dialog is a stop of the focus

- Status: Accepted; amended by [ADR 0154](0154-the-filter-of-the-window-of-checksums-folds.md): the filter of the window of checksums folds, and is no stop then
- Date: 2026-12-09
- Amends: [ADR 0058](0058-the-window-of-checksums-filters-and-views-them.md), [ADR 0061](0061-a-picker-is-a-part-of-a-dialog.md), [ADR 0152](0152-the-search-of-a-tree-filters-what-it-found.md)

## Context

The rows of a picker in a dialog and the filter over them were one stop of the focus ([ADR 0061](0061-a-picker-is-a-part-of-a-dialog.md)): Tab came to the rows, in Normal mode, and only `/` typed in the filter. Tab in the filter left it for the stop after the rows, past them, and Shift+Tab came back to the rows, never to the filter. In the search of a tree (`f /`, `f f`), Tab from the field of the files went past a filter with text to the rows, and from the filter to Go to: the focus did not go the way the dialog is drawn, filter over rows ([ADR 0152](0152-the-search-of-a-tree-filters-what-it-found.md)).

A click on the filter did nothing either, but on the glyphs at its end: the picker knew where its rows and those glyphs were, not where its filter was. A click on a field of a dialog gives it the focus and puts its cursor at the character clicked on.

## Decision

- **While the filter shows, it is a stop of its own, before the rows**, as it is drawn over them (`Picker::filter_shows`): Tab goes from the stop before to the filter, from the filter to the rows, and from the rows to the stop after; Shift+Tab goes back the same way. A folded filter with no text ([ADR 0152](0152-the-search-of-a-tree-filters-what-it-found.md)) shows nothing to stop at, and Tab goes past it to the rows; `/` still opens it.
- **Rows that show none are no stop**, before the search finds any or once the filter hides them all: Tab, the motions, and Home and End go past them, from the filter too, which stays a stop while it shows, so that its text can still be changed.
- **Only the moves that come in Insert mode stop there**, Tab and Shift+Tab, and the motions from a field in Insert mode, as the filter has no Normal mode: a field the focus comes to is in the mode of the move, and the motions in Normal mode go to the rows, past the filter, as they did. The stop stays `Focus::Picker`, with the filter taking the keys: what holds the dialog needs nothing new.
- **A click on the filter gives it the keys, from anywhere in the dialog, and one on its text puts its cursor at the character clicked on**, as in a field of a dialog (`Picker::filter_at`, `Picker::pointer`); a click on a row gives the rows the focus, from the filter too, which then stops taking the keys. A folded filter with no text then folds, and the rows move up a line under the pointer: a double click takes the row of its first click, not the one that came under its second. The picker keeps where it drew the filter and its text, as it keeps its glyphs. The windows that are a picker alone, such as the history of commands, take the click so too: after Esc, it types in the filter again, as `/` does.

## Consequences

- In the window of checksums, Tab in the filter goes to the rows, and from them to the buttons, rather than straight to the buttons, unless the filter hides every row; Shift+Tab on the rows goes to the filter, and Tab from the last button comes round to the filter.
- Where the filter is too narrow for its glyphs, the prompt and the text are cut as one: a click on it gives it the keys, its cursor staying where it is.
- The search of the help keeps its own filter, whose click gives it the keys without moving its cursor.
