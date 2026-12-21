# 0188. Diff keeps its position after a jump

- Status: Accepted
- Date: 2026-12-21
- Amends: [ADR 0175](0175-f-d-shows-what-differs-in-the-viewer.md)

## Context

In a large comparison, `G` or dragging the scroll bar can leave a gap between the parts the viewer has read. Switching from raw or unified text with F6 or F8 then lost the top line. Counting back from the end works only once the viewer has read that far. Asking the viewer to count its way to a distant line in the new view would make the UI wait while it prepared all the intervening text.

## Decision

Use the line counts already available from the layout. Raw text has one line per entry in the map from printed lines to rows. The last entry gives the last unified row, even when the layout hides a `diff` command. Linked columns have their own row index: additions can map back to earlier removals.

On the layout worker, record the cumulative number of line feeds at each 64 KiB boundary. Keep separate indexes for raw and painted text: hiding commands and adding colors and dividers change the offsets. Each batch of a directory walk adds the counts for the boundaries it crosses, using the byte and line totals of earlier batches.

After a jump, look up the block containing the actual start of the part, which can precede the requested byte ([ADR 0186](0186-diff-keeps-whole-lines.md)). Count line feeds up to that start within the block. The viewer keeps the resulting line number beyond the gap. Reading an earlier part moves that number back. Discarding text outside the window or receiving another batch leaves it valid.

Use the first printed line of the top row to find the corresponding row in the new view. For raw or painted text, binary search the counts for the first block containing the preceding line feed, then locate it within that block. Linked columns use their existing row index. Open a distant part directly at the resulting line boundary. Keep the usual read threshold for nearby rows.

After a switch, the top row can be the first row in memory. Carry the remaining movement across reads in either direction, including several motions from one turn of the mouse wheel. On `R`, locate the same logical row in the replacement layout, whose earlier lines can have different lengths. Until a directory walk reaches that row, show the last available page. Jump to the row as soon as it arrives, unless the reader has moved.

## Consequences

F6 and F8 keep the logical line after `G`, dragging the scroll bar and scrolling back, including during a directory walk. A pair maps back to its first printed line. While a walk is in progress, pairing lines can leave space below the last pair. Scrolling up moves by the requested number of rows. `G` fills the last available page.

Each index uses about 128 KiB per GiB of text on a 64-bit machine. A lookup in either direction scans at most 64 KiB. Reading a part still takes whole lines, however long. F3 keeps its existing read limits and numbering.
