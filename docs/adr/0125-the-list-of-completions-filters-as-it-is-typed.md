# 0125. The list of completions filters as it is typed

- Status: Accepted; amended by [ADR 0127](0127-tab-goes-round-a-combo-box-and-ctrl-d-lists-in-place.md): Ctrl+d in the list lists what was typed again, the list staying; by [ADR 0128](0128-the-list-of-completions-matches-as-a-field-that-searches.md): the list matches as a field that searches, and the commands of `$PATH` are listed whole; by [ADR 0129](0129-tab-puts-in-the-start-the-matches-share.md): Tab and Shift+Tab put in the start the matches share and show them with none chosen; by [ADR 0150](0150-the-list-of-completions-waits-in-a-skeleton.md): the list is open from the Tab on, so that edits filter the names of a Tab too and Enter closes the list, and a skeleton stands for its rows while its names are on their way
- Date: 2026-12-05
- Amends: [ADR 0022](0022-vim-modes.md)

## Context

The list of completions takes the keys of vim 9.1's pop-up menu of the command line, 'wildoptions' pum ([ADR 0022](0022-vim-modes.md)): Up and Down choose the matches, and Left and Right go up and down the directories. Any other key closed the list, as vim's 'wildmenu' does: to narrow the matches down, one typed and pressed Tab again, which listed the directory again, through the session of its host on a host. Enter closed the list and confirmed the dialog, or ran the command, and Esc left Insert mode, or closed the command line: a key meant to take a match did what the field was for. No key listed the matches without putting one in, as vim's Ctrl+d does on its command line, and none started from the last, as its Shift+Tab does; Tab went on round the list though one match was left; and the page keys went ten rows, though fewer may show.

## Decision

- **Edits filter the list.** A character typed, a Backspace, a word or the line deleted, or a paste, while the list shows, or is on its way after Ctrl+d or an edit, matches again the names already listed, while the text names the same directory, with no match put in and none chosen; where a `/` names another directory, that one is listed. A command of `$PATH`, listed by its first letters, is listed again where fewer are typed. Nothing matching closes the list; on the command line, so does an edit into another word, as a blank ends vim's completion. A listing that comes after more was typed is filtered by the text then.
- **Enter keeps what is in the field, and Esc puts back what was typed**, as Ctrl+e does, closing the list and staying in the field, in Insert mode: Enter takes the match chosen, as in vim's pop-up menu of Insert mode, or with none chosen what was typed, and Esc closes what is in front. The next Enter confirms the dialog or runs the command, and the next Esc goes to Normal mode or closes the command line.
- **Ctrl+y keeps the first match where none is chosen**, after Ctrl+d or an edit, rather than what was typed. Enter does not: a new name typed in the field of F5, F6, or F7 stays as it is, though a name there starts with it.
- **Tab keeps the only match left** and closes the list; of several, it goes to the next one, as Ctrl+n.
- **Shift+Tab completes from the last match**, as on vim's command line, in a path field and on the command line: one match goes in, as with Tab; of several, the last, which the list shows. The field of a dialog no longer leaves for the one before with it in Insert mode; Up, or Esc and Shift+Tab, do.
- **Ctrl+d lists the matches**, in a path field and on the command line, as on vim's command line, and so does Ctrl+Space, as on Far's command line: the list shows with no match put in and none chosen. The moves go on from what was typed.
- **The page keys go as far as the list shows**: ten rows at most, fewer where the screen has no room for them.

## Consequences

- The list no longer closes as one types; Ctrl+y, Enter, Ctrl+e, Esc, and the cursor's moves close it.
- Confirming a match takes two Enters, as Ctrl+y and Enter did before; confirming what was typed while the list shows, too.
- A list on a host asks it for the names once per directory typed, not once per Tab.
- macOS takes Ctrl+Space to switch the input source where that shortcut is on ([ADR 0051](0051-ctrl-x-sends-a-command-to-the-other-panel.md)); Ctrl+d does the same in every terminal.
