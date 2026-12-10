# 0157. Each tab of the search of a tree keeps what it found

- Status: Accepted; amended by [ADR 0158](0158-the-search-of-a-tree-has-the-same-buttons-in-both-tabs-and-refresh.md): Refresh searches again, and [ADR 0160](0160-by-name-the-search-of-a-tree-takes-fds-pattern-and-excludes.md): each tab keeps its globs
- Date: 2026-12-09
- Amends: [ADR 0156](0156-tabs-in-the-title-of-a-window.md)

## Context

The tabs of the search of a tree, `1 fd` and `2 rg`, share its fields (ADR 0156): what is typed searches by name and in the text alike, as the tabs are switched back and forth while typing. Each switch threw away what the tab left had found and searched again, so going back to a tab lost its rows, its cursor, and its filter, and waited for a search whose answer was the one just thrown away.

Fields of their own for each tab would keep a tab whole, but the text typed in one would not carry to the other, which is what switching while typing is for.

## Decision

- **The fields stay shared; each tab keeps what it found**: its rows, how its search ended, the filter of the rows, the cursor, and the scrolling (`FindWindow::swap_tabs`, which keeps those of the tab that does not show in `OtherTab`). The filter takes the keys if it took them in the tab left, and matches as it did there, as the focus and its mode stay with a switch.
- **A tab shown again searches only if it has to**: if its search ended and the fields ask for what it searched for (`FindQuery`), what it found shows at once and no search starts; otherwise it searches as before, what it found last showing until the new search finds something or ends.
- **The search of the tab left stops**, as a new search stops the one before it: a tab left while it searched searches again when shown.
- **Only while the dialog is open**: `f /` and `f f` open it anew, as before.

## Consequences

- Going back to a tab after a look at the other shows its rows at once, where they were.
- What a tab found may be older than the files, as any rows are once a search ends; a change of the fields searches again.
- Two searches never run at once.
