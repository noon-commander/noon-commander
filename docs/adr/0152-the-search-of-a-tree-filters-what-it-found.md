# 0152. The search of a tree filters what it found

- Status: Accepted; amended by [ADR 0153](0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md): Tab and a click reach the filter while it shows
- Date: 2026-12-09
- Amends: [ADR 0027](0027-search-of-a-whole-tree.md), [ADR 0047](0047-search-fields-remember-their-way-and-case.md), [ADR 0130](0130-the-help-searches-in-a-filter-over-it.md), [ADR 0147](0147-the-search-of-a-tree-counts-on-the-line-over-its-buttons.md)

## Context

The search of a tree (`f /`, `f f`) can find thousands of lines in hundreds of files. To narrow them, one had to change the text or the globs, which searches the whole tree again, and the new pattern has to find the lines the old one did. The lists and the window of checksums have a filter, and the help a search that filters it, but the rows of the search had none.

A filter as the lists have, which matches each row alone, would keep lines without the file they belong to, and lose a file's lines when only its path matches. The help has the same problem with its titles and keeps what is under a title that matches.

## Decision

- **`/` types in a filter over the rows wherever the focus is**, but in the open list of the modes, in Insert mode, as in the lists and the help (`find` falls back to `list` and `input` while it takes text). In a field it does from Normal mode, and after Ctrl+o, as vim runs one command of Normal mode from Insert mode: in Insert mode `/` is text, which globs such as `src/*.rs` and patterns with paths need. It narrows what was found and searches nothing again. Enter goes to the row under the cursor, as Go to does; Esc goes back to the rows; Tab and Shift+Tab leave it, as in the window of checksums; F3 and F4 still view and edit.
- **It keeps what goes with what matches, as the help's search does**: a line that matches shows with its file, and a file whose path matches with all its lines. By name, a path that matches shows.
- **It shows only while it takes the keys or has text**, as the help's search; a line stands in its place otherwise, which says where the search goes, as before (`Picker::folded`). Its text stays across searches, so that what comes later is filtered too.
- **Plain text or a regular expression, not fzf** (`search::Kind::FOUND`), as the help's search: the lines keep their order under their files, which fzf would rank apart. It keeps its way and its case until Noon Commander quits (`search::Slot::FindFilter`), plain for `fzf` the first time.
- **The count over the buttons says how many of all it shows** while it has text, `1 of 3 lines in 1 of 2 files`, `1 of 2 files`, or `1 of 2 files and 1 of 1 dir`.

## Consequences

- `] f` and `[ f` in the viewer go through the files the filter shows.
- What the filter matches does not stand out in the rows, where the matches of the search do.
- While the filter has text, what it finds the rows by is built again for each batch of what the search reports: one pass over all of them.
