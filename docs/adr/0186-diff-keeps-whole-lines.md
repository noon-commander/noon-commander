# 0186. Diff keeps whole lines

- Status: Accepted
- Date: 2026-12-21
- Amends [ADR 0175](0175-f-d-shows-what-differs-in-the-viewer.md)

## Context

The viewer starts each painted line in the default style. Cutting a line at the file read limit could expose part of an escape sequence as text and lose the background on the rest of the line. Scrolling back after a jump could cut even a shorter line. Each fragment also counted as a line, so the positions used by F6 and F8 could drift.

The viewer also read `38:2::1:2:3` as RGB `(0, 1, 2)` followed by italic. The empty field names the default color space.

## Decision

Keep complete lines in both views that read bytes already in memory: `part_of_painted` for the unified layout and `part_of_lines` for raw output. If the first line exceeds the requested size, take it through its line feed or the end of the text.

When a jump lands inside a line, take that line as a part of its own, even near the end. Its start can be exactly where the parts read in order end. Every byte in the part then maps to the right line, even though the viewer estimates positions within a part by average line length. When reading toward a nearby byte in order, stop before its line or take the line alone.

A backward read ends at the next known part. Skip an incomplete first line if a whole line follows it. Otherwise extend the read back to the start of that one line. This lets a reload recover the same line from the part's starting byte and the number of lines to skip. Carry any remaining count across parts and batches. Reread known parts at their original offsets and lengths.

Keep the target on top while reading subsequent parts to fill the screen. At the end of the available text, read as many preceding parts as needed, keeping any pending reload position. Keep the screen dimensions across a switch and fill the new space before drawing a larger screen.

When the scroll bar measures bytes, use the visible fraction of a wrapped line to position the thumb and to find the screen row it was dragged to. While the mouse holds the thumb, keep the total and page size as drawn at the press, and draw the thumb at the requested offset. Otherwise rounding to a screen row, moving over shorter lines or receiving another batch can move the thumb away from the mouse. Dragging to the bottom always shows the last available page. Measure the bar again on release, another viewer command or a resize.

Remember whether the drawn bar measures bytes, lines or pairs. A batch can arrive before the next frame and move the first lines out of the window. A drag on the old scale still addresses the original line or pair in the comparison. Release the thumb before another viewer covers the comparison.

In the viewer's SGR parser, `;` separates parameters and `:` separates fields within one parameter. Accept `38:2:r:g:b`, `38:2::r:g:b` and `38:2:space:r:g:b` and use the RGB components directly. The same rules apply to background and underline colors. The viewer consumes underline colors without displaying them.

## Consequences

The viewer can wrap a long line without losing its colors or changing the logical line count. A single line can exceed the viewer's memory window and delay input while the viewer prepares it. F3 keeps the file read limits of [ADR 0078](0078-the-viewer-reads-small-parts.md). Linked columns already use whole rows.
