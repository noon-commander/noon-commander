# 0101. `t t` goes round the tabs, `t /` lists them

- Status: Accepted
- Date: 2026-11-26
- Amends: [ADR 0051](0051-ctrl-x-sends-a-command-to-the-other-panel.md)

## Context

The group `t` had the keys of the tabs that vim has none for: `t n` and `t c` a new tab and closing one, `t t` the tab menu, as vim's `:tabs` lists them ([ADR 0051](0051-ctrl-x-sends-a-command-to-the-other-panel.md)), and `t w` and `t W` the workspaces. Going round the tabs was only under vim's `g t` and `g T`, and yazi's `] t` and `[ t`, so the group did not hold every key of the tabs.

ranger's `g n` and `g c` made a new tab and closed one beside `t n` and `t c`. They are not vim's: vim's `g n` selects the next match of the search, and vim binds no `g c`, which nvim comments with. The keymap is vim's, in its modes ([ADR 0022](0022-vim-modes.md)), and `t n` and `t c` already do what they did.

## Decision

- **`t t` and `t T` go to the next and the previous tab**, as `g t` and `g T` do, so that the group `t` has every key of the tabs. With a count, `3t t` shows the third tab, as `3g t` does; Ctrl+x `t t` goes round the other panel's. `g t` and `g T` stay the first keys of their actions, which the pull-down menu shows.
- **`t /` opens the tab menu**, and Ctrl+x `t /` the other panel's. The menu opens with its filter taking text, as the lists do ([ADR 0036](0036-lists-open-in-insert-mode.md)), and `/` searches everywhere else.
- **`g n` and `g c` are bound nowhere.** `t n` and `t c` make a new tab and close one.

## Consequences

- `y y` and `o o` keep the rule that a doubled key takes the whole; `t t` no longer does.
- ranger's users lose `g n` and `g c`. yazi makes a new tab with `t t`, which goes to the next one here.
- Typed fast, `t t t t` goes two tabs on, as `g t g t` does.
