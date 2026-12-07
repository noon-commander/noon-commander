# 0130. The help searches in a filter over it

- Status: Accepted
- Date: 2026-12-07
- Amends: [ADR 0046](0046-case-and-the-keys-of-search-fields.md), [ADR 0047](0047-search-fields-remember-their-way-and-case.md)

## Context

The help has hundreds of lines in sections: About, the keys of each part of the app, and tips. To find what a key does, or which key does something, one had to guess its section and scroll through it. Far's help searches with F7, and vim's and less's `/` searches what they show and `n` and `N` go on.

A list of what matches, apart from the help, as Ctrl+k shows the keys, would lose the sections, the titles over the lines, and the place of a line in its text. A search that only jumps, as vim's, shows one match at a time and nothing of the others.

## Decision

- **`/` opens a filter across the top of the help**, over the sidebar and the text, in Insert mode, as the filters of the lists take text (`help` falls back to `list` and `input` while it has the keys). It shows only while it has the keys or text.
- **The filter keeps what matches in every section**: About, the keys, and the tips. The sidebar shows only the sections it keeps, the last group on `└─`; the text, only the lines that match, and all those under a title that matches, a heading, the name of a group of keys, or the name of the section, with the titles over them. With none, the text says that nothing matches, or that what is typed is no regular expression.
- **One line found is marked in the colors of the cursor**, and what matches stands out in every line shown and in the sidebar, in the theme's `find_match`. Typing marks the first line found from the section shown on, as vim's incremental search does from the cursor; Up and Down in the filter, and `n` and `N` outside it, mark the next and the one before, round from the last to the first, through every section, which shows with it.
- **Enter goes to the line marked in the whole section**, which scrolls it into sight, in the middle if it was far, as vim's `n` does, or, where only the name of a section matches, shows that section whole; the filter goes, and what it found stays highlighted for `n` and `N`. `/` brings it back with its text. Esc leaves the filter, which stays while it has text; then Esc closes the help, as it closes the lists. Alt and the letter of a section show it whole.
- **Plain text or a regular expression, not fzf** (`search::Kind::HELP`): the lines keep their order, and fzf, which does not rank them there, matches too much at random. The keys after Ctrl+s and a click on the glyphs at the end of the filter switch the way and the case, which the help keeps until Noon Commander quits (`search::Slot::Help`), plain for `fzf` the first time.

## Consequences

- A line counts for `n` and `N` only if its own text matches: those kept under a title that matches are no stops.
- What stands out is found in each row of the screen alone: a match that the cut of a long line or the break of a wrapped one parts is not highlighted whole, and a regular expression with `^` or `$` matches the row as drawn, the key column before the text.
- A help opened again has no search; only its way and its case are kept.
