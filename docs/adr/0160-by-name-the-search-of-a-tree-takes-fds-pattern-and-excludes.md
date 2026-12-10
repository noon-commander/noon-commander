# 0160. By name, the search of a tree takes fd's pattern and what it excludes

- Status: Accepted; amended by [ADR 0162](0162-the-search-of-a-tree-checks-the-arguments-of-its-walk-in-a-box-of-marks.md): `--full-path` in the box Options lets a glob match the path; by [ADR 0164](0164-the-fields-of-the-search-of-a-tree-name-the-arguments-of-their-programs.md): `Exclude glob (--exclude):`, how to type it a placeholder, `--regex` in the label of Pattern, and the fields of the Text mode Pattern and Glob
- Date: 2026-12-10
- Amends: [ADR 0029](0029-files-and-directories-with-fd.md), [ADR 0047](0047-search-fields-remember-their-way-and-case.md), [ADR 0157](0157-each-tab-of-the-search-of-a-tree-keeps-what-it-found.md)

## Context

By name, the search of a tree took the fields of its Text mode, Text and Files (ADR 0029). A glob of Files after `!` went to fd as `--exclude`; fd cannot take the others with its pattern, so `noc-tools` kept what they let through with globset, after fd had walked the whole tree and printed every name. Two fields matched names, the text and those globs, though fd has one pattern, which can be a glob itself (`--glob`). The labels named ripgrep's fields, not what fd did with them.

The tabs shared both fields (ADR 0157). With Files meaning other things in each tab, `*.rs` typed for ripgrep would have read as what fd leaves out.

## Decision

- **By name, the first field is Pattern**: what the names must match, as it is (`--fixed-strings`), as a regular expression, or as a shell pattern that the whole name matches (`--glob`), the three ways of its field (`search::Kind::PATTERN_FD`), which Ctrl+s Ctrl+s goes round and Ctrl+s g goes to. A glob marks no place in the names found, as in `g +`; fd says what is wrong with one.
- **The second is Exclude, `Exclude (separated by spaces):`**: each glob, split at spaces as before, is an `--exclude`, which leaves out what it matches, a directory with all below it. A `!` is part of the glob. `noc-tools` no longer keeps what other globs let through (`fd::Names::keeps` goes). Its letter is `x`, as `e` is Edit's.
- **The labels follow the tab** (`Dialog::set_label`): Text and Files in the Text mode, Pattern and Exclude by name.
- **The label of Pattern names the arguments fd takes it with** other than its defaults, a regular expression with smart case: `Pattern (--glob --ignore-case):`, else `Pattern:`. They come from what builds fd's command line (`fd::Query::pattern_flags`), so the label cannot say other than what runs, and follow each switch of its way or case.
- **The text is shared, the globs are not**: each tab keeps the field of its globs whole, its text, cursor, and changes (`Dialog::swap_field`), and how each of its fields matches, in `OtherTab`; the field that comes takes the mode of the one that goes, as the focus stays.
- **The pattern remembers its way and case apart** from ripgrep's text (`search::Slot::FindPattern`), as ripgrep has no glob.

## Consequences

- `*.rs` in Pattern finds the Rust files by name, as `fd --glob '*.rs'`, and fd no longer prints every name to be filtered after.
- A glob with a `/` in Pattern matches nothing, as fd matches the name alone without `--full-path`.
- A glob of Pattern that fd cannot read shows fd's error in place of the rows; its glyph is not crossed out.
- What was typed in Files of the Text mode does not carry to the other tab; switching while typing the text still does.
