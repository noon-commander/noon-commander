# 0147. The search of a tree counts on the line over its buttons

- Status: Accepted; amended by [ADR 0148](0148-callouts-look-as-marked-rows.md): the limit and the errors are callouts, and [ADR 0149](0149-dots-in-a-title-wait-for-what-the-window-shows.md): no dots turn in the title, but in front of the count while the search goes on, and a skeleton stands for the rows of the last search once the next one has taken a while
- Date: 2026-12-09
- Amends: [ADR 0027](0027-search-of-a-whole-tree.md), [ADR 0029](0029-files-and-directories-with-fd.md), [ADR 0037](0037-spinners.md)

## Context

Under the rows of the search of a tree (`f /`, `f f`), apart from them by a line, a status said how many it found, that it stopped at `[search] max_results`, and the errors ripgrep or fd told of; while it searched, a skeleton stood for the count. It took two lines at least, four with the limit and the errors, from a window whose rows are what it is for. The count came only once the search ended, though the rows came as it went, and with no row it said `0 files`, even by name.

## Decision

- **How many the rows show is on the line over the buttons, at its left end**, as a title on the frame, in the color of titles, after a magnifier, or `#` without icons (`Glyphs.found`), as where it searches is on the line over the rows after the icon of a directory: `╟─ # 3 lines in 2 files ────╢` (`Body.buttons_label`). It counts the rows as they come, while it searches too. The rows of the last search stay until the next one finds something, and their count with them. While a skeleton stands for the rows, before the first come or over those of the last search, it says `Searching…` in place of the count: zero would say that it found nothing before it knows. Once it ends with no row it counts zero, in the words of what the fields search for, `0 lines in 0 files`, `0 files`, or `0 files and 0 dirs`, while why it cannot search shows in place of the rows too, as when a host goes after the first rows came: the line is always there, and does not come and go as the user types.
- **That it stopped at the limit, and the errors**, are the last lines of the room of the rows, with no line over them (`Body.footer_top`), in the colors of warnings, bold, once the search ends. They do not scroll, and neither the cursor nor the mouse takes them.
- **What shows in place of the rows stays at their top**: `Nothing found.`, the error of a pattern, or why it cannot search.
- **The status has no skeleton**: the dots in front of the title and the skeleton of the rows say that it searches.
- **By name, and listing the files with no text, the skeleton of a row is the bar on the left alone**, which the shine crosses alone (`Waiting.right_bar`): such a row has its icon and its path and nothing on the right, where a file found by its text has how many of its lines matched.

## Consequences

- The rows get two lines more: the count and the line over the status.
- The limit and the errors take one or two lines from the rows when the search ends, which may scroll them to keep the cursor in sight.
