# 0126. One pop-up list for combo boxes and completions

- Status: Accepted; amended by [ADR 0150](0150-the-list-of-completions-waits-in-a-skeleton.md): the list of completions draws a skeleton in its frame while its names are on their way
- Date: 2026-12-06

## Context

The list of a combo box ([ADR 0057](0057-combo-boxes.md)) and the list of completions ([ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md)) both pop up from a line, as vim's pop-up menu: under it, or above it where there is more room, at most ten rows in a frame, with a scroll bar, rows the mouse presses. Each did it with code of its own, and they had drifted apart. The list of a combo box was in the colors of text fields, so that it stands apart from the dialog it covers, and its rows scrolled as vim's window does, with 'scrolloff'. The list of completions was in the colors of the dialog, though it covers one too, and scrolled only as far as the match chosen showed.

## Decision

- **One pop-up list** (`PopUpList`, `tui/pop_up_list.rs`) places the list, draws its frame, its rows with a blank on either side inside the frame, as vim's pop-up menu leaves, and its scroll bar, scrolls its rows as vim's window does (`tui/scroll.rs`), and knows where it drew them, for the mouse. The combo box and the list of completions hold one each.
- **What differs stays with its owner**: what a row says, how wide the list is, and the keys. In a combo box the cursor moves apart from the choice until Enter takes it; in the list of completions the match chosen is in the field, round through what was typed, and dragging the thumb leaves it where it is until the next move.
- **The list of completions looks and scrolls as the list of a combo box**: in the colors of text fields, of the tone of a red or yellow dialog too, the match chosen in the colors of the choice under the cursor, with rows kept above and below it.
- **A completion has the icon and the color of the panels**, the icon with `ui.icons` only: the listing passes the entries whole, so that links and modes count as in the panels, and the icon is toned down as there. The name is in the color of its kind over the field, but under the cursor, whose colors replace it as in the panels; and not in `mc-classic`, whose colors of kinds do not show on its cyan fields. Over the command line the list is no narrower than 15 cells, as vim's 'pumwidth', and the names still start under the word completed, their icons before it; in a dialog the frame stays inside the dialog's.

## Consequences

- A fix to how the lists pop up, scroll, or draw reaches both.
- The list of completions stands apart from the dialog under it, as the list of a combo box does.
- A combo box that takes typed text, the next step of ADR 0057, can build on the same list.
