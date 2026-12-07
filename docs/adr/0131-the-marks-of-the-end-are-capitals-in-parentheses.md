# 0131. The marks of the end are capitals in parentheses

- Status: Accepted
- Date: 2026-12-07
- Amends: [ADR 0023](0023-paging-stops-at-the-end.md), [ADR 0038](0038-viewer-reads-a-window-of-the-file.md), [ADR 0080](0080-the-viewer-edits-opens-and-follows-its-file.md)

## Context

The viewer and the help said `End` in place of the percentage once the end of the text showed (ADR 0023), and the viewer `Follow` while it followed its file (ADR 0080). The help names the key End the same way, `G, End`, as every key in text is written (`keymap::describe`), so the mark in its bottom frame read as a key to press. The viewer's dimmed line after the text said `EOF`, or `more below` while the file went on past what was read (ADR 0038): one in capitals, the other in words.

The mark of the end was written twice, in the viewer's Fluent file and in the app's, which have loaders of their own (ADR 0015) and cannot refer to each other's messages.

## Decision

- **Capitals in parentheses**, as less's `(END)`: `(END)` in place of the percentage, `(FOLLOW)` while the viewer follows its file, and on the dimmed line `(EOF)`, or `(MORE)` while the file goes on, as vim's `-- More --`. Parentheses, as the line of the mode writes `(insert)` and `(^X)`; not `<END>`, which vim reads as the key `<End>`, nor `[END]`, as the output of commands marks what happened to them, `[stopped]`.
- **In one place**: the four marks are a block of their own in the viewer's Fluent file (`viewer-mark-*`), which its position refers to. The help takes the mark of the end from the viewer (`noc_viewer::end_mark`) rather than a copy in the app's text: `noc` already depends on `noc-viewer`, and `noc-scroll`, which both share, has no text (ADR 0023).

## Consequences

- The marks no longer read as the name of a key or as text, and the help and the viewer say the end alike.
- `(END)` and `(FOLLOW)` take two cells more than `End` and `Follow`, so the path in the viewer's title is cut two cells sooner; `(MORE)` takes four fewer than `more below`.
- The help's mark is the viewer's text: a language that translated the app but not the viewer would show it in English there.
