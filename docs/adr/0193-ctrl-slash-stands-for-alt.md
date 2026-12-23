# 0193. Ctrl+/ stands for Alt

- Status: Accepted
- Date: 2026-12-24
- Amends: [ADR 0022](0022-vim-modes.md), [ADR 0093](0093-quick-search-on-the-line-of-the-mode.md)

## Context

On macOS, Option often types a character instead of sending Alt. This puts shortcuts such as Alt+2 for the second tab and Alt+r for Refresh in Find out of reach. mc accepts Esc followed by a key, but Esc in noc acts at once.

Ctrl+] already has two uses in vim: jumping to a tag and expanding an abbreviation. Ctrl+/ can share a byte with Ctrl+_, which in vim's Insert mode toggles reverse insertion only when `allowrevins` is on. It is off by default.

## Decision

- Bind Ctrl+/ once in `global` to `alt`. Add Alt to the next key press, keeping Ctrl and Shift, and handle it exactly as if Alt were held. Esc or Ctrl+[ cancels the whole pending command without acting on its own.
- Repeating Ctrl+/ keeps Alt pending, including when a terminal repeats a held key. Treating the repeat as Ctrl+Alt+/ would send Esc and Ctrl+/ in the command line, discarding the draft.
- Show `Alt` immediately above the F-key bar, including on the command line and in quick search. Wait without a timeout or a pop-up. F1 and Ctrl+k explain that Ctrl+/ needs another key. Enter in the list of key hints cannot run it.
- Without the kitty keyboard protocol, accept Ctrl+7 too. crossterm 0.29 reports the byte `0x1F` sent for Ctrl+/ as Ctrl+7. Ctrl+_ can send the same byte. With the protocol, Ctrl+7 stays separate.

## Consequences

`Ctrl+/ 2` selects the second tab like Alt+2. `Ctrl+x Ctrl+/ 2` selects it in the other panel and gives the keys back ([ADR 0051](0051-ctrl-x-sends-a-command-to-the-other-panel.md)). Plain `/` still starts quick search in a panel.

`Ctrl+/ r` works like Alt+r. In Find it presses **Refresh**. In quick search, where Alt+r is unbound, it acts as Esc then `r`: leave the search and start renaming. The fallback to Esc and the key never applies in a password field, where Esc would close the prompt and send the key to the panels ([ADR 0033](0033-letters-in-dialogs.md)).
