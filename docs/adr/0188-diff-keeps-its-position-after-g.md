# 0188. Diff keeps its position after `G`

- Status: Accepted
- Date: 2026-12-21
- Amends: [ADR 0175](0175-f-d-shows-what-differs-in-the-viewer.md)

## Context

In a large comparison, `G` can leave a gap between the first and last parts the viewer has read. The viewer could count lines from the start only as far as the gap. Switching from raw or unified text with F6 or F8 then lost the top line. Asking the viewer to count its way to a distant line in the new view would make the UI wait while it prepared all the intervening text.

## Decision

Use the line counts already available from the layout. Raw text has one line per entry in the map from printed lines to rows. The last entry gives the last unified row, even when the layout hides a `diff` command. Linked columns have their own row index: additions can map back to earlier removals.

When the viewer reaches the end, subtract the number of whole lines read beyond the gap from the available line count. Keep the resulting number of the first line beyond the gap. Reading an earlier part moves that number back. Discarding text outside the window or receiving another batch leaves it valid. This relies on [ADR 0186](0186-diff-keeps-whole-lines.md).

Use the first printed line of the top row to find the corresponding row in the new view. Find its byte offset in that view by counting line breaks from the nearer end in lines, or by looking up the linked row. For a distant row, open the first part at that boundary with its line number. Keep the usual read threshold for nearby rows.

After a switch, the top row can be the first row in memory. Carry the remaining movement across reads in either direction, including several motions from one turn of the mouse wheel. On `R`, locate the same logical row in the replacement layout, whose earlier lines can have different lengths. Until a directory walk reaches that row, show the last available page. Jump to the row as soon as it arrives, unless the reader has moved.

## Consequences

F6 and F8 keep the logical line after `G` and after scrolling back, including during a directory walk. A pair maps back to its first printed line. While a walk is in progress, pairing lines can leave space below the last pair. Scrolling up moves by the requested number of rows. `G` fills the last available page. A switch can scan part of the destination text for line breaks without preparing it for display or keeping another index of every line.

Dragging the scroll bar into the middle of uncounted text can still leave the top line unknown. F3 keeps its existing read limits and numbering.
