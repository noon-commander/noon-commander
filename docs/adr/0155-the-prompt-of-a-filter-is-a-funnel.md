# 0155. The prompt of a filter is a funnel

- Status: Accepted
- Date: 2026-12-09
- Amends: [ADR 0040](0040-one-picker-for-every-list.md)

## Context

The filter over the rows of a list (the location menu, the tab menu, the workspaces, the command history, the key hints, the window of checksums, the search of a tree), and the help's search, started with the word `Filter:`; the zoxide window gave its own, `Jump to:` (ADR 0040). The word takes eight cells of the field, nine for zoxide's, and says what the place says already: the field is the first line of the window, in the colors of a text field, with the glyphs of its case and its way at its end, and `/` types in it. Quick search says nothing but `/` either, as vim does, and fzf, which the filters match as, has `>` alone.

## Decision

- **A glyph, not a word, starts the filter**, in every window that has one, the zoxide window and the help's search too: with `ui.icons` a funnel, nf-md-filter_outline, as the outlined icons of the callouts; without, fzf's prompt, `>`. Each is followed by a blank, as the icons of the location menu are, which kitty draws a Nerd Font icon over, and both take two cells, so the field starts in the same place either way (`Glyphs.filter`, `search::Prompt::filter`).
- **Once something is typed, the funnel says that the rows are filtered**: it is filled, nf-md-filter, as VS Code fills the funnel of a filter at work. `>` stays as it is, and neither is bold: the text typed after it says as much.
- **No window gives its own prompt**: zoxide's keywords narrow its directories as a filter does, and take its funnel. `Body.prompt`, and the Fluent messages `picker-filter` and `jump-keywords`, go.

## Consequences

- The field is six cells wider, seven in the zoxide window.
- The prompt has no text to translate; quick search, whose `/` and `?` are messages, still splits a message where it puts what is typed (`search::Prompt::new`).
- Without icons `>` is no marker of the panels, whose kinds are mc's (`/`, `*`, `@`, `~`), and not `/` of quick search, so it tells the filter of a list from both.
