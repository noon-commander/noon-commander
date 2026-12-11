# 0162. The search of a tree checks the arguments of its walk in a box of marks

- Status: Accepted; amended by [ADR 0165](0165-the-search-of-text-checks-how-ripgrep-reads-the-files.md): the Text tab's Options check how ripgrep reads the files too, after those of the walk
- Date: 2026-12-10
- Amends: [ADR 0027](0027-search-of-a-whole-tree.md), [ADR 0029](0029-files-and-directories-with-fd.md), [ADR 0057](0057-combo-boxes.md), [ADR 0160](0160-by-name-the-search-of-a-tree-takes-fds-pattern-and-excludes.md)

## Context

The search of a tree walked as fd and ripgrep do by default, but for `--hidden`, which followed `ui.show_hidden` (ADR 0027, ADR 0029). What ignore files leave out could not be found, nor what lies behind a symbolic link, and a search of `/` went into every mounted file system. By name, a glob with a `/` matched nothing, as fd matched the name alone (ADR 0160).

fd and ripgrep share most of these arguments, by the same names: `--hidden`, `--no-ignore`, `--follow`, `--one-file-system`; fd has `--full-path` too. `--no-ignore-vcs` is in `--no-ignore`, and only a user with `.ignore` files of their own would want it apart.

Five check boxes would take five rows of the dialog, from its rows; in one row they do not fit a narrow terminal. A combo box takes one row, but chooses one of its items. A menu of check boxes, as the View menu of F9 has, shows them all on demand.

## Decision

- **A box of marks** (`ComboBox::many`) is a combo box whose list checks any of its items rather than choosing one: `[--hidden --follow ▼]`, as wide as a text field, showing the items checked, apart by blanks, cut in its middle where they do not fit, or `none`. Its list shows a check box in front of each item, `[✓]` or `[ ]`, as the check boxes of dialogs and of the Configuration dialog, in the colors of fields, its check in the color of titles, as the dot of a combo box; they draw it in one place, `window::check_box`. A box can say what each item does (`ComboBox::with_details`): in the colors of the item, in a column of its own past a line between columns that meets the frame of the list, in the room the box leaves, so that the list stays under it, cut at its end where it does not fit.
- **Space checks the row under the cursor, or takes its check**, and so do Alt and the letter of a row and a click on it; the list stays open. Enter takes the marks and closes the list, and so does a click outside it, which a mouse has no other way to do; Esc closes it with the marks it had. In the list of every combo box Space is now Toggle, apart from Enter's Confirm; a box that chooses takes the row on either, as before. The box shows the marks taken while its list is open, as the choice shows while the cursor moves.
- **The search of a tree has a box of marks, Options, under its fields**, Alt+O, its label over it as theirs are (`Dialog::with_combo`), not before it on its line as a combo box of the other dialogs: by name fd's `--hidden`, `--no-ignore`, `--follow`, `--one-file-system`, and `--full-path`, last as the one ripgrep lacks, and in the Text mode ripgrep's four. The items are the arguments, which stay as they are in every language, each with what it does after it, which a translation may change, as `Hidden files and directories too`; their letters are those of fd's short forms where there are any: `h`, `i`, `l`, `o`, and `p`. `noc_tools::walk::Walk` gives fd and ripgrep the arguments they share.
- **Each tab keeps its own box**, as it keeps its globs (`Dialog::swap_combo_box`). The search starts again once the list closes with other marks, not at each check.
- **The marks open as they were last**, until Noon Commander quits, as the ways and cases of the fields do (ADR 0047), from `App::remember_searches`. The first time, `--hidden` is checked where the panels show hidden files, and nothing else; then `ui.show_hidden` no longer changes them.
- **With `--full-path` no place is marked** in the names found, as fd matches the pattern against the absolute path, which no row shows. The label of Pattern keeps its own arguments alone.

## Consequences

- What ignore files leave out, the trees behind symbolic links, and paths by name (`--full-path` with `**/src/*.rs`) can be found; a search of `/` can stay on its file system.
- The rows of the search are two rows fewer.
- `o h` in the panels no longer changes what the search of a tree finds once it has opened.
- A version of fd or ripgrep on a host that does not know an argument checked says so in place of the rows.
- `ComboBox` serves a list of check boxes in any dialog, as `Dialog::with_combo` takes one.
