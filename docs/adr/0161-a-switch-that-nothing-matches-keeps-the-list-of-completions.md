# 0161. A switch that nothing matches keeps the list of completions

- Status: Accepted
- Date: 2026-12-10
- Amends: [ADR 0128](0128-the-list-of-completions-matches-as-a-field-that-searches.md)

## Context

The keys after Ctrl+s switch how the list of completions matches, and its case, while it shows ([ADR 0128](0128-the-list-of-completions-matches-as-a-field-that-searches.md)); a switch that nothing matched closed the list, as an edit that nothing matches does ([ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md)). The path field or the command line under it then had the keys, and those take none after Ctrl+s: Ctrl+s went with nothing, and the key after it was a key of its own. Going round the cases with `Ctrl+s Ctrl+c`, the press after the one that closed the list closed the dialog, or gave up the command line, with what was typed; `Ctrl+s c` typed a `c`.

Every other field that searches stays as it is when a switch matches nothing: quick search keeps its text ([ADR 0042](0042-quick-search-types-only-what-matches.md)), and the lists say that nothing matches in place of their rows ([ADR 0148](0148-callouts-look-as-marked-rows.md)).

## Decision

- **A switch keeps the list where nothing matches** (`Completing::switched`, `Choices::nothing`): it says `Nothing matches.` in an info callout in place of its rows, as the lists do, with the glyphs of how it matches on its bottom line, as wide as the text needs on the command line. It keeps the keys, and the next switch, or a click on a glyph, matches the names listed again.
- **Its keys are those of the list**: Tab, Shift+Tab, Up, Down, and the page keys put back what was typed, which is in the field; Ctrl+y, Enter, Ctrl+e, and Esc close it, leaving what was typed; Ctrl+d lists the directory again, and closes it where nothing matches, as before; Left and Right complete in the directory above and in the one typed, and Right closes it where there is none to go into, as ever. A click on the callout does nothing.
- **An edit closes it where nothing matches**, as ever: the list stays only through switches.

## Consequences

- `Ctrl+s Ctrl+c` goes round the cases of the list, and `Ctrl+s Ctrl+s` round its ways, without closing the dialog or the command line, nor typing in them.
- Ctrl+c after Ctrl+s in a path field or on the command line without a list still closes the dialog or gives up the line, as Ctrl+c alone does there.
