# 0179. Measure and edit whole graphemes

- Status: Accepted
- Date: 2026-12-16
- Amends [ADR 0015](0015-viewer-and-text-crates.md) and [ADR 0022](0022-vim-modes.md)

## Context

A letter and its accent can be separate Unicode characters in a file name, especially on macOS. A cursor could stop on the accent and Backspace could leave the letter behind. A heart with an emoji variation selector takes two cells on screen, but adding the widths of its characters gave one. A line cut to fit could move the next column, and a tab after the heart reached the wrong stop.

## Decision

- `noc-text` measures extended grapheme clusters with `unicode-segmentation` and ratatui's `CellWidth`, the same measure the terminal buffer uses. This replaces its direct dependency on `unicode-width`. It draws nothing. Fitting, wrapping, splitting and tab expansion use that measure. The viewer counts and draws wrapped rows at the same boundaries.
- In text fields and on the command line a position, a count of characters and the ends of a selection count graphemes. Motions that look for a character or classify words use the first character of each grapheme. Editing and registers take the corresponding byte ranges of the original text. After insertion the cursor follows the resulting grapheme, even when the last key extended the one before it.
- The screen counts cells. Either cell of a wide grapheme belongs to the same position on a click. A password shows one mask per grapheme. Search keeps its character indexes; a match in a grapheme lights the whole grapheme in a panel.

## Consequences

The same file name can take different numbers of bytes in NFC and NFD. Its display and editing need no conversion between them. The viewer keeps the fast path for ASCII and indexes long lines at grapheme boundaries.
