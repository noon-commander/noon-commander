# 0166. Enter in a field of the search of a tree goes to the rows

- Status: Accepted
- Date: 2026-12-11
- Amends: [ADR 0027](0027-search-of-a-whole-tree.md), [ADR 0057](0057-combo-boxes.md), [ADR 0061](0061-a-picker-is-a-part-of-a-dialog.md)

## Context

In the search of a tree (`f /`, `f f`), Enter in a field pressed Go to, the default button, as in every dialog: it went to the row under the cursor of the rows, the first, without the rows ever having the focus ([ADR 0027](0027-search-of-a-whole-tree.md)). To choose another row, the focus had to come to the rows first: Tab three times from Pattern, past Glob or Exclude and Options, four while the filter showed, or Esc and `j` three times. mc's Find File and Far's Find file ask for what to find in a dialog, and Enter there shows what they found in a list that has the focus, where Enter goes to the row.

An Alt key with a letter on the line over the rows, `Found in`, was tried and dropped: a label with a letter on that line read poorly against the path after it.

## Decision

- **Enter in a field or on a combo box of a dialog goes to the rows of its picker while they show any**, in Normal mode, as mc's and Far's Find File show what they found after Enter; Enter there presses the default button. With no row, Enter presses the default button, as before (`Dialog::handle_typed`). The search of a tree is the one dialog with fields over a picker, so it alone changes: Enter in Pattern, Glob, Exclude, or on Options goes to the rows, and Enter again goes to the row, as Go to does.
- **Rows that have the focus and show none once a search ends leave it to the first field, Pattern, typing** (`Dialog::leave_empty_rows`, from `FindWindow::finished`), and so do they on a switch to a tab whose search ended with nothing, as rows that show none are no stop: Enter typed before the search answered goes to the rows of the last one, which the next may take away. Else the focus stayed on nothing, where letters were the keys of the rows, `q` and Esc closed the dialog, and the text was lost. Switching to a tab that searches again leaves the focus where it is, as before, until that search ends.

## Consequences

- Going to the first row from a field takes Enter twice, or Alt+G, where it took Enter once.
- The rows of a search before the last, which show while the next one searches, get the focus too, as Tab gives it to them; they take no Enter until the search shows its own.
