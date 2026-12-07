# 0129. Tab puts in the start the matches share

- Status: Accepted
- Date: 2026-12-07
- Amends: [ADR 0022](0022-vim-modes.md), [ADR 0124](0124-the-command-line-completes-the-entry-under-the-cursor-first.md), [ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md)

## Context

Tab completed as vim's command line with 'wildmode' full: of several matches, the first went in whole at once, on the command line the entry under the panel's cursor ([ADR 0124](0124-the-command-line-completes-the-entry-under-the-cursor-first.md)), and Shift+Tab put in the last ([ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md)). The list showed what else there was only after a name was already in the field, though a name is rarely the one meant before one has seen the list, and taking it out again took a key. bash, zsh, and fish put in only what the matches share and show them; so does vim with `wildmode=longest:full,full`, which many set.

## Decision

- **Tab completes as vim's command line with `wildmode=longest:full,full`.** One match goes in, as before. Of several, the start they all share goes in, where it is longer than what was typed, and the list shows them with none chosen; the next Tab, a move in the list, puts in the first, on the command line the entry under the panel's cursor, as before.
- **The start is shared as the names have it**: their case, in place of the case typed, where all of them have one, and nothing where they differ; and cut where it would split a character in NFC, as names on macOS are decomposed. As fzf matches, it is shared only where the matches start with what was typed.
- **What was typed stays what the list puts back**, as in vim: Ctrl+e, Esc, and going round take the start shared out again. Enter keeps what is in the field, the start shared too, and the next Enter confirms.
- **Shift+Tab completes as Tab**, and in the list goes on from the last match; `complete_last` is gone. vim's first Shift+Tab puts in the last match at once, which is what Tab no longer does.
- **Left and Right in the list complete as Tab** in the directory above and in the one chosen.
- **Ctrl+y with none chosen keeps the match Tab would put in**, on the command line the entry under the panel's cursor.

## Consequences

- One Tab more to put a match in: Tab, then Tab, or Ctrl+y.
- With the default `fzf`, whose matches rarely share a start, the first Tab mostly lists them only, as Ctrl+d does.
- The case of the names that the start brings may make case count after it, with smart case: after `docu` became `Document`, deleting back to `Do` no longer matches `downloads`, as `do` did.
