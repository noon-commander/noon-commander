# 0151. A path field says what Tab does

- Status: Accepted
- Date: 2026-12-09
- Amends: [ADR 0032](0032-line-of-the-mode.md)

## Context

In a dialog, Tab goes to the next field or button ([ADR 0022](0022-vim-modes.md)), but in a path field in Insert mode it completes the path, and in the list of completions it puts in the next match ([ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md), [ADR 0129](0129-tab-puts-in-the-start-the-matches-share.md)); in Normal mode the path field goes on with Tab again. Down leaves the path field. Nothing on screen told these apart: the line of the mode said `INSERT · Dialog` in each, so one learned what Tab did only from what it did.

mc's and Far's Tab always goes on, and their completion takes a key of its own, Alt+Tab or Ctrl+Space, which the window manager or the input method takes on Linux and macOS. bash, zsh, fish, and vim's command line complete with Tab, which most expect in a field for a path.

## Decision

- **The keys stay.** Tab completes in a path field in Insert mode, and goes on everywhere else.
- **The line of the mode names the path field and the list of completions** as kinds of their own, by their keys ([ADR 0032](0032-line-of-the-mode.md)): `INSERT · Path field` (context `path_input` in Insert mode, the only mode it has keys of its own in) and `INSERT · Completion list` (context `completion`, from the Tab that opens it on, [ADR 0150](0150-the-list-of-completions-waits-in-a-skeleton.md)). In Normal and Visual mode, and after Ctrl+o, a path field takes the keys of every field of a dialog, Tab going on, and stays `Dialog`, as the other fields do; `window_kind` takes the mode too. The list over the command line names none, as the command line takes the line.
- **A path field says what Tab and Down do**, faint at its right end, `Tab complete · Down next field`, while they do that: in Insert mode, with no list of completions and no key waiting for the next, as after Ctrl+v, while its text, the cursor after it, and a blank leave room. Its keys come from the keymap (`Keymap::key_in`), its words from Fluent (`dialog-path-keys`).

## Consequences

- A look at the field, or at the line of the mode, tells whether Tab completes or goes on.
- A long path hides the keys, as it needs the room.
- Tab still does not reach the check box and the buttons from a path field in Insert mode; Down does, as the keys say.
