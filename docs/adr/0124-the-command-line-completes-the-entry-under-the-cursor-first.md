# 0124. The command line completes the entry under the cursor first

- Status: Accepted; amended by [ADR 0129](0129-tab-puts-in-the-start-the-matches-share.md): the entry under the cursor goes in with the first move in the list, after the Tab that shows it
- Date: 2026-12-05
- Amends: [ADR 0022](0022-vim-modes.md)

## Context

Tab completes as vim's command line with 'wildmenu' does ([ADR 0022](0022-vim-modes.md)): of several matches, the first in the list's order goes in. On the command line of a file manager the word to complete is mostly a file of the panel's directory, and the one meant is mostly the one under the cursor: `cat`, a space, and Tab put in whatever name came first, and one had to go down the list to the file one was on. mc puts the name under the cursor in with Alt+Enter, Far with Ctrl+Enter; neither completes it.

Completion also left out the names that start with a dot unless a dot was typed, as bash does, even where the panels show them (`ui.show_hidden`, `o h`): a `.zshrc` under the cursor was not even a match.

## Decision

- **On the command line, the entry under the active panel's cursor goes in first** where it is one of several matches: the list keeps its order, its row is the one chosen, and the moves go on from there, round through what was typed. It counts only where the word lists the directory it is in (`Panel::under_cursor`): the panel's directory, as an empty word, `./`, `~/` or its path name it; on `..`, the directory shown, in its parent, as `../` names it ([ADR 0122](0122-dotdot-stands-for-the-directory-shown.md)). A host's `~` is relative to its home directory, where the panels' paths are absolute, so it is made absolute first, once the home directory is known. A command of `$PATH`, which is no file of the panel, never takes it. Elsewhere, and where it is no match, the first goes in, as before.
- **The fields of dialogs keep vim's first match**: what they complete is a target or a directory to go to, rarely the entry under the cursor.
- **Names that start with a dot count where the panels show them**, in every completion, with no dot typed; where `ui.show_hidden` hides them, only after a typed dot, as before.

## Consequences

- `cat`, a space, and Tab put in the file under the cursor, without the list being gone through; Tab again goes on to the next name, as it would from there.
- The first Tab no longer always puts in the first match on the command line, as it does in vim.
- With `ui.show_hidden` on, a Tab after nothing typed offers the dot files too, in the list's order with the others.
