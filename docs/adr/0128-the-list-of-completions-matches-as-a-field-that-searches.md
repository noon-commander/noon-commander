# 0128. The list of completions matches as a field that searches

- Status: Accepted; amended by [ADR 0161](0161-a-switch-that-nothing-matches-keeps-the-list-of-completions.md): a switch that nothing matches keeps the list, which says so
- Date: 2026-12-07
- Amends: [ADR 0046](0046-case-and-the-keys-of-search-fields.md), [ADR 0047](0047-search-fields-remember-their-way-and-case.md), [ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md)

## Context

The list of completions filters its names as the field is typed ([ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md)), but in one way only: by the start of a name, case never counting, as vim's 'fileignorecase' has it on macOS. Every other field that searches matches in the ways of its kind, with smart case first, and the keys after Ctrl+s and a click on its glyphs switch them ([ADR 0046](0046-case-and-the-keys-of-search-fields.md)), each keeping how it was until Noon Commander quits ([ADR 0047](0047-search-fields-remember-their-way-and-case.md)). In a directory of many names a few letters from the middle of one find it where its start does not; nothing in the list could match so.

The commands of `$PATH` were listed by the letters typed, and listed again where fewer were typed, so a way that matches a name anywhere had nothing to match.

## Decision

- **The list of completions is a field that searches, of its own kind** (`search::Kind::COMPLETION`): plain text, which is the start of a name there, as Tab completes in vim and bash, and fzf, which ranks the names best first and keeps them in the order of their names among matches as good. It has every case, smart case first. A capital typed now makes case count, as in every field; the Unicode form still never does.
- **The keys after Ctrl+s work in the list while it shows** (`search_input` before `completion` and `command_completion`), and only there: the path fields and the command line take none, and keep their width. `Ctrl+s r` and `Ctrl+s g` do nothing, as the list has neither way. A switch puts back what was typed, with none chosen, as Ctrl+d does, and matches the names listed again, without listing them; nothing matching closes the list.
- **Its glyphs end the bottom line of its frame**, the case before the way, where they fit; a click on one does what `Ctrl+s c` or `Ctrl+s Ctrl+s` does.
- **One slot for every list of completions** (`search::Slot::Completion`), in the path fields of Go to directory, F5, F6, F7, and Save, and on the command line. It opens the first time in `ui.default_search_mode`, plain for `regex`, then as it was last.
- **The commands of `$PATH`, and the programs and directories a first word with a `/` names, are listed whole**, once per Tab, and the list matches them as names; an edit with fewer letters no longer lists them again.

## Consequences

- With the default settings, `fzf`, Tab completes the best match by fzf's ranking, which may not start with what was typed; `Ctrl+s p` brings back the start of names, which the list keeps until Noon Commander quits.
- `D` no longer completes `dev`; `Ctrl+s i` ignores case.
- As fzf, what is typed is fzf's extended search, as in every field: blanks part words, and `!`, `^`, `'`, and a `$` at the end are operators, so a name that starts with one is completed as the plain way, `Ctrl+s p`, has it.
- A Tab on the first word of a command reads every directory of `$PATH` whole, in the background.
