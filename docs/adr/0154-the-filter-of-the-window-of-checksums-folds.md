# 0154. The filter of the window of checksums folds

- Status: Accepted
- Date: 2026-12-09
- Amends: [ADR 0058](0058-the-window-of-checksums-filters-and-views-them.md), [ADR 0153](0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md)

## Context

The window of the checksums of several files (`f #`) opens on its rows, in Normal mode, as a result to read (ADR 0058), with an empty filter over them that takes nothing until `/`. The search of a tree, which opens on its fields, shows its filter only while it takes the keys or has text (`Picker::folded`, [ADR 0152](0152-the-search-of-a-tree-filters-what-it-found.md)), as the help's search does. An empty filter that takes no keys says nothing but that `/` filters, which the help and the key hints say, and takes two lines, the filter and the line under it, from the rows. Since ADR 0153 it is a stop of the focus too, which Tab came to though nothing was typed in it.

## Decision

- **The filter of the window of checksums folds as that of the search of a tree**: it shows over the rows only while it takes the keys, after `/`, or has text. Folded, nothing stands in its place, not a line, as the window has nothing to say there: the rows start right under the title, as in the list of jobs (`Picker::bare` on a folded picker).
- **Folded, it is no stop of the focus** ([ADR 0153](0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md)): Tab from the last button and Shift+Tab on the rows go past it, and `/` opens it.

## Consequences

- The window is two lines shorter until `/`, and grows by two lines as the filter shows, centered as before; with text kept in the filter it stays that tall.
- A click cannot reach a folded filter; `/` does.
