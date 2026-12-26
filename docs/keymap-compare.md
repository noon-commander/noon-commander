# Keyboard shortcuts: Noon Commander vs Midnight Commander vs Far Manager vs yazi vs ranger

Sources:

- noc: the keymap in [keymap/preset.rs](../crates/noc/src/tui/keymap/preset.rs): vim's, in its modes, with mc's F-keys ([ADR 0022](adr/0022-vim-modes.md)). It is the only one: no `ui.keymap` chooses another, and no `noc keymap diff` compares two. [keymap-non-vim.md](keymap-non-vim.md) lists its keys that are not vim's, and why each is there.
- mc: [mc.default.keymap](https://github.com/MidnightCommander/mc/blob/master/misc/mc.default.keymap), the keys mc binds, and [mc.1.in](https://github.com/MidnightCommander/mc/blob/master/doc/man/mc.1.in), which explains them; where the two disagree, or neither says what a key does, the [source](https://github.com/MidnightCommander/mc/tree/master/src).
- Far: [FarEng.hlf.m4](https://github.com/FarGroup/FarManager/blob/master/far/FarEng.hlf.m4); the mouse, which it barely documents, also [filelist.cpp](https://github.com/FarGroup/FarManager/blob/master/far/filelist.cpp), [keybar.cpp](https://github.com/FarGroup/FarManager/blob/master/far/keybar.cpp), [vmenu.cpp](https://github.com/FarGroup/FarManager/blob/master/far/vmenu.cpp), and [dialog.cpp](https://github.com/FarGroup/FarManager/blob/master/far/dialog.cpp).
- yazi: [keymap-default.toml](https://github.com/sxyazi/yazi/blob/main/yazi-config/preset/keymap-default.toml); the mouse, the components in [yazi-plugin/preset/components](https://github.com/sxyazi/yazi/tree/main/yazi-plugin/preset/components).
- ranger: [rc.conf](https://github.com/ranger/ranger/blob/master/ranger/config/rc.conf); the mouse, MOUSE BUTTONS in [ranger.pod](https://github.com/ranger/ranger/blob/master/doc/ranger.pod) and [browsercolumn.py](https://github.com/ranger/ranger/blob/master/ranger/gui/widgets/browsercolumn.py).

The sections follow noc's keymap: one per context and mode, in the order of `preset.rs` and under the context's name in snake case, then the mouse, then what only mc, Far, or yazi has. A section lists the actions that its context binds itself in its mode; keys it does not bind go to the contexts it falls back to in that mode, as its section says. In each table:

- Description: what the keys do; in noc, where noc does it.
- Action: noc's action, as [keymap/action.rs](../crates/noc/src/tui/keymap/action.rs) names it, in snake case; "—" where the section's context binds no action for it in its mode. noc's actions come first, in the order of the keymap, then what mc, Far, yazi, or ranger does there and noc does not. A context with many keys has them in groups, such as Navigation or Files in the panels, which the help and the list of the key hints show under their names; the keymap keeps the actions of a group together, so the rows of a group come together here too.
- noc, mc, far, yazi, ranger: the keys. "—" — not bound, or not documented in the source.

Keys are typed in one of vim's modes. Normal mode takes them as commands: the panels, the lists, the pull-down menu, the viewer, and the help start in it, and keys that nothing binds there do nothing. Insert mode takes characters as text: quick search, the command line of `i`, `!`, and `:`, the field of a rename, and a dialog whose first focus is a text field start in it. Visual mode selects rows of a panel, or text of a field, for the commands that act on them. Alt and a key stand for Esc and the key in Insert and Visual mode, and in the panels in Normal mode, unless something binds that Alt key, as a quick Esc and the key arrive from a terminal. Dialogs and the pull-down menu are the exception, in every mode: there Alt and a letter or a digit act on what it marks in a label, as in Far and mc, and other Alt keys do nothing, on a password field too ([ADR 0033](adr/0033-letters-in-dialogs.md)). Ctrl+c closes or cancels in every mode. Counts, the register named after ", Ctrl+x before a command of the panels, and the character typed after f, t, r, Ctrl+r, or Ctrl+v in text fields come with the action rather than as bindings; the sections say where they apply. mc, Far, and ranger have no modes; yazi has vi's in its input boxes, and a visual mode in its panels.

yazi and ranger show one directory between its parent and a preview, with tabs and no second panel, so the keys of the other panel are "—" for them. Both copy and move in two steps: they yank the entries in one directory and paste them in another. yazi's input boxes and ranger's console take the keys of the text fields and the command line.

Keys are written the same way in every column, whatever notation the source uses:

- Letters are lowercase, after a modifier too (`Ctrl+l`); an uppercase letter is Shift and the letter (`G`, `Alt+H`, `Ctrl+S`).
- Shift is written out only before keys that are not letters (`Shift+F6`, `Shift+Enter`, `Ctrl+Shift+[`); symbols are written as typed (`+`, `*`, `?`).
- Modifiers come in the order `Ctrl+Alt+Shift+`; the keys of a sequence are apart (`Ctrl+x l`, `Esc Esc`, `Z Z`).
- Named keys: Enter, Esc, Tab, Space, Backspace, Delete, Insert, Home, End, PgUp, PgDn, Up, Down, Left, Right, F1…F24, Numpad+, Numpad-, Numpad\*, Numpad5; A1 and C1 are mc's names for the keys at the upper and the lower left of the numpad. The mouse: Click, Double click, Right click, Middle click, Wheel, Drag.
- mc reads Shift+F1…Shift+F10 as F11…F20, so its column writes them as Shift+F1…Shift+F10. It waits a second after Esc for a key that may follow; Esc Esc does not wait. noc binds no F11…F20 in their place: crossterm 0.29, which reads the keys, takes the codes of F15…F20 for other F-keys, so that the Linux console's Shift+F9 would arrive as F16.
- noc binds Ctrl+[ wherever it binds Esc, Ctrl+m wherever it binds Enter, and Ctrl+i wherever it binds Tab: terminals send them as Esc, Enter, and Tab, but tell them apart where they speak the kitty keyboard protocol. The noc column lists the keys of such a terminal. In the panels, Tab and Ctrl+i do different things there: Tab goes to the other panel, as in mc, and Ctrl+i forward through the jump list, as in vim. Without the protocol Tab is Ctrl+i, so Tab does what Ctrl+i does, and nothing where Ctrl+i does nothing.

Status, of noc as a whole:

- ✅ settled: the keymap binds the action, with the keys it will keep.
- ⏳ not settled yet: noc does not have it yet, or its keys may still change. Since the move to vim's modes (ADR 0022), ⏳ also marks the rows whose noc keys changed, and the actions that came with the modes, until they are reviewed.
- 🚫 not needed: noc will not have it.

## Everywhere (`global`, every mode)

Keys that do the same wherever they are pressed, in every mode: in the panels, the dialogs, the menus, the windows, the viewer, and on the command line. Every other context falls back to this one last, after its own fallbacks, so a context that binds the same key itself takes it first. The output of commands is the exception: noc draws nothing there. In Insert mode characters are text, so g < and " work only where keys are commands; Ctrl+k and Ctrl+l work in every mode, in every terminal. " names a register for the next command, as in vim, wherever keys are commands, so that the name never runs as a command; only text fields keep text in registers. Ctrl+k lists the keys that can be typed now, after those typed before it, whether the hints show or not: every key sequence whole, which what is typed filters, Enter runs the command under the cursor with the count, the register, and Ctrl+x typed before, and Esc goes to the rows, where Esc again closes it ([ADR 0092](adr/0092-ctrl-k-lists-the-keys-at-once.md)). Ctrl+k is free in all of noc's modes and is no prefix of tmux or screen; vim's digraphs of Ctrl+k in Insert mode noc does not have. yazi and ranger show the keys that can follow on their own, once the first key of a sequence is pressed; yazi binds its help in every window, and F1 in mc and Far opens the help of the window in front. g <, vim's key for the output of the last command, shows the output of commands over whatever is in front, which is there again afterwards; mc and Far hide or show the panels with Ctrl+o in the panels and on their command line, and mc in its viewer and editor too. noc's Ctrl+o is vim's, which goes back through the jump list. Ctrl+l redraws the screen under whatever is in front, which stays as it was, quick search too, as mc's Ctrl+l does in its panels, dialogs, viewer, and editor. Ctrl+\\ views the log of this run in every mode, from its end, in front of the windows and dialogs, which are there again once it closes, as ranger's W shows its log; a dialog that comes in front later, such as a prompt of ssh while no other dialog waits, stands in front of it. Without the kitty keyboard protocol it arrives as Ctrl+4, which is bound too.

Ctrl+/ adds Alt to the next key, keeping Ctrl and Shift. In a panel, `Ctrl+/ 2` selects the second tab as Alt+2 does, and `Ctrl+x Ctrl+/ 2` selects the other panel's second tab. In Find, `Ctrl+/ r` presses Refresh as Alt+r does. Repeating Ctrl+/ keeps Alt pending. Esc or Ctrl+[ cancels the pending command. Without the kitty keyboard protocol, Ctrl+7 also works for Ctrl+/; Ctrl+_ may send the same byte ([ADR 0193](adr/0193-ctrl-slash-stands-for-alt.md)).

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| The keys that can be typed now, over whatever is in front, and what they do, in a list to filter and run from | `key_hints` | ⏳ | Ctrl+k | — | — | — | — |
| Add Alt to the next key | `alt` | ✅ | Ctrl+/ | Esc, then the key | — | — | — |
| The register for the next command: a … z, which text fields share, and A … Z to append to it | `register` | ⏳ | " | — | — | — | — |
| The output of commands, in place of the panels and what is in front of them (mc, Far: hide or show the panels) | `user_screen` | ⏳ | g < | Ctrl+o | Ctrl+o | — | — |
| Redraw the screen | `redraw` | ✅ | Ctrl+l | Ctrl+l | — | — | Ctrl+l |
| The log of this run, from its end, in front of the windows and dialogs (ranger: its log of messages, in the panels) | `view_log` | ⏳ | Ctrl+\\<br>Ctrl+4 | — | — | — | W |
| Help: the keys of what is in front, and what they do | — | ⏳ | — | F1 | F1 | \~<br>F1 | — |

## Panels (`panel`, Normal mode)

A panel that lists a directory, in Normal mode, where it starts. It falls back to `global`; keys that neither binds do nothing. Alt and a key, any key but Esc, stand for Esc and the key here, unless something binds that Alt key, as a quick Esc and the key arrive from a terminal. mc and Far have a command line under the panels that takes what is typed; noc opens one with `i`, `!`, and `:`, yazi asks for a shell command in an input box, and ranger opens its console with `:`. mc's +, -, \\, and \*, on the numpad too, mark and unmark only while its command line is empty; with Alt, they always do. noc keeps them under g, as g +, g -, and g \*, and binds neither +, -, and \*, which are vim's motions and search. mc's Shift+Up and Shift+Down mark, as in Far, the one exception to vim's keys, so that `K` can show what is under the cursor, as vim's does: the whole name, on the status lines. As vim scrolls lines that do not wrap, the z keys scroll the names, not their icons, and the status line with them, each no further than its end: `«` marks a name that goes on to the left, and `»` one cut short.

noc groups keys under a first key: vim's g, q, and Ctrl+w, and its own t for the tabs and the workspaces, o for the sort order, as ranger's sort keys, and the hidden names, and f for the file operations. With key hints on, pressing f shows the file commands together. For example, f y copies the marked entries or the one under the cursor, as do F5 and vim's keys to yank lines, Y and y y. To copy just the entry under the cursor beside it, use y p, f p, or Shift+F5, as vim's y y p puts a copy of a line under it. f c compares the entries under both cursors. Two sequences stay unbound: f d is reserved for the trash and f a for creating a file ([ADR 0187](adr/0187-file-commands-under-f.md)).

For links and jobs, f keeps the letters of mc's Ctrl+x: s, v, and l make links, S changes what a symlink holds, as mc's Ctrl+x Ctrl+s does, and j lists the jobs. Like g s, f t takes the cursor to the target of a symlink. f # calculates checksums. f / searches the files below for text, as / searches names in the panel, and f f finds files by name, as telescope's `<leader>ff` does.

`f E` opens **File → Attributes…** for the marked entries or the one under the cursor in a local panel. **Selection** (Alt+e) opens first and edits only those entries. **Recursive** (Alt+r) includes their contents. Switch tabs with `g t` and `g T` in Normal mode, Ctrl+PgDn and Ctrl+PgUp even while typing, or a click. The tabs keep separate edits, including **Follow symlinks**. **OK** applies only the tab shown.

Both tabs edit permissions, owner and group for block devices (`b`), character devices (`c`), Unix domain sockets (`s`) and FIFOs (`p`). **Selection** shows the type before the permissions, or `*` for mixed types. On **Recursive**, **Files** covers these entries and regular files throughout the tree. On macOS a replacement at a special file's name between verification and writing can receive the change ([ADR 0194](adr/0194-edit-local-permissions.md)).

Alt+w focuses **Owner (UID)** and Alt+p **Group (GID)**. On **Selection**, each empty field shows the current value in dim text: the name and number when known, the number alone otherwise, or `mixed` if that value varies. Leave either field empty to keep each entry's own value. Enter a name or an ungrouped decimal ID from `0` through `4294967294`. Digits alone always mean an ID. **OK** looks up names in the background. Invalid IDs and unknown names show an inline error and leave the dialog open without starting a job.

On **Recursive**, both ownership fields show `keep`. Changes to them apply to the entire tree, including the selected roots. Alt+i focuses the **Files** permission table and Alt+d **Directories**. The walk starts only after **OK**. Each permission starts at `[±]`: leave this bit alone on every object. Press Space to set, clear and then leave it alone again. Alt+m toggles **One file system**, checked by default. Clear it to include mount points on other devices and their contents.

Alt+1 … Alt+9 toggle the ordinary permissions in row order in the active table. Alt+u, Alt+g and Alt+s toggle setuid, setgid and Sticky; Alt+c focuses **Octal**. Ownership changes run first and may clear setuid or setgid. Three octal digits leave the resulting special bits alone; four set those too.

**Follow symlinks** (Alt+f) starts unchecked on each tab. With the box clear, ownership changes apply to the links themselves, including broken and nested links. A link's own permissions are read-only, so changing permissions alone skips links. Checking the box directs changes only to the targets. It reads the targets of explicitly selected links and keeps your edits. Permission controls and **OK** stay disabled during the read.

On **Recursive**, selecting a directory also enables **Follow symlinks**. Check it to follow links inside directories after **OK**. A warning above the tables reminds you that these links can lead outside the selection. **One file system** limits the walk to each root's device, so a link to a sibling directory on the same device still works. When following links, the walk skips broken links and cycles.

Ctrl+w switches the panels, as it switches vim's windows: Ctrl+w h and Ctrl+w l go to the left and the right one. Keys act on the active panel; Ctrl+x runs the next one in the other panel, then gives the keys back, as vim's Ctrl+o in Insert mode runs one command of Normal mode: g l opens the location menu of the active panel, as Far's Alt+F1 and Alt+F2 that of a side, and Ctrl+x g l that of the other. Ctrl+x comes with the command, as a register does, and takes any, as if the other panel were active: Ctrl+x j moves its cursor, and Ctrl+x F5 copies from it to this one, the rows it selects if it kept Visual mode. The keys come back once the command ends, at once or when its window closes. Its count goes after it, as Ctrl+x 2g t. Esc gives it up, and so does Ctrl+x again; after it, mc's Ctrl+x letters do what they do in the other panel. / searches down and ? up, as in vim and yazi; n and N repeat the last quick search, the way it went and the other way, as in vim, yazi, and ranger; Shift+F7, mc's and Far's key to search again, repeats it forward too. Of mc's keys, only the F-keys stay; they work in Visual mode and in quick search too, as their sections say.

A count goes before a motion, a mark, n, or N, and repeats it: 3j goes three rows down. Before G or g g, it goes to the row of that number, 5G to the fifth; before g t, to the tab of that number, 2g t to the second, as Alt+2 does; Alt+0 goes to the last. Each tab keeps a jump list, as vim's windows do: changing the directory, G, g g, n, N, and a quick search that finds a match put where it was in the list, even when they stay on the row, as in vim, but a directory that cannot be read does not. Ctrl+o goes back through it, and Ctrl+i forward again; without the kitty keyboard protocol, Tab too, which such terminals send as Ctrl+i, and which goes to the other panel where they tell them apart. A count goes that many jumps, and one past the end of the list goes nowhere, as in vim. The rows scroll as vim's window does, with five rows kept above and below the cursor, as vim's defaults.vim sets 'scrolloff': Ctrl+d and Ctrl+u scroll half a page and move the cursor as far, and Ctrl+f and Ctrl+b scroll a page less two rows, with a count that many pages at once, and put the cursor at its top or bottom, where mc's and Far's page keys move the cursor a page. Unlike vim's, Ctrl+f stops with the last row at the bottom and then goes to it, as mc's PgDn. n and N say when they go round past the last row or the first, or find nothing, and n with no search before says so, on the line of the mode until the next key, as vim's messages. v and V start Visual mode, which selects rows from there to the cursor, as the next section says: the commands of files act on the rows it selects, which become the marks.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| One row up | `up` | ✅ | k<br>Up<br>Ctrl+p | Up<br>Ctrl+p | — | k<br>Up | Up<br>k |
| One row down | `down` | ⏳ | j<br>Down<br>Ctrl+n<br>Ctrl+j | Down<br>Ctrl+n | — | j<br>Down | Down<br>j |
| One page up | `page_up` | ✅ | Ctrl+b<br>PgUp | PgUp<br>Alt+v | — | Ctrl+b<br>PgUp | PgUp<br>Ctrl+b |
| One page down | `page_down` | ✅ | Ctrl+f<br>PgDn | PgDn<br>Ctrl+v | — | Ctrl+f<br>PgDn | PgDn<br>Ctrl+f |
| Half a page up | `half_page_up` | ✅ | Ctrl+u | — | — | Ctrl+u<br>Shift+PgUp | K<br>Ctrl+u |
| Half a page down | `half_page_down` | ✅ | Ctrl+d | — | — | Ctrl+d<br>Shift+PgDn | J<br>Ctrl+d |
| First row; after a count, the row of that number | `home` | ✅ | g g<br>Home | Home<br>A1<br>Alt+< | — | g g<br>Home | Home<br>g g |
| Last row; after a count, the row of that number | `end` | ✅ | G<br>End | End<br>C1<br>Alt+> | — | G<br>End | End<br>G |
| Open the directory under the cursor; nothing on a file, which the others open | `enter` | ✅ | l<br>Right<br>Enter<br>Ctrl+m | Enter<br>Ctrl+PgDn | Enter<br>Ctrl+PgDn | l<br>Right<br>o<br>Enter | Right<br>Enter<br>l |
| Parent directory; nothing in / | `parent` | ✅ | h<br>Left<br>Backspace<br>Ctrl+h | Ctrl+PgUp | Ctrl+PgUp | h<br>Left | Left<br>h |
| Back through the jump list, as vim's Ctrl+o: to the directory before, or to the row before G, g g, n, N, or a search (mc, yazi, ranger: the directory before in the history) | `jump_back` | ⏳ | Ctrl+o | Alt+y | — | H | H |
| Forward again through the jump list, as vim's Ctrl+i (mc, yazi, ranger: the next directory in the history) | `jump_forward` | ⏳ | Ctrl+i | Alt+u | — | L | L |
| Read the directory again | `reload` | ✅ | R | Ctrl+r | Ctrl+r | — | R |
| Stop loading or connecting | `cancel` | ✅ | Esc<br>Ctrl+[<br>Ctrl+c | — | — | — | Ctrl+c |
| The other panel | `switch_panel` | ⏳ | Ctrl+w w<br>Ctrl+w Ctrl+w<br>Ctrl+w p<br>Tab | Tab<br>Ctrl+i | Tab | — | — |
| The left panel, wherever the panels were swapped | `focus_left` | ⏳ | Ctrl+w h | — | — | — | — |
| The right panel, wherever the panels were swapped | `focus_right` | ⏳ | Ctrl+w l | — | — | — | — |
| Swap the panels | `swap_panels` | ✅ | Ctrl+w x<br>Ctrl+w r | Ctrl+u | Ctrl+u | — | — |
| Open the directory under the cursor in the other panel | `other_panel_open` | ✅ | Ctrl+w f | Alt+o | — | — | — |
| Show this directory in the other panel | `other_panel_sync` | ✅ | Ctrl+w v | Alt+i | — | — | — |
| Before a command: run it in the other panel, then come back here | `other_panel` | ⏳ | Ctrl+x | — | — | — | — |
| A new tab in this panel, on the same directory | `new_tab` | ✅ | t n | — | — | t t | Ctrl+n<br>g n |
| Close this tab; the last one stays | `close_tab` | ✅ | t c | — | — | — | Ctrl+w<br>g c |
| The next tab in this panel; after a count, the tab of that number | `next_tab` | ⏳ | g t<br>t t<br>] t | — | — | ] | Tab<br>Alt+Right<br>g t |
| The previous tab in this panel | `prev_tab` | ⏳ | g T<br>t T<br>[ t | — | — | [ | Shift+Tab<br>Alt+Left<br>g T |
| The tab of that number in this panel; nothing past the last (ranger: a new one) | `go_to_tab` | ⏳ | Alt+1 … Alt+9 | — | — | 1…9 | Alt+1…9 |
| The last tab in this panel, as vim's `:tablast` | `last_tab` | ⏳ | Alt+0 | — | — | — | — |
| The tabs of this panel, in a menu, to choose one; the keys stay with the active panel | `tab_list` | ⏳ | t / | — | — | — | — |
| The saved workspaces: restore, rename, or delete one | `workspaces` | ✅ | t w | — | — | — | — |
| Save the tabs of both panels as a workspace | `save_workspace` | ✅ | t W | — | — | — | — |
| The settings, as Tools → Configuration… (mc, Far: only through the menu) | `configuration` | ⏳ | o o | — | — | — | — |
| Show or hide names that start with a dot | `toggle_hidden` | ✅ | o h | Alt+. | Ctrl+h | . | z h<br>Ctrl+h<br>Backspace |
| Sort by name; again: reverse | `sort_by_name` | ✅ | o n | — | Ctrl+F3 | , a<br>, A (reverse) | o b<br>o B (reverse) |
| Sort by extension; again: reverse | `sort_by_extension` | ✅ | o e | — | Ctrl+F4 | , e<br>, E (reverse) | o e<br>o E (reverse) |
| Sort by modification time; again: reverse | `sort_by_time` | ✅ | o m | — | Ctrl+F5 | , m<br>, M (reverse) | o m<br>o M (reverse) |
| Sort by size; again: reverse | `sort_by_size` | ✅ | o s | — | Ctrl+F6 | , s<br>, S (reverse) | o s<br>o S (reverse) |
| Visual mode: select rows from here to the cursor, for the commands of files (yazi, ranger: mark the rows the cursor moves over) | `visual_mode` | ⏳ | v | — | — | v | — |
| Visual mode by lines, as vim's V: the same rows, the mode line says VISUAL LINE | `visual_line_mode` | ⏳ | V | — | — | — | V |
| Select again the rows selected last | `reselect` | ⏳ | g v | — | — | — | — |
| Mark or unmark, then the next row | `mark` | ⏳ | Space<br>Shift+Down | Insert<br>Ctrl+t<br>Shift+Down | Insert<br>Shift+Down | Space | Space |
| Mark or unmark, then the row above | `mark_up` | ⏳ | Shift+Up | Shift+Up | Shift+Up | — | — |
| Mark the names that match a pattern | `select` | ⏳ | g + | +<br>Numpad+<br>Alt++ | Numpad+ | — | — |
| Unmark the names that match a pattern | `unselect` | ⏳ | g - | -<br>\\<br>Numpad-<br>Alt+- | Numpad- | — | — |
| Invert the marks on files; directories stay as they are | `invert_marks` | ⏳ | g \* | \*<br>Numpad\*<br>Alt+\* | Numpad* | — | — |
| The names a column left, as vim's zh; with a count, that many | `scroll_left` | ⏳ | z h<br>z Left | — | Alt+Left | — | — |
| The names a column right, as vim's zl, until the end of the longest name on screen is at the right edge; with a count, that many | `scroll_right` | ⏳ | z l<br>z Right | — | Alt+Right | — | — |
| The names half their column left, as vim's zH | `scroll_half_left` | ⏳ | z H | — | — | — | — |
| The names half their column right, as vim's zL | `scroll_half_right` | ⏳ | z L | — | — | — | — |
| The names from their start, as vim's zs | `scroll_start` | ⏳ | z s | — | Alt+Home | — | — |
| The end of the name under the cursor at the right edge, as vim's ze | `scroll_end` | ⏳ | z e | — | Alt+End | — | — |
| Show the whole name under the cursor on two rows of the status lines, until asked again or Esc (mc and Far: the mini status line, cut) | `show_full` | ⏳ | K | — | — | — | — |
| Where the panel is, as vim's Ctrl+g, on the line of the mode: its directory, the row under the cursor of the rows, and how far down, as the viewer's title writes them; after a count, the whole path, without \~ | `panel_info` | ⏳ | Ctrl+g | — | — | — | — |
| Start quick search | `quick_search` | ✅ | / | Ctrl+s<br>Alt+s | Alt+characters<br>Alt+Shift+characters | / | f |
| Start quick search up the rows, as vim's ?; n then goes up too, and N down | `quick_search_back` | ⏳ | ? | — | — | ? | — |
| The next name that matches the last quick search | `next_match` | ✅ | n<br>Shift+F7 | — | — | n | n |
| The previous name that matches the last quick search | `prev_match` | ✅ | N | — | — | N | N |
| Search the files below for text, or list them, in a window | `find_file` | ⏳ | f / | Alt+? | Alt+F7 | S | — |
| Find the files and directories below by name, in the same window | `find_names` | ⏳ | f f | Alt+? | Alt+F7 | s | — |
| Open the command line for a shell command | `shell` | ✅ | i<br>! | Typing | Typing | ; (in the background)<br>: | !<br>s |
| Open the command line for a command of noc | `command` | ✅ | : | — | — | — | :<br>; |
| The command history | `command_history` | ✅ | q : | Alt+h | Alt+F8 | — | — |
| Jump to a directory that zoxide ranks | `jump` | ✅ | g z | — | — | Z | — |
| Go to a directory: type its path | `go_to_dir` | ✅ | g d | Alt+c | — | g Space | c d |
| Change the location of this panel: its home, volumes, and hosts, in a menu; the keys stay with the active panel (Far: of the left or the right panel) | `location_menu` | ⏳ | g l | — | Alt+F1 (left panel)<br>Alt+F2 (right panel) | — | — |
| To the directory of where the symlink under the cursor leads, its symlinks resolved, with the cursor on it (yazi: where its text leads) | `follow_symlink` | ⏳ | g s<br>f t | — | — | g f | g L |
| View the file under the cursor | `view` | ✅ | g f<br>f g<br>F3 | F3 | F3<br>Numpad5<br>Ctrl+Shift+F3 (always internal) | — | i<br>F3 |
| Edit the file under the cursor in the editor, after a question for one that looks binary or is large (mc: asks for a large one in its own editor) | `edit` | ✅ | e<br>f e<br>F4 | F4 | F4<br>Ctrl+Shift+F4 (always internal) | — | F4<br>E |
| Open the marked entries, or the one under the cursor, with the programs of the desktop (`open`, `xdg-open`), as vim's gx; local ones only (Far: in a window of its own; yazi, ranger: through their openers) | `system_open` | ✅ | g x<br>f o | — | Shift+Enter | o<br>Enter | l<br>Right<br>Enter |
| Copy the marked entries, or the one under the cursor | `copy` | ✅ | Y<br>y y<br>f y<br>F5 | F5 | F5 | y, then p | y y, then p p<br>F5, then p p |
| Copy the entry under the cursor, not the marked ones: the dialog opens with its name, so that the copy goes beside it under a new one | `duplicate` | ⏳ | y p<br>f p<br>Shift+F5 | Shift+F5 | Shift+F5 | — | — |
| Move or rename the marked entries, or the one under the cursor | `move` | ✅ | x<br>f x<br>F6 | F6 | F6 | x, then p | d d, then p p<br>F6, then p p |
| Rename the entry under the cursor in its row | `rename` | ✅ | r<br>f r<br>Shift+F6 | Shift+F6 | Shift+F6 | r | F2 (before the extension)<br>c w (a new name)<br>a (before the extension)<br>A (at the end)<br>I (at the start) |
| Make a directory | `mkdir` | ✅ | A<br>f A<br>F7 | F7 | F7 | a (a name that ends in /) | F7 |
| Delete the marked entries, or the one under the cursor | `delete` | ✅ | d D<br>f D<br>F8 | F8 | F8 | D | F8<br>d D |
| Symlinks to the marked entries, or the one under the cursor, by their absolute paths, in the dialog of F5 (Far: a dialog for every kind of link; yazi, ranger: to the entries yanked, then here) | `symlink` | ⏳ | f s | Ctrl+x s | Alt+F6 | - | p l |
| Symlinks to the marked entries, or the one under the cursor, by their paths from where the links go | `relative_symlink` | ⏳ | f v | Ctrl+x v | — | _ | p L |
| Hard links to the marked entries, or the one under the cursor | `hard_link` | ⏳ | f l | Ctrl+x l | — | Ctrl+- | p h l |
| Change what the symlink under the cursor points to | `edit_symlink` | ⏳ | f S | Ctrl+x Ctrl+s | — | — | — |
| Edit permissions, owner and group for the marked entries or the one under the cursor; local only | `attributes` | ✅ | f E | Ctrl+x c (chmod)<br>Ctrl+x o (chown) | Ctrl+a<br>F4 (on a directory) | — | = (chmod) |
| Checksums of the marked files, or the one under the cursor | `checksum` | ✅ | f # | — | — | — | — |
| Compare the files or directories under both cursors in the viewer. Follow a selected symlink, but compare the stored paths of links inside directories (mc: Ctrl+x d marks the files that differ between the directories of both panels, and Ctrl+x Ctrl+d compares two files side by side) | `diff` | ⏳ | f c | Ctrl+x d<br>Ctrl+x Ctrl+d | — | — | — |
| The running jobs: bring one to the front, or abort it | `jobs` | ✅ | f j | Ctrl+x j | — | w | w |
| The pull-down menu (Menu on the F-key bar) | `pull_down` | ✅ | g m<br>F9 | F9 | F9 | — | — |
| The pull-down menu, on the command that ran from it last | `pull_down_last` | ✅ | g M<br>Shift+F9 | Shift+F9 | Shift+F10 | — | — |
| Help | `help` | ✅ | g ?<br>F1 | F1 | F1 | \~<br>F1 | ?<br>F1 |
| Quit | `quit` | ✅ | Z Z<br>F10 | F10 | F10 | q | Q<br>F10 |
| F1…F10 on terminals without function keys | — | 🚫 | — | Esc, then 1…9, 0 | — | — | — |
| Enter the archive under the cursor as a directory | — | ⏳ | — | Ctrl+PgDn | Ctrl+PgDn<br>Ctrl+Shift+PgDn (always as archive) | — | — |
| Run as administrator | — | ⏳ | — | — | Ctrl+Alt+Enter | — | — |
| Open the marked files, or the one under the cursor, with a program chosen from a list | — | ⏳ | — | — | — | O<br>Shift+Enter | r |
| User menu | — | ⏳ | — | F2 | F2 | — | — |
| View without preprocessing | — | ⏳ | — | Shift+F3 | — | — | — |
| Alternative (external/internal) viewer | — | ⏳ | — | — | Alt+F3 | — | — |
| Filtered view (command output) | — | ⏳ | — | Alt+! | — | — | # |
| Alternative (external/internal) editor | — | ⏳ | — | — | Alt+F4 | — | — |
| Edit new file | — | ⏳ | — | Shift+F4 | Shift+F4 | — | — |
| Make an empty file | — | ⏳ | — | — | — | a | Insert |
| Make several files at once | — | ⏳ | — | — | — | A | — |
| Paste, replacing the files of the same names | — | ⏳ | — | — | — | P | p o |
| Paste after the jobs already queued, not before them | — | ⏳ | — | — | — | — | p P<br>p O (replacing) |
| Paste to a directory typed on the console | — | ⏳ | — | — | — | — | p d |
| Paste to a bookmarked directory | — | ⏳ | — | — | — | — | p \`, then the key<br>p ', then the key |
| Forget the entries yanked for copying or moving | — | ⏳ | — | — | — | Y<br>X | u y<br>u d |
| Add the marked entries to those yanked for copying / take them out / switch them | — | ⏳ | — | — | — | — | y a / y r / y t |
| Add the marked entries to those yanked for moving / take them out / switch them | — | ⏳ | — | — | — | — | d a / d r / d t |
| Yank for copying the rows from the cursor to the first or the last, or to the row below or above | — | ⏳ | — | — | — | — | y g g<br>y G<br>y j<br>y k |
| Yank for moving the rows from the cursor to the first or the last, or to the row below or above | — | ⏳ | — | — | — | — | d g g<br>d G<br>d j<br>d k |
| Delete only the file under cursor | — | ⏳ | — | Shift+F8 | Shift+F8 | — | — |
| Delete bypassing Recycle Bin | — | ⏳ | — | — | Shift+Delete | — | — |
| Wipe | — | ⏳ | — | — | Alt+Delete | — | — |
| Move the marked entries, or the one under the cursor, to the trash | — | ⏳ | — | — | F8 (with Delete to Recycle Bin on) | d | d T |
| Quit without changing to last directory (shell wrapper) | — | ⏳ | — | Shift+F10 | — | Q | — |
| Close this tab; the last one: quit | — | ⏳ | — | — | — | Ctrl+c | q<br>Z Z<br>Z Q |
| Plugin commands | — | ⏳ | — | — | F11 | — | — |
| Plugin configuration | — | ⏳ | — | — | Alt+Shift+F9 | — | — |
| Save setup (noc: the Configuration dialog saves each change) | — | 🚫 | — | — | Shift+F9 | — | — |
| Print files | — | ⏳ | — | — | Alt+F5 | — | — |
| Hard links to the files of a tree, in a copy of its directories | — | ⏳ | — | — | — | — | p h t |
| Stop finding files | — | ⏳ | — | — | — | Ctrl+s | — |
| Jump to a file or directory found with fzf | — | ⏳ | — | — | — | z | — |
| Find folder | — | ⏳ | — | — | Alt+F10 | — | — |
| Add or remove a permission (chmod) | — | ⏳ | — | — | — | — | + or -, then u, g, o, a, or none, then r, w, x, X, s, or t |
| File system attributes (chattr) | — | ⏳ | — | Ctrl+x e | — | — | — |
| Apply command to selected files | — | ⏳ | — | — | Ctrl+g | — | @ |
| Describe selected files | — | ⏳ | — | — | Ctrl+z | — | — |
| Add files to archive | — | ⏳ | — | — | Shift+F1 | — | — |
| Extract files from archive | — | ⏳ | — | — | Shift+F2 | — | — |
| Archive commands | — | ⏳ | — | — | Shift+F3 | — | — |
| Temporarily show user screen (while held) | — | ⏳ | — | — | Ctrl+Alt+Shift | — | — |
| A shell in the terminal; leaving it comes back | — | ⏳ | — | — | — | — | S |
| Suspend, back to the shell that started it | — | ⏳ | — | Ctrl+z | — | Ctrl+z | — |
| External panelize | — | ⏳ | — | Ctrl+x ! | — | — | — |
| Add current directory to hotlist / folder shortcut | — | ⏳ | — | Ctrl+x h | Ctrl+Shift+0…9 | — | m, then a key |
| Go to directory from hotlist / folder shortcut | — | ⏳ | — | Ctrl+\ (list) | RightCtrl+0…9 | — | \`, then the key<br>', then the key |
| Remove a bookmark | — | ⏳ | — | — | — | — | u m, then the key |
| Change panel charset | — | ⏳ | — | Alt+e | — | — | — |
| Toggle panel split (vertical/horizontal) | — | ⏳ | — | Alt+, | — | — | — |
| Miller columns, or the tabs side by side | — | ⏳ | — | — | — | — | \~ |
| Change window size | — | ⏳ | — | — | Alt+F9 | — | — |
| Task list | — | ⏳ | — | — | Ctrl+w | — | — |
| Screen grabber | — | ⏳ | — | — | Alt+Insert | — | — |
| Record keyboard macro | — | ⏳ | — | — | Ctrl+.<br>Ctrl+Shift+. (special mode) | — | — |
| Next screen | — | ⏳ | — | Alt+} | Ctrl+Tab | — | — |
| Previous screen | — | ⏳ | — | Alt+{ | Ctrl+Shift+Tab | — | — |
| Screen list | — | ⏳ | — | Alt+\` | F12 | — | — |
| Bring back the tab closed last | — | ⏳ | — | — | — | — | u q |
| Rename this tab | — | ⏳ | — | — | — | t r | — |
| Move this tab left / right | — | ⏳ | — | — | — | { / } | Alt+l / Alt+r |
| Directory history (list) | — | ⏳ | — | Alt+H | Alt+F12 | — | — |
| View and edit history | — | ⏳ | — | Alt+E | Alt+F11 | — | — |
| Info panel | — | ⏳ | — | Ctrl+x i (on other panel) | Ctrl+l | Tab | — |
| Quick view panel | — | ⏳ | — | Ctrl+x q (on other panel) | Ctrl+q | — | z p |
| Scroll the preview up / down | — | ⏳ | — | — | — | K / J | Alt+k / Alt+j |
| Preview directories or not | — | ⏳ | — | — | — | — | z P |
| Shrink the preview when there is nothing to preview, or not | — | ⏳ | — | — | — | — | z c |
| Preview images or not | — | ⏳ | — | — | — | — | z i |
| Preview with the preview script or not | — | ⏳ | — | — | — | — | z v |
| Folder tree | — | ⏳ | — | — | Ctrl+t | — | — |
| Hide/show inactive panel | — | ⏳ | — | — | Ctrl+p | — | — |
| Hide/show left panel | — | ⏳ | — | — | Ctrl+F1 | — | — |
| Hide/show right panel | — | ⏳ | — | — | Ctrl+F2 | — | — |
| Change panels height | — | ⏳ | — | — | Ctrl+Up<br>Ctrl+Down | — | — |
| Change current panel height | — | ⏳ | — | — | Ctrl+Shift+Up<br>Ctrl+Shift+Down | — | — |
| Change panels width (with empty command line) | — | ⏳ | — | Alt+Shift+Left<br>Alt+Shift+Right | Ctrl+Left<br>Ctrl+Right | — | — |
| Restore default panels width | — | ⏳ | — | Alt+= | Ctrl+Numpad5 | — | — |
| Restore default panels height | — | ⏳ | — | — | Ctrl+Alt+Numpad5 | — | — |
| Hide/show functional key bar | — | ⏳ | — | — | Ctrl+b | — | — |
| The mouse on or off | — | ⏳ | — | — | — | — | z m |
| Flush the input after each key or not | — | ⏳ | — | — | — | — | z I |
| Sizes in bytes / with K/M/G/T suffixes | — | ⏳ | — | — | Ctrl+S | — | — |
| Sizes of the marked directories, or the one under the cursor | — | ⏳ | — | Ctrl+Space | F3 (on a directory) | — | d c |
| Keep the sizes of directories up to date or not | — | ⏳ | — | — | — | — | z u |
| Disk usage of the directories here, in the pager | — | ⏳ | — | — | — | — | d u<br>d U (largest first) |
| Next listing format | — | ⏳ | — | Alt+t | — | — | — |
| Line mode: what the rows show beside the names | — | ⏳ | — | — | — | m s (size)<br>m p (permissions)<br>m b (btime)<br>m m (mtime)<br>m o (owner)<br>m n (none) | M f (filename)<br>M i (fileinfo)<br>M m (mtime)<br>M h (humanreadablemtime)<br>M p (permissions)<br>M s (sizemtime)<br>M H (sizehumanreadablemtime)<br>M t (metatitle) |
| Brief view mode | — | ⏳ | — | — | LeftCtrl+1 | — | — |
| Medium view mode | — | ⏳ | — | — | LeftCtrl+2 | — | — |
| Full view mode | — | ⏳ | — | — | LeftCtrl+3 | — | — |
| Wide view mode | — | ⏳ | — | — | LeftCtrl+4 | — | — |
| Detailed view mode | — | ⏳ | — | — | LeftCtrl+5 | — | — |
| Long descriptions view mode | — | ⏳ | — | — | LeftCtrl+7 | — | — |
| File owners view mode | — | ⏳ | — | — | LeftCtrl+8 | — | — |
| File links view mode | — | ⏳ | — | — | LeftCtrl+9 | — | — |
| Alternative full view mode | — | ⏳ | — | — | LeftCtrl+0 | — | — |
| Long/short names | — | ⏳ | — | — | Ctrl+n | — | — |
| Scroll long names | — | ⏳ | — | Alt+(<br>Alt+) | Alt+Left<br>Alt+Right<br>Alt+Home<br>Alt+End | — | — |
| Go to root directory | — | ⏳ | — | — | Ctrl+\ | — | g r<br>g / |
| Go to the home directory | — | ⏳ | — | — | — | g h | g h |
| Go to a directory that the keymap names | — | ⏳ | — | — | — | g c (\~/.config)<br>g d (\~/Downloads)<br>g t (the trash) | g e (/etc)<br>g u (/usr)<br>g d (/dev)<br>g o (/opt)<br>g v (/var)<br>g m (/media)<br>g i (/run/media/$USER)<br>g M (/mnt)<br>g s (/srv)<br>g p (/tmp)<br>g R (ranger's own)<br>g ? (/usr/share/doc/ranger) |
| This directory, with its symlinks resolved | — | ⏳ | — | — | — | — | g l |
| Top / middle / bottom file on screen | — | ⏳ | — | Alt+g / Alt+r / Alt+j | — | — | — |
| The next / previous directory beside this one | — | ⏳ | — | — | — | — | ] / [ |
| The next / previous entry of the tree, depth first, entering directories | — | ⏳ | — | — | — | — | } / { |
| The next file after a directory, or the next directory after a file | — | ⏳ | — | — | — | — | ) |
| Unsorted | — | ⏳ | — | — | Ctrl+F7 | — | — |
| Sort by creation time | — | ⏳ | — | — | Ctrl+F8 | , b<br>, B (reverse) | — |
| Sort by access time | — | ⏳ | — | — | Ctrl+F9 | — | o a<br>o A (reverse) |
| Sort by description | — | ⏳ | — | — | Ctrl+F10 | — | — |
| Sort by owner | — | ⏳ | — | — | Ctrl+F11 | — | — |
| Sort by name, numbers by their value | — | ⏳ | — | — | — | , n<br>, N (reverse) | o n<br>o N (reverse) |
| Sort by change time (ctime) | — | ⏳ | — | — | — | — | o c<br>o C (reverse) |
| Sort by type | — | ⏳ | — | — | — | — | o t<br>o T (reverse) |
| Sort randomly | — | ⏳ | — | — | — | , r | o z |
| Sort modes menu | — | ⏳ | — | — | Ctrl+F12 | — | — |
| Use sort groups | — | ⏳ | — | — | Shift+F11 | — | — |
| Show selected files first | — | ⏳ | — | — | Shift+F12 | — | — |
| Reverse the sort order | — | ⏳ | — | — | — | — | o r |
| Directories first or not | — | ⏳ | — | — | — | — | z d |
| Sort ignoring case or not | — | ⏳ | — | — | — | — | z s |
| Select files with same extension | — | ⏳ | — | — | Ctrl+Numpad+ | — | — |
| Deselect files with same extension | — | ⏳ | — | — | Ctrl+Numpad- | — | — |
| Invert selection including folders | — | ⏳ | — | — | Ctrl+Numpad* | Ctrl+r | v |
| Select files with same name | — | ⏳ | — | — | Alt+Numpad+ | — | — |
| Deselect files with same name | — | ⏳ | — | — | Alt+Numpad- | — | — |
| Invert selection of files, deselect folders | — | ⏳ | — | — | Alt+Numpad* | — | — |
| Select all files | — | ⏳ | — | — | Shift+Numpad+ | Ctrl+a | — |
| Deselect all files | — | ⏳ | — | — | Shift+Numpad- | Esc<br>Ctrl+[ | u v |
| Restore previous selection | — | ⏳ | — | — | Ctrl+m | — | — |
| Visual mode: unmark the rows the cursor moves over | — | ⏳ | — | — | — | V | u V |
| Tag or untag the marked entries, or the one under the cursor | — | ⏳ | — | — | — | — | t |
| Tag or untag with a character of one's own | — | ⏳ | — | — | — | — | ", then the character |
| Untag the marked entries, or the one under the cursor | — | ⏳ | — | — | — | — | u t |
| Selected names to clipboard | — | ⏳ | — | — | Ctrl+Insert (with empty command line)<br>Ctrl+Shift+Insert | c f | y n |
| Full names to clipboard | — | ⏳ | — | — | Alt+Shift+Insert | c c | y p |
| Paths of their directories to clipboard | — | ⏳ | — | — | — | c d | y d |
| Names without the extension to clipboard | — | ⏳ | — | — | — | c n | y . |
| URLs of the files / of their directories to clipboard | — | ⏳ | — | — | — | c C / c D | — |
| Real (UNC) names to clipboard | — | ⏳ | — | — | Ctrl+Alt+Insert | — | — |
| Copy files to clipboard | — | ⏳ | — | — | Ctrl+C | — | — |
| Cut files to clipboard | — | ⏳ | — | — | Ctrl+X | — | — |
| Start quick search backwards | — | ⏳ | — | — | — | ? | — |
| Search the names for a pattern typed on the console | — | ⏳ | — | — | — | — | / |
| The next tagged file, or the next file by size, type, or time | — | ⏳ | — | — | — | — | c t (tagged)<br>c s (size)<br>c i (mime type)<br>c c (ctime)<br>c m (mtime)<br>c a (atime) |
| Show only the names that match, as the pattern is typed | — | ⏳ | — | — | — | f | z f<br>z z |
| Filter: directories / files / links | — | ⏳ | — | — | — | — | . d / . f / . l |
| Filter: by mime type / name / hash | — | ⏳ | — | — | — | — | . m / . n / . # |
| Filter: duplicates / unique files | — | ⏳ | — | — | — | — | . " / . ' |
| Filters: or / and / not | — | ⏳ | — | — | — | — | . \| / . & / . ! |
| Filters: rotate / clear / decompose / pop / show | — | ⏳ | — | — | — | — | . r / . c / . \* / . p / . . |
| Read the directory again or not (freeze) | — | ⏳ | — | — | — | — | F |
| Forget the directories read and read this one again | — | ⏳ | — | — | — | — | Ctrl+r |
| The console, with the command before | — | ⏳ | — | — | — | — | Ctrl+p |

## Panels (`panel`, Visual mode)

Rows selected in a panel, from the row where v or V started Visual mode to the cursor, as vim's linewise Visual mode selects lines; with a count, 3V selects three rows. After V the line of the mode says VISUAL LINE, as vim's. It falls back to `global`. The motions extend the selection, after a count too, and G and g g after a count go to the row of that number.

The file commands act on the selection: y, f y, or F5 copies it; x, f x, or F6 moves it; d, D, X, f D, or F8 deletes it; g x or f o opens local entries with the programs of the desktop. f s, f v, and f l make links to the selected entries, f E edits local permissions and ownership, and f # calculates their checksums. These commands replace the marks with the selected rows, end Visual mode, and put the cursor on the first selected row, as after vim's operators.

Space adds the selected rows to the existing marks. Esc and Ctrl+c leave Visual mode, as does the key of v and V that started it, while the other switches its kind, as in vim; g v, in Normal mode, selects the same rows again. The other F-keys end Visual mode and do what they do in Normal mode, and so do Alt and a key, as Esc and the key; other keys that neither binds do nothing. The keys of Ctrl+w and Tab go to the other panel, and Alt+1 … Alt+9 and Alt+0 to another tab, as in Normal mode, without ending Visual mode: each tab keeps its own, as it keeps its cursor, and has it again with the keys, unlike vim's windows ([ADR 0066](adr/0066-visual-mode-stays-with-its-tab.md)). yazi's and ranger's visual modes mark the rows that the cursor moves over with the keys of their panels, whose commands then act on the marks, so their columns here have only the keys that leave it.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| One row up | `up` | ⏳ | k<br>Up<br>Ctrl+p | — | — | — | — |
| One row down | `down` | ⏳ | j<br>Down<br>Ctrl+n<br>Ctrl+j | — | — | — | — |
| One page up | `page_up` | ⏳ | Ctrl+b<br>PgUp | — | — | — | — |
| One page down | `page_down` | ⏳ | Ctrl+f<br>PgDn | — | — | — | — |
| Half a page up | `half_page_up` | ⏳ | Ctrl+u | — | — | — | — |
| Half a page down | `half_page_down` | ⏳ | Ctrl+d | — | — | — | — |
| First row; after a count, the row of that number | `home` | ⏳ | g g<br>Home | — | — | — | — |
| Last row; after a count, the row of that number | `end` | ⏳ | G<br>End | — | — | — | — |
| The other end of the selection | `other_end` | ⏳ | o | — | — | — | — |
| The other panel; this one keeps its Visual mode | `switch_panel` | ⏳ | Ctrl+w w<br>Ctrl+w Ctrl+w<br>Ctrl+w p<br>Tab | — | — | — | — |
| The left panel, wherever the panels were swapped; this one keeps its Visual mode | `focus_left` | ⏳ | Ctrl+w h | — | — | — | — |
| The right panel, wherever the panels were swapped; this one keeps its Visual mode | `focus_right` | ⏳ | Ctrl+w l | — | — | — | — |
| The tab of that number in this panel; this tab keeps its Visual mode | `go_to_tab` | ⏳ | Alt+1 … Alt+9 | — | — | — | — |
| The last tab in this panel; this tab keeps its Visual mode | `last_tab` | ⏳ | Alt+0 | — | — | — | — |
| Mark the rows selected, beside the marks already there, and leave Visual mode | `mark` | ⏳ | Space | — | — | — | — |
| Leave Visual mode (yazi: or else unmark everything, or leave the search or the filter) | `normal_mode` | ⏳ | Esc<br>Ctrl+[<br>Ctrl+c | — | — | Esc<br>Ctrl+[ | Esc |
| Leave Visual mode started with v; in Visual mode by lines, switch to it, as vim's | `visual_mode` | ⏳ | v | — | — | — | — |
| Leave Visual mode by lines; in Visual mode started with v, switch to it, as vim's | `visual_line_mode` | ⏳ | V | — | — | — | V |
| Leave Visual mode, and go to the next name that matches the last quick search | `next_match` | ⏳ | Shift+F7 | — | — | — | — |
| Copy the rows selected | `copy` | ⏳ | y<br>f y<br>F5 | — | — | — | — |
| Move or rename the rows selected | `move` | ⏳ | x<br>f x<br>F6 | — | — | — | — |
| Delete the rows selected | `delete` | ⏳ | d<br>D<br>X<br>f D<br>F8 | — | — | — | — |
| Symlinks to the rows selected, by their absolute paths | `symlink` | ⏳ | f s | — | — | — | — |
| Symlinks to the rows selected, by their paths from where the links go | `relative_symlink` | ⏳ | f v | — | — | — | — |
| Hard links to the rows selected | `hard_link` | ⏳ | f l | — | — | — | — |
| Edit permissions, owner and group for the selected entries; local only | `attributes` | ✅ | f E | — | — | — | — |
| Checksums of the files selected | `checksum` | ⏳ | f # | — | — | — | — |
| Open the selected entries with the programs of the desktop; local ones only | `system_open` | ⏳ | g x<br>f o | — | — | — | — |
| Leave Visual mode, and view the file under the cursor | `view` | ⏳ | F3 | — | — | — | — |
| Leave Visual mode, and edit the file under the cursor | `edit` | ⏳ | F4 | — | — | — | — |
| Leave Visual mode, and copy the entry under the cursor beside it | `duplicate` | ⏳ | Shift+F5 | — | — | — | — |
| Leave Visual mode, and rename the entry under the cursor in its row | `rename` | ⏳ | Shift+F6 | — | — | — | — |
| Leave Visual mode, and make a directory | `mkdir` | ⏳ | F7 | — | — | — | — |
| Leave Visual mode, and open the pull-down menu | `pull_down` | ⏳ | F9 | — | — | — | — |
| Leave Visual mode, and open the pull-down menu on the command that ran from it last | `pull_down_last` | ⏳ | Shift+F9 | — | — | — | — |
| Leave Visual mode, and show the help | `help` | ⏳ | F1 | — | — | — | — |
| Leave Visual mode, and quit | `quit` | ⏳ | F10 | — | — | — | — |

## Editing text (`input`, Insert mode)

In all modes a character in a text field or on the command line is a whole grapheme. Backspace, Delete, `h`, `l`, `x`, `r` and Visual selections keep a letter with its combining marks and an emoji with its modifiers. On the command line `j` and `k` keep the screen column across wide characters ([ADR 0179](adr/0179-graphemes-in-terminal-text.md)).

What the text fields share while they take text: quick search, the field of a rename, the text fields of dialogs, the command line, and the filters of the lists fall back to it, and their sections list only the keys they add. Keys never go to it alone; the help lists its keys with each of those fields. It falls back to `global`. Characters are text, and Alt and a key stand for Esc and the key, as a quick Esc and the key arrive from a terminal, except in the text fields of dialogs, a password's among them, where Alt and a letter are the dialog's, as `dialog` says, and other Alt keys do nothing. Ctrl+r takes the register typed after it, a … z or " for the unnamed one, and types its text, in quick search and the filters too; Ctrl+v takes the key to type as it is. The registers live in memory, every text field and the command line share them, and none reads or writes the system clipboard. Ctrl+o, one command of Normal mode, is bound by the fields that have Normal mode: the field of a rename, the text fields of dialogs, and the command line.

The mc column has the keys of mc's input lines, its command line among them; the far column, those of Far's command line; the ranger column, those of its console. None of them has modes: their keys are here, but where noc does the same only in Normal or Visual mode, whose rows have them. The yazi column has the keys of its input boxes, which open in insert mode, that work there: those with a modifier and the named keys, which work in its normal mode too. Its letters, digits, and symbols, which work only in normal mode, are under Normal mode.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| One character left | `left` | ✅ | Left | Ctrl+b<br>Left<br>Alt+Left | Left<br>Ctrl+s | Left<br>Ctrl+b | Left<br>Ctrl+b |
| One character right | `right` | ✅ | Right | Ctrl+f<br>Right<br>Alt+Right | Right<br>Ctrl+d | Right<br>Ctrl+f | Right<br>Ctrl+f |
| Start of the line | `text_start` | ⏳ | Home | Ctrl+a<br>Home<br>A1<br>Alt+< | Ctrl+Home | Ctrl+a<br>Home | Home<br>Ctrl+a |
| End of the line | `text_end` | ⏳ | End | Ctrl+e<br>End<br>C1<br>Alt+> | Ctrl+End | Ctrl+e<br>End | End<br>Ctrl+e |
| One word left: the start of the word before the cursor | `word_backward` | ⏳ | Shift+Left<br>Ctrl+Left | Alt+b<br>Ctrl+Left | Ctrl+Left | Alt+b<br>Ctrl+Left | Alt+b<br>Alt+Left |
| One word right: the start of the next word, as vim's w | `word_forward` | ⏳ | Shift+Right<br>Ctrl+Right | — | — | — | — |
| Delete the character before the cursor | `backspace` | ✅ | Backspace<br>Ctrl+h | Ctrl+h<br>Backspace | Backspace | Backspace<br>Ctrl+h | Backspace<br>Ctrl+h |
| Delete the character at the cursor | `delete_char` | ✅ | Delete | Ctrl+d<br>Delete | Delete | Delete<br>Ctrl+d | Delete<br>Ctrl+d |
| Delete the word before the cursor, and the spaces after it, as the shell's Ctrl+w | `delete_word` | ⏳ | Ctrl+w | Ctrl+Alt+h<br>Alt+Backspace | Ctrl+Backspace | Ctrl+w<br>Ctrl+Backspace | Ctrl+w |
| Delete to the start of the line | `delete_to_start` | ✅ | Ctrl+u | Ctrl+w (nothing selected) | — | Ctrl+u | Ctrl+u |
| Put the text of the register typed after it | `paste_register` | ⏳ | Ctrl+r | — | — | — | — |
| Type the next key as it is | `insert_literal` | ⏳ | Ctrl+v | — | — | — | — |
| Normal mode, as in vi, where Esc closes, as the field's section says (yazi: in normal mode, cancel) | `normal_mode` | ⏳ | Esc<br>Ctrl+[ | — | — | Esc<br>Ctrl+[ | — |
| One word right: the end of the word after the cursor (noc: e, in Normal mode) | — | ⏳ | — | Alt+f<br>Ctrl+Right | Ctrl+Right | Alt+f<br>Ctrl+Right | Alt+f<br>Alt+Right |
| Delete the word after the cursor, and the spaces before it, as the shell's Alt+d (noc: d e, in Normal mode) | — | ⏳ | — | Alt+d | Ctrl+Delete | Alt+d<br>Ctrl+Delete | Alt+d |
| Select text (noc: v, in Normal mode) | — | ⏳ | — | Shift+Left<br>Shift+Right<br>Ctrl+Shift+Left<br>Ctrl+Shift+Right<br>Shift+Home<br>Shift+End | — | — | — |
| Delete the selection (noc: d, in Visual mode) | — | ⏳ | — | Ctrl+w | — | — | — |
| Copy (noc: y, in Visual mode) | — | ⏳ | — | Alt+w | Ctrl+Insert | — | — |
| Paste (noc: p and P in Normal mode, Ctrl+r and a register in Insert mode) | — | ⏳ | — | Ctrl+y | Shift+Insert | — | Ctrl+y |
| Swap the characters / the words at the cursor | — | ⏳ | — | — | — | — | Ctrl+t / Alt+t |

## Editing text (`input`, Normal mode)

What the text fields share after Esc, in Normal mode: vim's motions, and its commands that change the text. The same fields fall back to it, and it falls back to `global`; keys that nothing binds do nothing. Space and Backspace go on to the next line and back to the one before, as vim's 'whichwrap' has them; h and l stop at the ends of a line, and -, +, and _ go to the line above, the one below, and this one, at its first character that is not blank. A count goes before a motion or a command: 3w goes three words on, and d3w deletes three words. d, c, and y take the motion typed after them, and act on the line when doubled, as d d. f, F, t, T, and r take the character typed after them, and " of `global` the register for the next command: a … z, whose uppercase A … Z append to it. As vim's, Shift+Right and Shift+Left are w and b, and Ctrl+Right and Ctrl+Left W and B.

The yazi column has the keys of its input boxes that work only in normal mode: its letters, digits, and symbols, which are text in insert mode. mc, Far, and ranger have no modes; their keys are under Insert mode, but where noc does the same only here, as D deletes to the end.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| One character left | `left` | ⏳ | h<br>Left | — | — | h | — |
| One character right | `right` | ⏳ | l<br>Right | — | — | l | — |
| One character left; from the start of a line, to the end of the one before | `char_backward` | ⏳ | Backspace<br>Ctrl+h | — | — | — | — |
| One character right; from the end of a line, to the start of the next | `char_forward` | ⏳ | Space | — | — | — | — |
| Start of the line | `text_start` | ⏳ | 0<br>Home | — | — | 0 | — |
| The first character of the line that is not blank | `first_non_blank` | ⏳ | ^ | — | — | _<br>^ | — |
| End of the line | `text_end` | ⏳ | $<br>End | — | — | $ | — |
| The first character of the line above that is not blank; an operator takes the lines, as vim's - | `prev_line` | ⏳ | - | — | — | — | — |
| The first character of the line below that is not blank; an operator takes the lines, as vim's + | `next_line` | ⏳ | + | — | — | — | — |
| The first character of the line that is not blank, or of the line a count less one below; d _ deletes the line as d d | `this_line` | ⏳ | _ | — | — | — | — |
| The start of the next word | `word_forward` | ⏳ | w<br>Shift+Right | — | — | w | — |
| The start of the word before the cursor | `word_backward` | ⏳ | b<br>Shift+Left | — | — | b | — |
| The end of the word | `word_end` | ⏳ | e | — | — | e | — |
| The start of the next word, where only blanks part words | `big_word_forward` | ⏳ | W<br>Ctrl+Right | — | — | W | — |
| The start of the word before, where only blanks part words | `big_word_backward` | ⏳ | B<br>Ctrl+Left | — | — | B | — |
| The end of the word, where only blanks part words | `big_word_end` | ⏳ | E | — | — | E | — |
| The next character typed after it, in the line | `find_char` | ⏳ | f | — | — | — | — |
| Back to the character typed after it | `find_char_back` | ⏳ | F | — | — | — | — |
| Right before the next character typed after it | `till_char` | ⏳ | t | — | — | — | — |
| Back to right after the character typed after it | `till_char_back` | ⏳ | T | — | — | — | — |
| Find again, as the last f, t, F, or T | `repeat_find` | ⏳ | ; | — | — | — | — |
| Find again, the other way | `repeat_find_back` | ⏳ | , | — | — | — | — |
| Insert mode, before the cursor | `insert_mode` | ⏳ | i<br>Insert | — | — | i | — |
| Insert mode, after the cursor | `append` | ⏳ | a | — | — | a | — |
| Insert mode, at the first character that is not blank | `insert_at_start` | ⏳ | I | — | — | I | — |
| Insert mode, at the end of the line | `append_at_end` | ⏳ | A | — | — | A | — |
| Visual mode: select from here to the cursor | `visual_mode` | ⏳ | v | — | — | v | — |
| Delete the character at the cursor | `delete_char` | ⏳ | x<br>Delete | — | — | x | — |
| Delete the character before the cursor | `backspace` | ⏳ | X | — | — | — | — |
| Delete the character at the cursor, then Insert mode | `substitute` | ⏳ | s | — | — | s | — |
| Delete the text of the line, then Insert mode | `substitute_line` | ⏳ | S | — | — | S | — |
| Delete to the end of the line, then Insert mode | `change_to_end` | ⏳ | C | — | — | C | — |
| Delete to the end of the line | `delete_to_end` | ⏳ | D | Ctrl+k | Ctrl+k | Ctrl+k<br>D | Ctrl+k |
| Replace the character at the cursor with the one typed after it | `replace_char` | ⏳ | r | — | — | r | — |
| Switch the case of the character at the cursor, and move on | `toggle_case` | ⏳ | \~ | — | — | — | — |
| Delete what the motion after it moves over, or the line for d d | `delete_operator` | ⏳ | d | — | — | — | — |
| Delete as d does, then Insert mode | `change_operator` | ⏳ | c | — | — | — | — |
| Copy what the motion after it moves over to a register, or the line for y y | `yank_operator` | ⏳ | y | — | — | — | — |
| Put the text of the register after the cursor | `put_after` | ⏳ | p | — | — | p | — |
| Put the text of the register before the cursor | `put_before` | ⏳ | P | — | — | P | — |
| Undo the last change | `undo` | ⏳ | u | — | — | u | — |
| Redo what undo took back | `redo` | ⏳ | Ctrl+r | — | — | Ctrl+r | — |
| Select the whole text | — | ⏳ | — | — | — | V<br>Ctrl+A<br>Ctrl+E | — |

## Editing text (`input`, Visual mode)

Text selected in a field, from where v started Visual mode to the cursor. The same fields fall back to it, and it falls back to `global`. The motions extend the selection, after a count too, and, as in vim, the cursor can go past the last character of a line, with l, Space, $, w, or a count before v, to take the line break too; d, c, y, and \~ act on what it selects, and " before them names the register. Esc and v end it, but only after v do j and k keep their column, as vim's curswant. yazi's visual mode moves with the keys of its normal mode; the yazi column here has the keys that act on what it selects. mc selects text with Shift and the arrows, under Insert mode.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| One character left | `left` | ⏳ | h<br>Left | — | — | — | — |
| One character right | `right` | ⏳ | l<br>Right | — | — | — | — |
| One character left; from the start of a line, to the end of the one before | `char_backward` | ⏳ | Backspace<br>Ctrl+h | — | — | — | — |
| One character right; from the end of a line, to the start of the next | `char_forward` | ⏳ | Space | — | — | — | — |
| Start of the line | `text_start` | ⏳ | 0<br>Home | — | — | — | — |
| The first character of the line that is not blank | `first_non_blank` | ⏳ | ^ | — | — | — | — |
| End of the line | `text_end` | ⏳ | $<br>End | — | — | — | — |
| The first character of the line above that is not blank; an operator takes the lines, as vim's - | `prev_line` | ⏳ | - | — | — | — | — |
| The first character of the line below that is not blank; an operator takes the lines, as vim's + | `next_line` | ⏳ | + | — | — | — | — |
| The first character of the line that is not blank, or of the line a count less one below; d _ deletes the line as d d | `this_line` | ⏳ | _ | — | — | — | — |
| The start of the next word | `word_forward` | ⏳ | w | — | — | — | — |
| The start of the word before the cursor | `word_backward` | ⏳ | b | — | — | — | — |
| The end of the word | `word_end` | ⏳ | e | — | — | — | — |
| The start of the next word, where only blanks part words | `big_word_forward` | ⏳ | W | — | — | — | — |
| The start of the word before, where only blanks part words | `big_word_backward` | ⏳ | B | — | — | — | — |
| The end of the word, where only blanks part words | `big_word_end` | ⏳ | E | — | — | — | — |
| The next character typed after it, in the line | `find_char` | ⏳ | f | — | — | — | — |
| Back to the character typed after it | `find_char_back` | ⏳ | F | — | — | — | — |
| Right before the next character typed after it | `till_char` | ⏳ | t | — | — | — | — |
| Back to right after the character typed after it | `till_char_back` | ⏳ | T | — | — | — | — |
| Find again, as the last f, t, F, or T | `repeat_find` | ⏳ | ; | — | — | — | — |
| Find again, the other way | `repeat_find_back` | ⏳ | , | — | — | — | — |
| The other end of the selection | `other_end` | ⏳ | o | — | — | — | — |
| Delete the selection | `delete_operator` | ⏳ | d<br>x<br>Delete | — | — | d | — |
| Delete the selection, then Insert mode | `change_operator` | ⏳ | c<br>s | — | — | c | — |
| Copy the selection to a register | `yank_operator` | ⏳ | y | — | — | y | — |
| Switch the case of the selection | `toggle_case` | ⏳ | \~ | — | — | — | — |
| Normal mode again | `normal_mode` | ⏳ | Esc<br>Ctrl+[ | — | — | — | — |
| Normal mode again, keeping the column of j and k, as vim's v | `visual_mode` | ⏳ | v | — | — | — | — |
| Uppercase / lowercase the selection | — | ⏳ | — | — | — | U / u | — |

## Quick search (`quick_search`, Insert mode)

In the active panel, in Insert mode, as vim's search is typed: characters are part of the name searched for, and the keys of `input` edit it, Ctrl+r among them, which types the text of a register; it falls back to `input`, then to `global`. As vim's incremental search, it finds the first match after the row the cursor was on, round, or before it, up, after ?, and with a count before / or ? the match of that number (2/); each edit searches again from there. As in mc, not vim, a character after which nothing matches is not typed, but one that leaves a regular expression unfinished is; while nothing matches, as after a switch of how it matches, the cursor stays where the search goes from. Enter and Ctrl+j end the search, on the match, or say that nothing matches, and Esc and Ctrl+c give it up, putting back the cursor and the rows on screen, as in vim, but Backspace and Delete with nothing typed do not, as on the command line, so that one too many does not go to the parent directory; Delete at the end of the text deletes the character before it, and Shift and Ctrl with Left and Right go by what spaces part, as on vim's command line; Ctrl+g and Ctrl+t go to the next match down and the next up, as many as the count before / or ?, and the search goes on from there, and Ctrl+b and Ctrl+e go to the start and the end of the text, as on vim's command line. Up, Down, PgUp, PgDn, and the F-keys end the search and do what they do in the panel, as in mc, but Shift+F7, which goes to the next match; Left, Right, Home, and End move in the text, and other keys that none of them binds do nothing. Its field searches, so `search_input` goes before it: Ctrl+s and a letter, or a click on a glyph at the right end of the line of the mode, switch how it matches, as it is, as fzf does, or as a regular expression, and whether case counts; the next search starts as the last one was, at first in `ui.default_search_mode` and smart case. mc's Ctrl+s starts quick search and goes to the next match, but of mc's keys noc keeps only the F-keys, and its next match is Ctrl+g, as on vim's command line. The last search stays for n, N, and Shift+F7 in the panel, which match as it did. yazi searches as the name is typed in an input box, and ranger as it is typed on its console; both go to the next and previous match with keys of the panel, once the search is over.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| End the search; the cursor stays on the match | `cancel` | ⏳ | Enter<br>Ctrl+m<br>Ctrl+j | Esc | — | Ctrl+c<br>Esc Esc | Esc<br>Ctrl+c<br>Ctrl+g |
| Give the search up: the cursor goes back to where it started, and the search is not kept | `abort` | ✅ | Esc<br>Ctrl+[<br>Ctrl+c | — | — | — | — |
| Next match; with nothing typed, the last search again, as mc's Ctrl+s Ctrl+s | `quick_search` | ✅ | Ctrl+g | Ctrl+s<br>Alt+s | Ctrl+Enter | n | n |
| Previous match | `prev_match` | ✅ | Ctrl+t | — | Ctrl+Shift+Enter | N | N |
| Start of the line | `text_start` | ⏳ | Ctrl+b | — | — | — | — |
| End of the line | `text_end` | ⏳ | Ctrl+e | — | — | — | — |
| End the search, and one row up | `up` | ⏳ | Up | — | — | — | — |
| End the search, and one row down | `down` | ⏳ | Down | — | — | — | — |
| End the search, and one page up | `page_up` | ⏳ | PgUp | — | — | — | — |
| End the search, and one page down | `page_down` | ⏳ | PgDn | — | — | — | — |
| End the search, and show the help | `help` | ⏳ | F1 | — | — | — | — |
| End the search, and view the file under the cursor | `view` | ⏳ | F3 | — | — | — | — |
| End the search, and edit the file under the cursor | `edit` | ⏳ | F4 | — | — | — | — |
| End the search, and copy the marked entries, or the one under the cursor | `copy` | ⏳ | F5 | — | — | — | — |
| End the search, and copy the entry under the cursor beside it | `duplicate` | ⏳ | Shift+F5 | — | — | — | — |
| End the search, and move or rename the marked entries, or the one under the cursor | `move` | ⏳ | F6 | — | — | — | — |
| End the search, and rename the entry under the cursor in its row | `rename` | ⏳ | Shift+F6 | — | — | — | — |
| Next match, with mc's and Far's key to search again | `next_match` | ⏳ | Shift+F7 | — | — | — | — |
| End the search, and make a directory | `mkdir` | ⏳ | F7 | — | — | — | — |
| End the search, and delete the marked entries, or the one under the cursor | `delete` | ⏳ | F8 | — | — | — | — |
| End the search, and open the pull-down menu | `pull_down` | ⏳ | F9 | — | — | — | — |
| End the search, and open the pull-down menu on the command that ran from it last | `pull_down_last` | ⏳ | Shift+F9 | — | — | — | — |
| End the search, and quit | `quit` | ⏳ | F10 | — | — | — | — |
| Paste from clipboard | — | 🚫 | — | — | Ctrl+v<br>Shift+Insert | — | — |

## Renaming in place (`rename`, Insert mode)

r, f r, or Shift+F6 in a panel edits the name in the entry's row, in Insert mode, with the keys of `input`; it falls back to `input`, then to `global`, and other keys do nothing. Enter renames in every mode, and Ctrl+c leaves the name as it was in every mode; Esc goes to Normal mode, through `input`, and there leaves the name as it was. Ctrl+o runs one command of Normal mode, then Insert mode comes back, as in vim. None of mc, Far, yazi, and ranger renames in the row: mc and Far ask in a dialog, yazi in an input box, and ranger on its console, whose keys are those of `input`.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Rename to the name typed | `confirm` | ✅ | Enter<br>Ctrl+m | — | — | — | — |
| One command of Normal mode, then Insert mode again | `normal_once` | ⏳ | Ctrl+o | — | — | — | — |
| Keep the name as it was | `cancel` | ⏳ | Ctrl+c | — | — | — | — |

## Renaming in place (`rename`, Normal mode)

After Esc: the keys of `input` in Normal mode edit the name, and it falls back to them, then to `global`. Esc leaves the name as it was.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Rename to the name typed | `confirm` | ⏳ | Enter<br>Ctrl+m | — | — | — | — |
| Keep the name as it was | `cancel` | ⏳ | Esc<br>Ctrl+[<br>Ctrl+c | — | — | — | — |

## Renaming in place (`rename`, Visual mode)

Text selected in the name. It falls back to `input` in Visual mode, whose Esc goes back to Normal mode, then to `global`.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Rename to the name typed | `confirm` | ⏳ | Enter<br>Ctrl+m | — | — | — | — |
| Keep the name as it was | `cancel` | ⏳ | Ctrl+c | — | — | — | — |

## Dialogs and help (`dialog`, Normal mode)

During an F4 upload, Alt+a or Esc asks before stopping it. After 5 seconds without a reply, Abort reads **Stop and recover…** and keeps Alt+a. In F4 recovery, Alt+e always reopens the copy, even offline. In **Upload not started** and **Upload failed**, Enter activates **Retry upload** (Alt+r) or, while offline, **Connect and upload** (Alt+c). **Review changes** opens after another edit or an editor error with saved changes. There, Enter reopens the copy and Alt+u uploads it, connecting if needed. Alt+s opens Save as…, Alt+h (**Show in tab**) selects the temporary copy in a new tab in the other panel, and Alt+k or Esc keeps it. These are the letters of the dialog ([ADR 0190](adr/0190-recover-an-edit-after-a-failed-upload.md)).

When Quit warns about temporary edits, Alt+h (**Show in tab** for one copy, **Show in tabs** for several) cancels quitting and selects each remaining copy in a separate new tab in the other panel. Enter defaults to **No**.

Tab, Shift+Tab and the motions skip disabled buttons. A disabled button has no active Alt letter and its F-key label stays blank. If the default is disabled, Enter from a field, check box or row cannot press another button in its place. Focus follows **Pause** and **Resume** as they replace each other. In the list of jobs, focus moves from **Abort** to **Show progress** when **Abort** becomes disabled, and to **OK** when the last job finishes ([ADR 0192](adr/0192-disabled-dialog-buttons.md)).

In a job's progress window, Alt+a, Esc and F10 ask before stopping the job. While it is stopping, those keys do nothing and the F10 slot has no label or action on click. An F4 transfer shows `Aborting…` with a single disabled `[ Abort ]`. F10 still works in the confirmation, in F4 recovery and in dialogs over the job.

A dialog whose focus is on a button, a check box, or a list, and the windows of the jobs, a job, and checksums, in Normal mode, where they start; it falls back to `global`. The help falls back to it, so its keys scroll and close the help too, and so do the text fields of dialogs in Normal mode, after the keys of `input`: j and k move from a field, as Up and Down do, and a count moves as many stops, past the fields too, g g and G to the first and the last field or button, as vim's to the first and the last line, and q and Esc close the dialog. Dialogs are modal: the panel's keys do nothing there. Cancel has no letter, nor does Disconnect in the SFTP timeout dialog. There Esc or F10 disconnects the host, asking first if it has jobs. Every other enabled control has a letter, highlighted in its label, and Alt and it act on the element from anywhere in the dialog, in every mode, as in Far and mc: a text field gets the focus, in Insert mode, a check box switches, the list of a combo box opens, and a button is pressed; Alt and the number of a tab in the title show it without taking focus; on a combo box, Space opens its list too, and Enter presses the default button, or goes to the rows under it while they show any, as in the search of a tree. g t and g T show the next and the previous tab in the title, round, as vim's go through its tab pages and the panel's through its tabs, here too from a text field in Normal mode and from the rows; after a count, g t shows the tab of that number, and g T goes as many back. Ctrl+PgDn and Ctrl+PgUp do the same, as vim's, and in a text field and the filter of the rows in Insert mode too (`dialog_input`, `find`); the panels have them not, as mc and Far go into a directory and up with them ([ADR 0156](adr/0156-tabs-in-the-title-of-a-window.md)). In the Configuration dialog, Alt+1 … Alt+9 and Alt+0 open its categories, and the letter of a setting does what Space or Enter does on it, or puts the focus in its text field. Alt and a letter that nothing has do nothing, and here and in the text fields of dialogs Alt and a key never stand for Esc and the key ([ADR 0033](adr/0033-letters-in-dialogs.md)). Each dialog has letters of its own, so the preset lists none. The yazi column has the keys of its confirmations (confirm), its list of tasks (tasks), and its help; the ranger column, those of its list of tasks, since ranger asks its questions on the console.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Previous button; in the help and lists, one row up | `up` | ✅ | k<br>Up<br>Ctrl+p | Up<br>Ctrl+p (help, lists) | Up (help) | k<br>Up<br>Ctrl+p (help) | Up<br>k<br>Ctrl+p |
| Next button; in the help and lists, one row down | `down` | ✅ | j<br>Down<br>Ctrl+n | Down<br>Ctrl+n (help, lists) | Down (help) | j<br>Down<br>Ctrl+n (help) | Down<br>j<br>Ctrl+n<br>Enter |
| Previous button; in the help, back to the sections | `left` | ✅ | h<br>Left | Left | — | — | — |
| Next button; in the help, go to the text | `right` | ✅ | l<br>Right | Right | — | — | — |
| The first field or button; in help, lists and a scrollable Attributes summary, one page up | `page_up` | ⏳ | Ctrl+b<br>PgUp | PgUp<br>Alt+v<br>b (help)<br>Backspace (help) | — | — | p<br>b<br>Ctrl+b |
| The last field or button; in help, lists and a scrollable Attributes summary, one page down | `page_down` | ⏳ | Ctrl+f<br>PgDn | PgDn<br>Ctrl+v<br>Space (help)<br>f (help) | — | — | n<br>f<br>Ctrl+f<br>Space |
| The first field or button; in the help and lists, the first row | `home` | ⏳ | g g<br>Home | Home<br>A1<br>g (help)<br>Ctrl+Home (help)<br>Ctrl+PgUp (help)<br>Alt+< | — | — | Home<br>g |
| The last field or button; in the help and lists, the last row | `end` | ⏳ | G<br>End | End<br>C1<br>G (help)<br>Ctrl+End (help)<br>Ctrl+PgDn (help)<br>Alt+> | — | — | End<br>G |
| The next tab in the title, as the modes of the search of a tree; after a count, the tab of that number | `next_tab` | ⏳ | g t<br>Ctrl+PgDn | — | — | — | — |
| The previous tab in the title; after a count, as many before | `prev_tab` | ⏳ | g T<br>Ctrl+PgUp | — | — | — | — |
| Next field or button; in the help, the sections or the text | `next_field` | ✅ | Tab<br>Ctrl+i | Tab | — | — | — |
| Previous field or button; in the help, the sections or the text | `prev_field` | ✅ | Shift+Tab | Shift+Tab | — | — | — |
| Press the focused button; from a text field or a check box, the default one, but from a field or a combo box over rows that show any, as in the search of a tree, go to them; in the help, open the section, or close the help from its text | `confirm` | ✅ | Enter<br>Ctrl+m | Enter | Ctrl+Enter (default button) | Enter (confirm, help)<br>y (confirm) | — |
| Switch the check box, open the list of the combo box, or press the focused button | `toggle` | ✅ | Space | Space | Ctrl+Down (combo box) | — | — |
| Cancel; abort the job in front; close the help or the window | `cancel` | ⏳ | Esc<br>Ctrl+[<br>Ctrl+c<br>q<br>F10 | Esc<br>Esc Esc<br>F10<br>Ctrl+g<br>Ctrl+c (abort copy/delete) | Esc | Esc<br>Ctrl+[<br>Ctrl+c<br>n (confirm)<br>w (tasks) | Esc<br>q<br>Q<br>w<br>Ctrl+c |
| Put the focus in a field, switch a check box, open the list of a combo box, show a tab in the title by its number, or press a button by its letter (noc: Alt and the letter or the number) | — | ⏳ | — | Alt+letter<br>Letter (not in a text field) | Alt+letter | — | — |
| Copy/move in background (in dialog) | — | ⏳ | — | Alt+b | — | — | — |
| Focus first dialog item | — | ⏳ | — | — | Home | — | — |
| Focus default dialog item | — | ⏳ | — | — | PgDn<br>End | — | — |
| Move dialog | — | ⏳ | — | — | Ctrl+F5 | — | — |
| Checkbox: on / off / undefined | — | ⏳ | — | — | Numpad+ / Numpad- / Numpad* | — | — |
| Help: follow link | — | ⏳ | — | Enter<br>Right | Enter | — | — |
| Help: next / previous link | — | ⏳ | — | Tab / Alt+Tab | Tab / Shift+Tab | — | — |
| Help: previous topic | — | ⏳ | — | F3<br>Left<br>l | Alt+F1<br>Backspace | — | — |
| Help: contents | — | ⏳ | — | F2<br>c | Shift+F1 | — | — |
| Help: plugins help | — | ⏳ | — | — | Shift+F2 | — | — |
| Help: maximize/restore window | — | ⏳ | — | — | F5 | — | — |
| Help: full list of help keys | — | ⏳ | — | F1 (again) | — | — | — |
| The output of the job under the cursor | — | ⏳ | — | — | — | Enter (tasks) | — |
| Abort the job under the cursor | — | ⏳ | — | — | — | x (tasks) | d d<br>Delete |
| Run the job under the cursor first | — | ⏳ | — | — | — | — | K<br>PgUp |
| Run the job under the cursor last | — | ⏳ | — | — | — | — | J<br>PgDn |

## Help (`help`, Normal mode)

g ? or F1: About, and the keys of every mode and context, grouped by part of the app, and tips, and what the glyphs of the search modes mean, in Normal mode, in sections on the left, as the Configuration dialog. It opens where it was left. It falls back to `dialog`, whose j, k, Ctrl+b, Ctrl+f, g g, G, Esc, and q choose a section or scroll the help and close it, Tab, h, and l move between the sections and the text, then to `global`; the keys of the other programs' help that do the same are there too. Ctrl+y, Ctrl+e, Ctrl+u, Ctrl+d, d, and u scroll as in the viewer. Space, f, and b turn a whole page here, as in less and ranger's pager. Each section has a letter, highlighted in its name, and Alt and it show the section, Keys the group chosen last, with the text to scroll, as the letters of dialogs do ([ADR 0033](adr/0033-letters-in-dialogs.md)). `/` searches it, as vim's and less's `/`, in a filter across its top that takes text as those of the lists do (`list`, Insert mode): the sidebar and the text show only what matches, a line found is marked, Enter goes to it in the whole text, and `n` and `N` mark the next and the one before, through every section; Esc leaves the filter, then closes the help
([ADR 0130](adr/0130-the-help-searches-in-a-filter-over-it.md)).

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Show a section by its letter, with its text to scroll (noc: Alt and the letter) | — | ⏳ | — | — | — | — | — |
| One line up | `up` | ✅ | Ctrl+y | — | — | — | — |
| One line down | `down` | ✅ | Ctrl+e | — | — | — | — |
| A whole page up, as less's b | `window_up` | ✅ | b | b<br>Backspace | — | — | — |
| A whole page down, as less's Space and f | `window_down` | ✅ | Space<br>f | Space<br>f | — | — | — |
| Half a page up | `half_page_up` | ✅ | Ctrl+u<br>u | u | — | — | — |
| Half a page down | `half_page_down` | ✅ | Ctrl+d<br>d | d | — | — | — |
| Search the help, in a filter that keeps what matches | `quick_search` | ⏳ | / | — | F7 | — | — |
| The next match, in any section | `next_match` | ⏳ | n | — | — | — | — |
| The match before, in any section | `prev_match` | ⏳ | N | — | — | — | — |

## Text fields (`dialog_input`, Insert mode)

With a required field empty, **OK** is disabled and Enter leaves the form open. **Go to directory**, workspace names and **Use another name…** also reject whitespace alone. Spaces count as input in file operations and in the patterns of `g +` and `g -`. A blank SSH reply or expected checksum is allowed.

A text field in a dialog, in Insert mode, where a dialog whose first focus is a text field starts; it falls back to `input`, whose keys edit the text, then to `dialog`, then to `global`. Up, Down, Tab, and Shift+Tab still move between the fields and the buttons, Ctrl+PgDn and Ctrl+PgUp show the next and the previous tab in the title, as vim's do in Insert mode too, and Enter presses the default button, or goes to the rows under the field while they show any, as in the search of a tree. Esc goes to Normal mode, through `input`, where the field binds nothing of its own: the keys of `input` edit the text, then those of `dialog` move, accept, and close, Esc among them; Ctrl+o runs one command of Normal mode, then Insert mode comes back. Alt and a letter act on the element of the dialog it marks, as in `dialog`, while typing too, and other Alt keys do nothing: they no longer stand for Esc and the key, and without the kitty keyboard protocol an Esc and a quick letter act on its element rather than leave Insert mode. A secret field, such as a password, has no Normal mode: Esc closes its dialog, and Ctrl+o does nothing. The mc column has the keys of mc's input lines; the far column, those of Far's dialogs. mc and Far move between the fields and press the buttons with the keys of their dialogs, under `dialog`.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Previous field or button | `up` | ⏳ | Up | — | — | — | — |
| Next field or button | `down` | ⏳ | Down | — | — | — | — |
| The next tab in the title, the focus staying in the field | `next_tab` | ⏳ | Ctrl+PgDn | — | — | — | — |
| The previous tab in the title, the focus staying in the field | `prev_tab` | ⏳ | Ctrl+PgUp | — | — | — | — |
| Next field or button | `next_field` | ⏳ | Tab<br>Ctrl+i | — | — | — | — |
| Previous field or button | `prev_field` | ⏳ | Shift+Tab | — | — | — | — |
| Press the default button, or go to the rows under the field while they show any, as in the search of a tree | `confirm` | ⏳ | Enter<br>Ctrl+m | — | — | — | — |
| One command of Normal mode, then Insert mode again | `normal_once` | ⏳ | Ctrl+o | — | — | — | — |
| Cancel the dialog | `cancel` | ⏳ | Ctrl+c<br>F10 | — | — | — | — |
| Input line history | — | ⏳ | — | Alt+h | Ctrl+Up (in dialogs)<br>Ctrl+Down (in dialogs) | — | — |
| Previous history entry | — | ⏳ | — | Alt+p<br>Ctrl+Down | Ctrl+e | k<br>Up<br>Ctrl+p | Up<br>Ctrl+p |
| Next history entry | — | ⏳ | — | Alt+n<br>Ctrl+Up | Ctrl+x | j<br>Down<br>Ctrl+n | Down<br>Ctrl+n |
| Dialog history: clear | — | ⏳ | — | Shift+Delete<br>D | Delete | — | — |
| Dialog history: delete item | — | ⏳ | — | Delete<br>d | Shift+Delete | — | — |
| Dialog history: mark item | — | ⏳ | — | — | Insert | — | — |
| Insert file name under cursor into dialog | — | ⏳ | — | — | Shift+Enter | — | — |
| Insert passive panel file name into dialog | — | ⏳ | — | — | Ctrl+Shift+Enter | — | — |

## Text fields (`dialog_input`, Visual mode)

Text selected in a dialog's text field. It falls back to `input` in Visual mode, whose Esc goes back to Normal mode, then to `dialog` and `global`.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Press the default button, or go to the rows under the field while they show any, as in the search of a tree | `confirm` | ⏳ | Enter<br>Ctrl+m | — | — | — | — |
| Cancel the dialog | `cancel` | ⏳ | Ctrl+c<br>F10 | — | — | — | — |

## Path fields (`path_input`, Insert mode)

Path fields in Go to directory, F5, Shift+F5, F6, F7, the link dialogs, Save checksums and **Save as…** in F4 recovery fall back to `dialog_input` in Insert mode. Tab completes as vim's command line with `wildmode=longest:full,full`: one match goes in; of several, the start they share, and the completion list shows them, none chosen; Shift+Tab as Tab, so that it no longer leaves the field in Insert mode, where vim's first Shift+Tab puts in the last match ([ADR 0129](adr/0129-tab-puts-in-the-start-the-matches-share.md)). Ctrl+d lists the matches with none put in, as vim's Ctrl+d on its command line, and so does Ctrl+Space, as Far's on its command line ([ADR 0125](adr/0125-the-list-of-completions-filters-as-it-is-typed.md)). Up and Down still leave the field. yazi lists the choices for a path as it is typed, without a key; ranger completes on its console without a list.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Complete the path: one match goes in; of several, the start they share, and a list shows them | `complete` | ⏳ | Tab<br>Ctrl+i<br>Shift+Tab | Alt+Tab | — | — | Tab |
| List the matches, putting none in; typing filters them. In the list, put back what was typed and list them again | `list_completions` | ⏳ | Ctrl+d<br>Ctrl+Space | — | — | — | — |

## Fields that search (`search_input`, Insert and Normal mode)

A field that searches, while it has the focus: quick search, the filter of a list, or of what the search of a tree found, while it takes text, in Insert mode, a field of a dialog that searches, the text and the globs of the search of a tree and the pattern of g + and g -, in either mode, and the list of completions while it shows, by the start of the names or as fzf does
([ADR 0045](adr/0045-ctrl-s-switches-the-field-typed-in.md),
[ADR 0046](adr/0046-case-and-the-keys-of-search-fields.md),
[ADR 0047](adr/0047-search-fields-remember-their-way-and-case.md),
[ADR 0128](adr/0128-the-list-of-completions-matches-as-a-field-that-searches.md)). Its keys go before those of where the field is, which keep theirs; keys never go to it alone, and the rows of a list and the check boxes and buttons of a dialog do not have it. Ctrl+s leads them, as g leads keys of the panels: the key after it switches how that field alone matches, or whether case counts, which the field keeps the next time it opens, until noc quits; Ctrl+s alone waits for it, and the key hints show what can follow, of the ways and cases the field has, but one it has alone. The glyphs at the end of the field say which, the case before the way, and a click on one goes to the next, giving the field the focus first. Every field starts in smart case: case counts only once what is typed has a capital letter. vim binds no Ctrl+s; VS Code switches case and regular expressions with Alt+c and Alt+r, Far has a check box of case in its Find file, and mc, yazi, and ranger have no such keys.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Match the next way this field has: as it is, as fzf does, as a regular expression, or as a shell pattern | `search_mode` | ⏳ | Ctrl+s Ctrl+s<br>Ctrl+s s | — | — | — | — |
| Match as it is | `search_plain` | ⏳ | Ctrl+s p | — | — | — | — |
| Match as fzf does | `search_fzf` | ⏳ | Ctrl+s f | — | — | — | — |
| Match as a regular expression | `search_regex` | ⏳ | Ctrl+s r | — | — | — | — |
| Match as a shell pattern | `search_glob` | ⏳ | Ctrl+s g | — | — | — | — |
| The next case: smart case, case ignored, case | `case_mode` | ⏳ | Ctrl+s Ctrl+c<br>Ctrl+s c | — | — | — | — |
| Smart case: case counts once a capital is typed | `case_smart` | ⏳ | Ctrl+s a | — | — | — | — |
| Ignore case | `case_ignore` | ⏳ | Ctrl+s i | — | — | — | — |
| Match case | `case_match` | ⏳ | Ctrl+s m | — | Alt+letter of the check box | — | — |

## Completion list (`completion`, Insert mode)

Under a path field, or over the command line, after a Tab or a Shift+Tab that found several matches, or Ctrl+d, in Insert mode, as vim's command-line completion with defaults.vim's 'wildmenu' and `wildmode=longest:full,full` ([ADR 0125](adr/0125-the-list-of-completions-filters-as-it-is-typed.md), [ADR 0129](adr/0129-tab-puts-in-the-start-the-matches-share.md)): the Tab puts in the start the matches share, and none is chosen; each move puts a match in the field at once, the first Tab or Down the first, on the command line the entry under the panel's cursor where it is one of them, the first Shift+Tab or Up the last, round through what was typed, without the start shared, as in vim; the list shows as a column, as vim's pop-up menu ('wildoptions' pum) shows them, with its keys: Up and Down go through the matches, and Left and Right complete in the directory above and in the one chosen. Tab keeps the only match left. The list matches by the start of the names, as vim and bash do, or as fzf does, best first, with smart case first, as the keys after Ctrl+s in it switch (`search_input`, [ADR 0128](adr/0128-the-list-of-completions-matches-as-a-field-that-searches.md)): what was typed goes back in the field, and the list matches it again; where nothing matches, it stays and says so, for the next switch ([ADR 0161](adr/0161-a-switch-that-nothing-matches-keeps-the-list-of-completions.md)). Ctrl+y keeps the match, or where none is chosen the one Tab would put in, Enter what is in the field, and Ctrl+e and Esc put back what was typed, closing the list and staying in the field, in Insert mode. Ctrl+d puts back what was typed too and lists its directory again, the list staying until the names come ([ADR 0127](adr/0127-tab-goes-round-a-combo-box-and-ctrl-d-lists-in-place.md)). Keys it does not bind go to the field: its edits filter the list, with none chosen, and close it where nothing matches, or on the command line in another word; the others close it with the match in the field, and Ctrl+c closes the dialog or the command line, as in vim; Alt and a letter are the dialog's, as in the field. Over the command line the list falls back to `command_line`. ranger has no list: Tab and Shift+Tab put the next and the previous choice in the console's line.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| The next match in the field; the only one left, kept, and the list closed | `complete` | ⏳ | Tab<br>Ctrl+i | — | — | — | Tab |
| The next match in the field; after the last, what was typed | `down` | ⏳ | Ctrl+n<br>Down | — | — | Alt+j<br>Down<br>Ctrl+n | — |
| The match before in the field; before the first, what was typed | `up` | ⏳ | Shift+Tab<br>Ctrl+p<br>Up | — | — | Alt+k<br>Up<br>Ctrl+p | Shift+Tab |
| As many matches down as the list shows | `page_down` | ⏳ | PgDn | — | — | — | — |
| As many matches up as the list shows | `page_up` | ⏳ | PgUp | — | — | — | — |
| Complete in the directory above the one listed, as vim's pop-up menu | `complete_parent` | ⏳ | Left | — | — | — | — |
| Complete in the directory chosen, as vim's pop-up menu; where the text names no directory, close the list and move the cursor | `complete_into` | ⏳ | Right | — | — | — | — |
| Keep the match, or where none is chosen the one Tab puts in, and close the list | `accept_completion` | ⏳ | Ctrl+y | — | — | Tab | — |
| Keep the text and close the list; the next Enter confirms the dialog if OK is enabled, or runs the command on the command line | `confirm` | ⏳ | Enter<br>Ctrl+m | — | — | — | — |
| Put back what was typed, and close the list | `cancel_completion` | ⏳ | Ctrl+e<br>Esc<br>Ctrl+[ | — | — | Ctrl+c | — |
| Put the choice in the field and run it | — | ⏳ | — | — | — | Enter | — |

## List of a combo box (`combo_box`, Normal mode)

The list of the choices of a combo box, open under the box in a dialog or the Configuration dialog, after Space, Alt and the letter of the box, or a click on it, as Far's combo boxes open their list ([ADR 0057](adr/0057-combo-boxes.md)). It has the keys until it closes, as a menu: it falls back to `global` only, and the line of the mode says Combo box. Moving its cursor does not change the choice; Enter takes the row under it. Tab and Shift+Tab move it round, from the last row to the first, as in the list of completions ([ADR 0127](adr/0127-tab-goes-round-a-combo-box-and-ctrl-d-lists-in-place.md)). A count moves as many rows, or to that row with g g and G. Alt and the letter of a choice takes it, where its choices have letters, as the algorithms of f # do; other Alt keys do nothing. A box of marks, as Options of the search of a tree, checks any of its items: Space, Alt and the letter of a row, or a click checks it or takes its check, the list staying open, Enter or a click outside takes the marks, and Esc leaves them as they were ([ADR 0162](adr/0162-the-search-of-a-tree-checks-the-arguments-of-its-walk-in-a-box-of-marks.md)). mc has no combo box: its dialogs set one of a few choices with radio buttons. yazi and ranger ask their questions in their input boxes and console.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| One row up | `up` | ⏳ | k<br>Up<br>Ctrl+p | — | Up | — | — |
| One row down | `down` | ⏳ | j<br>Down<br>Ctrl+n | — | Down | — | — |
| One row down, from the last to the first | `next_field` | ⏳ | Tab<br>Ctrl+i | — | — | — | — |
| One row up, from the first to the last | `prev_field` | ⏳ | Shift+Tab | — | — | — | — |
| One page up | `page_up` | ⏳ | Ctrl+b<br>PgUp | — | PgUp | — | — |
| One page down | `page_down` | ⏳ | Ctrl+f<br>PgDn | — | PgDn | — | — |
| The first row; with a count, that row | `home` | ⏳ | g g<br>Home | — | Home | — | — |
| The last row; with a count, that row | `end` | ⏳ | G<br>End | — | End | — | — |
| Take the choice under the cursor, or the marks checked, and close the list | `confirm` | ⏳ | Enter<br>Ctrl+m | — | Enter | — | — |
| Take the choice under the cursor; or check it, or take its check | `toggle` | ⏳ | Space | — | — | — | — |
| Close the list, keeping the choice or the marks it had | `cancel` | ⏳ | Esc<br>Ctrl+[<br>Ctrl+c<br>q<br>F10 | — | Esc | — | — |
| Take a choice by its letter, or check it (noc: Alt and the letter) | — | ⏳ | — | — | — | — | — |

## Viewer (`viewer`, Normal mode)

In a panel in Normal mode, g f, f g, or F3 opens the viewer. Ctrl+\\ opens it on the log. The viewer falls back to `global`. yazi has no viewer: it previews the file under the cursor beside the list. The ranger column has the keys of its pager, which shows files, the output of commands, and the log. Ctrl+f and Ctrl+b turn the page with vim's overlap: two rows when five or more fit, one when four fit, none in a smaller window. Space does the same as Ctrl+f. u and d scroll half a page, as in less. Unlike vim's, every key down stops with the end of the text at the bottom, where a dimmed line marks it; the help stops there too. Lines cut show `«` and `»` where they go on past the screen, as vim's 'listchars' `precedes` and `extends`, and the z keys scroll them as vim's do; wrapped lines start each row after the first with `»`, as vim's 'showbreak'; the F-key bar shows F2 as `Unwrap` while lines wrap, and `Wrap` while they are cut. The keys down read the next part of a large file when they reach the end of what is held, and the keys up read a part dropped before. G and End immediately show the last available lines with `(MORE)` or `(EOF)`. At `(MORE)` the viewer then reads on to the end automatically, jumping straight to the last part if the end is far away. A slow read shows a dialog, whose keys are those of `dialog` (Esc stops it). e, F4, g x, and R do what they do in the panels, to the file viewed, in every viewer but one of text that noc holds, such as checksums ([ADR 0080](adr/0080-the-viewer-edits-opens-and-follows-its-file.md)).

Only the viewer of f c has g S and F6 (`Raw` or `Parsed`) and Ctrl+w v and F8 (`Split` or `Unsplit`), and only when there are differences to show. From raw text, F6 restores the previous formatted view and F8 always opens two columns ([ADR 0175](adr/0175-f-d-shows-what-differs-in-the-viewer.md)).

When f c or R compares directories, Enter on **Send to background** in the Diff dialog gives the keys to the viewer. Scroll, change wrapping and switch views while differences arrive. Press f j to see the current progress again. Esc in the dialog asks before aborting. Esc in the viewer closes it and stops the comparison ([ADR 0181](adr/0181-f-d-compares-trees-through-the-vfs.md)).

In every viewer `!` and `:` open the command line of the active panel. Its directory and host are where `!command` and `:!command` run, even when the viewer shows a file elsewhere. Esc or the end of the command returns to the same place in the viewer ([ADR 0180](adr/0180-the-command-line-opens-in-the-viewer.md)).

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| One line up | `up` | ✅ | k<br>Ctrl+y<br>Up<br>Ctrl+p | Up<br>k<br>y<br>Insert<br>Ctrl+p | Up | — | Up<br>k<br>Ctrl+p |
| One line down | `down` | ✅ | j<br>Ctrl+e<br>Down<br>Ctrl+n<br>Enter<br>Ctrl+m | Down<br>j<br>e<br>Enter<br>Delete<br>Ctrl+n | Down | — | Down<br>j<br>Ctrl+n<br>Enter |
| One page up with vim's overlap | `page_up` | ⏳ | Ctrl+b<br>PgUp | PgUp<br>Alt+v | PgUp | — | PgUp<br>p<br>Ctrl+b |
| One page down with vim's overlap | `page_down` | ⏳ | Ctrl+f<br>PgDn<br>Space | PgDn<br>Ctrl+v | PgDn | — | PgDn<br>n<br>Ctrl+f |
| Half a page up | `half_page_up` | ✅ | Ctrl+u<br>u | u | — | — | Ctrl+u<br>u |
| Half a page down | `half_page_down` | ✅ | Ctrl+d<br>d | d | — | — | Ctrl+d<br>d |
| The start of the file | `home` | ✅ | g g<br>Home | Home<br>A1<br>g<br>Ctrl+Home<br>Ctrl+PgUp<br>Alt+< | Home<br>Ctrl+Home | — | Home<br>g |
| The end of the file | `end` | ✅ | G<br>End | End<br>C1<br>G<br>Ctrl+End<br>Ctrl+PgDn<br>Alt+> | End<br>Ctrl+End | — | End<br>G |
| One column left, when lines are cut (ranger: four) | `left` | ✅ | h<br>Left | Left<br>h | Left | — | Left<br>h |
| One column right, when lines are cut, until the end of the longest line on screen is at the right edge (ranger: four) | `right` | ⏳ | l<br>Right | Right<br>l | Right | — | Right<br>l |
| A column left, when lines are cut, as vim's zh; with a count, that many | `scroll_left` | ⏳ | z h<br>z Left | — | — | — | — |
| A column right, when lines are cut, as vim's zl and as far as l; with a count, that many | `scroll_right` | ⏳ | z l<br>z Right | — | — | — | — |
| Half the screen left, when lines are cut, as vim's zH | `scroll_half_left` | ⏳ | z H | — | — | — | — |
| Half the screen right, when lines are cut, as vim's zL | `scroll_half_right` | ⏳ | z L | — | — | — | — |
| The start of the lines, when they are cut, as vim's zs | `scroll_start` | ⏳ | z s | — | — | — | — |
| The end of the longest line on screen at the right edge, when lines are cut, as vim's ze | `scroll_end` | ⏳ | z e | — | — | — | — |
| Wrap long lines, or cut them | `toggle_wrap` | ✅ | F2 | F2 | F2 | — | — |
| Show the raw output of f c or return to the previous formatted view (mc: raw or parsed file) | `toggle_raw` | ⏳ | g S<br>F6 | F8 | — | — | — |
| What f c compared, side by side, or one below the other again, as vim's Ctrl+w v splits a window in two columns (mc: its viewer of Ctrl+x Ctrl+d is always side by side) | `toggle_split` | ⏳ | Ctrl+w v<br>F8 | — | — | — | — |
| Edit the file in the editor at the line on top, after a question for one that looks binary or is large, and view it again after, as less's v (Far: in its own editor) | `edit` | ⏳ | e<br>F4 | — | F6 | — | E |
| Open the file with the programs of the desktop (`open`, `xdg-open`), as vim's gx; local files only | `system_open` | ⏳ | g x | — | — | — | — |
| Reload the file at the end if `(EOF)` is visible, otherwise at the current position; or repeat `f c` at the current position | `reload` | ⏳ | R | — | — | — | — |
| The next file, as vim-unimpaired's ] f: of the panel it was viewed from, whose cursor goes along, of the files the search of a tree found, or of the directory of the log; with a count, that many (mc, Far: of the panel) | `next_file` | ⏳ | ] f | Ctrl+f | Numpad+ | — | — |
| The file before, likewise | `prev_file` | ⏳ | [ f | Ctrl+b | Numpad- | — | — |
| Follow the end of the file as it grows, as tail -f and less's F; again, or a move up, stops | `follow` | ⏳ | F | — | — | — | — |
| Show the Diff dialog while comparing directories | `jobs` | ⏳ | f j | — | — | — | — |
| Open the command line for a shell command | `shell` | ✅ | ! | — | — | — | — |
| Open the command line for a command of noc | `command` | ✅ | : | — | — | — | — |
| Help | `help` | ✅ | g ?<br>F1 | F1 | F1 | — | — |
| Close the viewer | `quit` | ✅ | q<br>Esc<br>Ctrl+[<br>Ctrl+c<br>F3<br>F10 | F3<br>F10<br>q<br>Esc | F10<br>F3<br>Numpad5<br>Esc | — | Esc<br>q<br>Q<br>i<br>F3 |
| A whole page up, as less's b | — | 🚫 | — | b<br>Backspace<br>Ctrl+h | — | — | b |
| A whole page down, as less's Space and f | — | 🚫 | — | Space<br>f | — | — | f<br>Space |
| F1…F10 on terminals without function keys | — | 🚫 | — | Esc, then 1…9, 0 | — | — | — |
| Wrap type (by chars/words) | — | ⏳ | — | — | Shift+F2 | — | — |
| Hex/code mode | — | ⏳ | — | F4 | F4 | — | — |
| Select mode (text/code/dump) | — | ⏳ | — | — | Shift+F4 | — | — |
| Go to position | — | ⏳ | — | F5 | Alt+F8 | — | — |
| Search | — | ⏳ | — | F7<br>/<br>? (backward) | F7 | — | — |
| Continue search forward | — | ⏳ | — | Ctrl+s | Shift+F7<br>Space | — | — |
| Continue search backward | — | ⏳ | — | Ctrl+r | Alt+F7 | — | — |
| Continue search in chosen direction | — | ⏳ | — | Shift+F7<br>n | — | — | — |
| Temporarily reverse search direction | — | ⏳ | — | N | — | — | — |
| Format/Unformat | — | ⏳ | — | F9 | — | — | — |
| Code page | — | ⏳ | — | Alt+e | F8 (OEM/ANSI)<br>Shift+F8 (menu) | — | — |
| 20 columns left / right | — | ⏳ | — | Ctrl+Left / Ctrl+Right (10 columns) | Ctrl+Left / Ctrl+Right | — | — |
| Leftmost / rightmost column | — | ⏳ | — | Ctrl+a / Ctrl+e | Ctrl+Shift+Left / Ctrl+Shift+Right | — | — |
| Shift characters/bytes (dump, code) | — | ⏳ | — | — | Ctrl+Left / Ctrl+Right | — | — |
| Bytes per line −1 / +1 (code) | — | ⏳ | — | — | Alt+Left / Alt+Right | — | — |
| Bytes per line to nearest multiple of 16 (code) | — | ⏳ | — | — | Ctrl+Alt+Left / Ctrl+Alt+Right | — | — |
| Set bookmark | — | ⏳ | — | m<br>0…9, then m | RightCtrl+0…9<br>Ctrl+Shift+0…9 | — | — |
| Go to bookmark | — | ⏳ | — | r<br>0…9, then r | LeftCtrl+0…9 | — | — |
| Return to previous position | — | ⏳ | — | — | Alt+Backspace<br>Ctrl+z | — | — |
| Ruler | — | ⏳ | — | Alt+r | — | — | — |
| User screen | — | ⏳ | — | Ctrl+o | Ctrl+o<br>Ctrl+Alt+Shift (temporarily) | — | — |
| Go to file in panel | — | ⏳ | — | — | Ctrl+F10 | — | — |
| Plugin commands | — | ⏳ | — | — | F11 | — | — |
| View and edit history | — | ⏳ | — | Alt+E | Alt+F11 | — | — |
| Far window size | — | ⏳ | — | — | Alt+F9 | — | — |
| Viewer settings | — | ⏳ | — | — | Alt+Shift+F9 | — | — |
| Functional key bar | — | ⏳ | — | — | Ctrl+b | — | — |
| Status line | — | ⏳ | — | — | Ctrl+B | — | — |
| Scrollbar | — | ⏳ | — | — | Ctrl+s | — | — |
| Copy selection | — | ⏳ | — | — | Ctrl+Insert<br>Ctrl+c | — | — |
| Clear selection | — | ⏳ | — | — | Ctrl+u | — | — |
| Select text manually | — | ⏳ | — | — | Shift+Click | — | — |

## Lists (`list`, Normal mode)

The keys that the windows listing items to choose from share, in Normal mode, after Esc in their filter, where they all start ([ADR 0036](adr/0036-lists-open-in-insert-mode.md)): the location menu, the tab menu, the zoxide window, the workspaces, the command history, and the list of the key hints fall back to it, then to `global`, and their sections list only the keys they add. Keys that nothing binds do nothing: no digit or letter picks an item. The rows scroll as the panels' do, as vim's window, headings among them. `/` types in the filter, or the keywords of the zoxide window, in Insert mode again, as it starts quick search in the panels, and Esc there comes back with the filter kept. Keys never go to it alone; the help lists its keys with each of those windows, with what Enter takes there. The mc column has the keys of mc's lists, such as its histories and its hotlist; the far column, those of Far's menus; the yazi column, those of its pick window, which asks for the program to open files with. None of them has modes: their keys are here, not under Insert mode. No key shows the whole row under the cursor, as `K` does a name in a panel: the lists whose rows hold more than they show have it under their rows
([ADR 0041](adr/0041-lists-always-show-the-whole-row.md),
[ADR 0071](adr/0071-the-tab-menu-and-the-zoxide-window-show-no-whole-row.md)).

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Previous item | `up` | ⏳ | k<br>Up<br>Ctrl+p | Up<br>Ctrl+p | Up | k<br>Up | — |
| Next item | `down` | ⏳ | j<br>Down<br>Ctrl+n<br>Ctrl+j | Down<br>Ctrl+n | Down | j<br>Down | — |
| One page up | `page_up` | ⏳ | Ctrl+b<br>PgUp | PgUp<br>Alt+v | — | — | — |
| One page down | `page_down` | ⏳ | Ctrl+f<br>PgDn | PgDn<br>Ctrl+v | — | — | — |
| Half a page up | `half_page_up` | ⏳ | Ctrl+u | — | — | — | — |
| Half a page down | `half_page_down` | ⏳ | Ctrl+d | — | — | — | — |
| First item | `home` | ⏳ | g g<br>Home | Home<br>A1<br>Alt+< | — | — | — |
| Last item | `end` | ⏳ | G<br>End | End<br>C1<br>Alt+> | — | — | — |
| Type in the filter again, in Insert mode | `quick_search` | ⏳ | / | — | Ctrl+Alt+f<br>RightAlt | — | — |
| Take the item, as the window's section says | `confirm` | ⏳ | Enter<br>Ctrl+m | Enter | Enter | Enter | — |
| Close the window | `cancel` | ⏳ | Esc<br>Ctrl+[<br>Ctrl+c<br>q<br>F10 | Esc<br>F10<br>Ctrl+g | Esc | Esc<br>Ctrl+[<br>Ctrl+c | — |
| F1…F10 on terminals without function keys, in the windows that bind them | — | 🚫 | — | Esc, then 1…9, 0 | — | — | — |

## Lists (`list`, Insert mode)

The filter takes text, in Insert mode, as every list opens and after `/`: characters are text, and the windows fall back to `list`, then to `input`, whose keys edit the filter, then to `global`. So does the search of the help, after `/` there, where Up and Down mark the line found before and the next, and Enter goes to it ([ADR 0130](adr/0130-the-help-searches-in-a-filter-over-it.md)), and so do the filters of the windows of checksums and of the search of a tree, after `/` there. Home and End go to the start and the end of the filter here, and to the first and the last item in Normal mode. Ctrl+r types the text of a register, as in a text field. The filter searches, so `search_input` goes before them: Ctrl+s and a letter, or a click on a glyph at the end of the filter, which brings the keys back to it from the rows. Esc goes back to the rows with the filter kept, and Ctrl+c closes the window. mc, Far, and yazi have no modes in their lists: their keys are under Normal mode.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Previous item | `up` | ⏳ | Up<br>Ctrl+p | — | — | — | — |
| Next item | `down` | ⏳ | Down<br>Ctrl+n | — | — | — | — |
| One page up | `page_up` | ⏳ | PgUp | — | — | — | — |
| One page down | `page_down` | ⏳ | PgDn | — | — | — | — |
| Take the item, as the window's section says | `confirm` | ⏳ | Enter<br>Ctrl+m<br>Ctrl+y | — | — | — | — |
| Back to the rows, with the filter kept | `normal_mode` | ⏳ | Esc<br>Ctrl+[ | — | — | — | — |
| Close the window | `cancel` | ⏳ | Ctrl+c<br>F10 | — | — | — | — |

## Location menu (`location_menu`, Normal mode)

g l, or Ctrl+x g l for the other panel: the home directory, the volumes, and the hosts, under their headings, centered over both panels. It falls back to `list`, whose Enter opens the place in the panel, or, on the last row of a group that shows only its first places, shows the rest. The viewer of F3 opens in front of the menu, which is there again once it closes. The far column has the keys of Far's menus, its drive menu among them.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| View the ssh_config that defines the host under the cursor, from its Host line | `view` | ⏳ | g f<br>F3 | — | — | — | — |
| Edit the settings of the host under the cursor | `edit_host` | ⏳ | e<br>F4 | — | — | — | — |
| Disconnect the host under the cursor, or stop connecting to it | `disconnect` | ⏳ | d d<br>F8 | — | Delete | — | — |
| Read the volumes and hosts again | `reload` | ⏳ | R | — | Ctrl+r | — | — |
| Lock filter | — | ⏳ | — | — | Ctrl+Alt+l | — | — |
| Shift all items by 1 position | — | ⏳ | — | — | Alt+Left<br>Alt+Right | — | — |
| Shift selected item by 1 position | — | ⏳ | — | — | Alt+Shift+Left<br>Alt+Shift+Right | — | — |
| Shift all items by 20 positions | — | ⏳ | — | — | Ctrl+Alt+Left<br>Ctrl+Alt+Right | — | — |
| Shift selected item by 20 positions | — | ⏳ | — | — | Ctrl+Shift+Left<br>Ctrl+Shift+Right | — | — |
| Align all items left / right | — | ⏳ | — | — | Alt+Home / Alt+End | — | — |
| Align selected item left / right | — | ⏳ | — | — | Alt+Shift+Home / Alt+Shift+End | — | — |
| Fixed menu columns | — | ⏳ | — | — | Shift+F5 | — | — |

## Location menu (`location_menu`, Insert mode)

As it opens, and after `/`, its filter takes text. It falls back to `list`, then to `input`, then to `global`; F3, F4, and F8 still view the ssh_config of the host under the cursor, edit it, and disconnect it.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| View the ssh_config that defines the host under the cursor, from its Host line | `view` | ⏳ | F3 | — | — | — | — |
| Edit the settings of the host under the cursor | `edit_host` | ⏳ | F4 | — | — | — | — |
| Disconnect the host under the cursor, or stop connecting to it | `disconnect` | ⏳ | F8 | — | — | — | — |

## Tab menu (`tab_menu`, Normal mode)

t /, whose filter takes text as it opens, as `/` searches, or Ctrl+x t / for the other panel: the tabs of the panel, centered over both panels as the location menu is, under a title that names no side. It falls back to `list`, whose Enter shows the tab in the panel; d d and F8 close the tab under the cursor, as they delete a workspace, and the menu stays open; with a count, 3d d closes three, as vim's deletes three lines, and so do d d in the location menu, the workspaces, and the history. mc, Far, yazi, and ranger have no menu of tabs.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Close the tab under the cursor; the last one stays | `close_tab` | ⏳ | d d<br>F8 | — | — | — | — |

## Tab menu (`tab_menu`, Insert mode)

As it opens, and after `/`, its filter takes text. It falls back to `list`, then to `input`, then to `global`.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Close the tab under the cursor; the last one stays | `close_tab` | ⏳ | F8 | — | — | — | — |

## zoxide window (`jump`, Normal mode)

g z, or Ctrl+x g z for the other panel: the directories that zoxide ranks but the panel's own, over the panel. It opens in Insert mode, as every list does, its keywords taking text, as z takes them in a shell; Esc goes to the rows, in Normal mode, where `/` types again and Esc closes it. It binds no keys of its own, in either mode: it falls back to `list`, whose Enter opens the directory in the panel, and, while the keywords take text, to `input` too.

## Workspaces window (`workspaces`, Normal mode)

t w, or F9 → Window → Workspace list…, the workspaces in the order of their names. It falls back to `list`, whose Enter restores the workspace: it replaces the tabs of both panels. a and F7 (Save as) add one, as A and F7 add a directory in the panels; W and F2 (Replace) save the tabs in place of the one under the cursor after a question, as t W saves them in the panels and F2 saves in mc's editor; r and F6 rename the workspace, and d d and F8 delete it.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Save the tabs of both panels as a new workspace | `save_workspace` | ⏳ | a<br>F7 | — | — | — | — |
| Save the tabs of both panels in place of the workspace, once asked | `replace_workspace` | ⏳ | W<br>F2 | — | — | — | — |
| Rename the workspace | `move` | ⏳ | r<br>F6 | — | — | — | — |
| Delete the workspace | `delete` | ⏳ | d d<br>F8 | — | — | — | — |

## Workspaces window (`workspaces`, Insert mode)

As it opens, and after `/`, its filter takes text. It falls back to `list`, then to `input`, then to `global`; its F-keys still act: F7 adds a workspace, and F2, F6, and F8 save in place of, rename, and delete the one under the cursor.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Save the tabs of both panels as a new workspace | `save_workspace` | ⏳ | F7 | — | — | — | — |
| Save the tabs of both panels in place of the workspace, once asked | `replace_workspace` | ⏳ | F2 | — | — | — | — |
| Rename the workspace | `move` | ⏳ | F6 | — | — | — | — |
| Delete the workspace | `delete` | ⏳ | F8 | — | — | — | — |

## Pull-down menu (`pull_down`, Normal mode)

F9 or g m; Shift+F9 or g M, on the command that ran from it last. It falls back to `global`. h, j, k, and l move, as the arrows do, g g and G go to the first and the last command and stay there, as vim's do, and Alt and the highlighted letter of a menu open it, and of a command run it; mc's menus take the letter alone. Alt and a letter that nothing has do nothing, as in dialogs, which take their letters the same way.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| The command above | `up` | ⏳ | k<br>Up<br>Ctrl+p | Up<br>Ctrl+p | — | — | — |
| The command below | `down` | ⏳ | j<br>Down<br>Ctrl+n | Down<br>Ctrl+n | — | — | — |
| The menu to the left | `left` | ⏳ | h<br>Left<br>Shift+Tab | Left<br>Ctrl+b | — | — | — |
| The menu to the right | `right` | ⏳ | l<br>Right<br>Tab<br>Ctrl+i | Right<br>Ctrl+f | — | — | — |
| The first command | `home` | ⏳ | g g<br>Home<br>Ctrl+b<br>PgUp | Home<br>Alt+<<br>Ctrl+a | — | — | — |
| The last command | `end` | ⏳ | G<br>End<br>Ctrl+f<br>PgDn | End<br>Alt+><br>Ctrl+e | — | — | — |
| Open the menu, or run the command | `confirm` | ⏳ | Enter<br>Ctrl+m<br>Ctrl+y | Enter | — | — | — |
| Close the menu, then the menu bar | `cancel` | ⏳ | Esc<br>Ctrl+[<br>Ctrl+c<br>q<br>F9<br>F10 | Esc<br>F10<br>Ctrl+g | — | — | — |
| Open a menu or run a command by its letter (noc: Alt and the letter) | — | ⏳ | — | Letter | — | — | — |

## Command line (`command_line`, Insert mode)

`i`, `!`, and `:` open it, in Insert mode, as vim's command line: Esc closes it, and Ctrl+f goes to Normal mode, in place of vim's window of the command line, after which Esc leaves Insert mode, as in that window; Ctrl+c and F10 close it in any mode. Ctrl+o runs one command of Normal mode, then Insert mode comes back. Tab completes the word before the cursor as vim's :! does with `wildmode=longest:full,full`, with the completion list, as does Shift+Tab ([ADR 0129](adr/0129-tab-puts-in-the-start-the-matches-share.md)), and Ctrl+d lists its matches, as Ctrl+Space does. It falls back to `input`, whose Home and End go to the start and the end of the line here and whose Ctrl+u deletes to the start, then to `global`; other keys, but characters, do nothing. Ctrl+j arrives as LF where Enter arrives as CR, so it starts a new line in every terminal; Shift+Enter does where the terminal speaks the kitty keyboard protocol. In mc and Far the command line is always under the panels, so their keys here are pressed in the panels. yazi asks for a shell command in an input box (; and : in the panels), and ranger's console (: and !) is its command line. The keys of their input lines that noc lacks, such as the clipboard, are under `input`, as are yazi's modes.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| The line above; from the first line, the command before in the history of the panel's host | `up` | ✅ | Up | — | — | Up | Up |
| The line below; from the last line, the command after in the history | `down` | ✅ | Down | — | — | Down | Down |
| The start of the line, as on vim's command line | `text_start` | ✅ | Ctrl+b | — | — | — | — |
| The end of the line, as on vim's command line | `text_end` | ⏳ | Ctrl+e | — | — | — | — |
| A new line in the command; Shift+Enter where the terminal speaks the kitty keyboard protocol | `new_line` | ✅ | Ctrl+j<br>Shift+Enter | — | — | — | — |
| Normal mode, to edit the command with vim's keys | `normal_mode` | ⏳ | Ctrl+f | — | — | — | — |
| The command before in the history of the panel's host | `older_command` | ✅ | Ctrl+p | Alt+p<br>Ctrl+Down | Ctrl+e | Ctrl+p | Ctrl+p |
| The command after in the history of the panel's host | `newer_command` | ✅ | Ctrl+n | Alt+n<br>Ctrl+Up | Ctrl+x | Ctrl+n | Ctrl+n |
| One command of Normal mode, then Insert mode again | `normal_once` | ⏳ | Ctrl+o | — | — | — | — |
| Complete the word before the cursor, as vim's :! does: the first as a command of $PATH, the others as files, escaped for the shell; on a host, files there | `complete` | ⏳ | Tab<br>Ctrl+i<br>Shift+Tab | Alt+Tab | — | — | Tab<br>Shift+Tab |
| List the matches of the word before the cursor, putting none in; typing filters them. In the list, put back what was typed and list them again | `list_completions` | ⏳ | Ctrl+d<br>Ctrl+Space | — | Ctrl+Space | — | — |
| Run the command; after a \\ at the end of the line, a new line | `confirm` | ✅ | Enter<br>Ctrl+m | Enter | Enter | Enter | Enter<br>Ctrl+j |
| Close the command line; after Ctrl+f, leave Insert mode for Normal mode, as in vim's window of the command line | `cancel` | ⏳ | Esc<br>Ctrl+[ | — | Esc | Esc Esc | Esc<br>Ctrl+g |
| Close the command line, in any mode | `abort` | ⏳ | Ctrl+c<br>F10 | — | — | Ctrl+c | Ctrl+c |
| Edit the command in the editor, until a key of vim's is chosen for it | — | ⏳ | — | — | — | — | — |
| Insert current file name | — | ⏳ | — | Alt+Enter<br>Ctrl+Enter | Ctrl+j<br>Ctrl+Enter | — | — |
| Insert file name from passive panel | — | ⏳ | — | — | Ctrl+Shift+Enter | — | — |
| Insert full name of current file | — | ⏳ | — | Ctrl+Shift+Enter | Ctrl+f | — | — |
| Insert full file name from passive panel | — | ⏳ | — | — | Ctrl+; | — | — |
| Insert UNC file name (active / passive) | — | ⏳ | — | — | Ctrl+Alt+f / Ctrl+Alt+; | — | — |
| Insert tagged files of current panel | — | ⏳ | — | Ctrl+x t | — | — | — |
| Insert tagged files of other panel | — | ⏳ | — | Ctrl+x Ctrl+t | — | — | — |
| Insert current panel path | — | ⏳ | — | Ctrl+x p<br>Alt+a | Ctrl+Shift+[ | — | — |
| Insert other panel path | — | ⏳ | — | Ctrl+x Ctrl+p<br>Alt+A | Ctrl+Shift+] | — | — |
| Insert left / right panel path | — | ⏳ | — | — | Ctrl+[ / Ctrl+] | — | — |
| Insert UNC path of left / right panel | — | ⏳ | — | — | Ctrl+Alt+[ / Ctrl+Alt+] | — | — |
| Insert UNC path of active / passive panel | — | ⏳ | — | — | Alt+Shift+[ / Alt+Shift+] | — | — |
| Insert character literally (quote); noc: Ctrl+v, under `input` | — | ⏳ | — | Ctrl+q | — | — | — |
| Clear command line | — | ⏳ | — | — | Ctrl+y | — | — |
| Select block in command line | — | ⏳ | — | Shift+Left<br>Shift+Right<br>Shift+Home<br>Shift+End<br>Ctrl+Shift+Left<br>Ctrl+Shift+Right | Alt+Shift+Left<br>Alt+Shift+Right<br>Alt+Shift+Home<br>Alt+Shift+End | — | — |

## Command line (`command_line`, Normal mode)

After Ctrl+f: the keys of `input` in Normal mode edit the command, and it falls back to them, then to `global`. k and j go through the lines of the command, then the history, and q : opens the window of the command history, as in vim; Esc closes the command line. The yazi column has the keys of its input boxes in normal mode.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| The line above; from the first line, the command before in the history of the panel's host | `up` | ⏳ | k<br>Up | — | — | k | — |
| The line below; from the last line, the command after in the history | `down` | ⏳ | j<br>Down | — | — | j | — |
| The command history | `command_history` | ⏳ | q : | Alt+h | Alt+F8 | — | — |
| Run the command; after a \\ at the end of the line, a new line | `confirm` | ⏳ | Enter<br>Ctrl+m | — | — | — | — |
| Close the command line | `cancel` | ⏳ | Esc<br>Ctrl+[<br>Ctrl+c<br>F10 | — | — | — | — |

## Command line (`command_line`, Visual mode)

Text selected in the command. j and k go through its lines, but not the history; it falls back to `input` in Visual mode, whose Esc goes back to Normal mode, then to `global`.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| The line above, in the same column, as vim's k; not into the history | `up` | ⏳ | k<br>Up | — | — | — | — |
| The line below, in the same column, as vim's j; not into the history | `down` | ⏳ | j<br>Down | — | — | — | — |
| Run the command | `confirm` | ⏳ | Enter<br>Ctrl+m | — | — | — | — |
| Close the command line | `cancel` | ⏳ | Ctrl+c<br>F10 | — | — | — | — |

## Command history (`command_history`, Normal mode)

q : in the panels, and on the command line in Normal mode. It falls back to `list`, whose Enter puts the command on the command line without running it, as Ctrl+Enter does in Far. Far's rows are those of its history menus.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| The commands of the panel's host, or of all hosts | `next_field` | ✅ | Tab<br>Ctrl+i | — | — | — | — |
| Remove the command from the history | `delete` | ⏳ | d d<br>F8 | Delete<br>d | Shift+Delete | — | — |
| Re-run command / open item | — | ⏳ | — | — | Enter | — | — |
| Run in separate window | — | ⏳ | — | — | Shift+Enter | — | — |
| Run as administrator | — | ⏳ | — | — | Ctrl+Alt+Enter | — | — |
| Folder history menu: go to on passive panel | — | ⏳ | — | — | Ctrl+Shift+Enter | — | — |
| Clear history | — | ⏳ | — | Shift+Delete<br>D | Delete | — | — |
| Lock/unlock item | — | ⏳ | — | — | Insert | — | — |
| Refresh (remove unavailable) | — | ⏳ | — | — | Ctrl+r (view and folder history) | — | — |
| Copy item to clipboard | — | ⏳ | — | — | Ctrl+c<br>Ctrl+Insert | — | — |
| View history menu: open in editor | — | ⏳ | — | F4 | F4 | — | — |
| View history menu: open in viewer | — | ⏳ | — | F3 | F3<br>Numpad5 | — | — |
| Command history menu: additional info | — | ⏳ | — | — | F3 | — | — |

## Command history (`command_history`, Insert mode)

As it opens, and after `/`, its filter takes text. It falls back to `list`, then to `input`, then to `global`; Tab and F8 still switch the hosts and remove the command.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| The commands of the panel's host, or of all hosts | `next_field` | ⏳ | Tab<br>Ctrl+i | — | — | — | — |
| Remove the command from the history | `delete` | ⏳ | F8 | — | — | — | — |

## Search of a whole tree (`find`, Normal mode)

f / in a panel, or F9 → Search → Find text…: ripgrep searches the files under the panel's directory, local or on a host, for the text of the first field, Pattern, among those the globs of the second, Glob, let through, again as either changes, or either switches how it matches or whether case counts; with no text it lists the files. It is a dialog: two fields, the rows, and the buttons Go to result, View, Edit, Refresh, and Cancel, the same in either tab, as in the results of mc's Find File, which, as Far's Find file, asks for a mask and a text in a dialog first. Its other mode, Files and dirs, the first tab in its title, `Find · Text · rg ═╡ 1 fd │ 2 rg ╞`, finds files and directories by name with fd, and Go to result opens a directory; f f, or F9 → Search → Find files and dirs…, opens the dialog in it. There its fields are Pattern, the same text, and Exclude, globs fd leaves out, separated by spaces, which each tab keeps apart from the Glob of the other ([ADR 0160](adr/0160-by-name-the-search-of-a-tree-takes-fds-pattern-and-excludes.md)). Alt+1 and Alt+2 show either tab from anywhere, while typing too, and so do Ctrl+PgDn and Ctrl+PgUp, g t and g T in Normal mode, from `dialog`, and a click on a tab ([ADR 0156](adr/0156-tabs-in-the-title-of-a-window.md)). Its focus on the rows or a button, it falls back to `dialog`, whose motions move the cursor of the rows while they have the focus, and Tab leaves them; Enter and Space on a row go to it. Enter in a field or on Options goes to the rows while they show any, in Normal mode, as mc's and Far's Find File show what they found after Enter; rows that have the focus and show none once a search ends leave it to Pattern, typing ([ADR 0166](adr/0166-enter-in-a-field-of-the-search-of-a-tree-goes-to-the-rows.md)). F3 and F4 work wherever the focus is; g f and e view and edit too where the focus is not on a field, as in the panels. In the field of the text, Ctrl+s and a letter take it as it is or as a regular expression, by name as a shell pattern too (Ctrl+s g), and switch its case (`search_input`); in the field of the globs, shell patterns, they switch their case, all alike, which in Exclude, where fd tells case apart, they cannot. Each field opens as it was last, at first in `ui.default_search_mode` (fzf is regex there) and smart case, and the glyphs at the end of the field say which; elsewhere they do nothing. Alt and the letters of the dialog act on its elements, as in every dialog. Wherever the focus is, `/` types in a filter over the rows, as in the lists and the help; in a field, from Normal mode, or after Ctrl+o in Insert mode, where `/` is text (`find_input`). The filter narrows what was found without searching again, as the help's search narrows the help: a line shows with its file, and a file whose path matches with all its lines ([ADR 0152](adr/0152-the-search-of-a-tree-filters-what-it-found.md)). It shows while it has the keys or text, and keeps its text for the next search; the count over the buttons then says how many of all it shows, `1 of 3 lines in 1 of 2 files`. It matches as it is or as a regular expression, as the help's search, with smart case, and opens as it was last. yazi's s and S find with fd and rg, and show the result as a directory of its own.

Go to result, View and Edit require a current result, even while the previous search's rows still show. View and Edit, including F3 and F4, require a file. A tab switch keeps focus on a button while it stays enabled. If the new tab has a directory selected, focus moves from View or Edit to Go to result. Refresh (Alt+r) still works with no results. Refreshing with R or Alt+r from a result button moves the focus to the rows, so R can refresh again.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Filter what was found, in Insert mode: a line shows with its file | `quick_search` | ⏳ | / | — | — | — | — |
| View the file, from the line | `view` | ⏳ | g f<br>F3 | F3 | F3 | — | — |
| Edit the file, at the line | `edit` | ⏳ | e<br>F4 | F4 | F4 | — | — |
| Search again, as Refresh does | `reload` | ⏳ | R | Again | New search | — | — |
| Half a page up | `half_page_up` | ⏳ | Ctrl+u | — | — | — | — |
| Half a page down | `half_page_down` | ⏳ | Ctrl+d | — | — | — | — |
| The files found in a panel | — | ⏳ | — | Panelize | Panel (F2) | — | — |

## Search of a whole tree (`find`, Insert mode)

While the filter of the rows takes text. It falls back to `list`, then to `input`, then to `global`: characters and the keys of text fields edit the filter, Up and Down move the cursor of the rows, Enter activates Go to result on the row under the cursor, Esc goes back to the rows, with the filter kept while it has text, and Ctrl+c closes the dialog. F3 and F4 still view and edit the file of the row, Ctrl+PgDn and Ctrl+PgUp switch the tabs of the title, the filter taking text on, and Tab and Shift+Tab leave the filter for the rows under it and for the field of the files, as in the window of checksums. While it shows, the filter is a stop of the focus of its own, before the rows: Tab and Shift+Tab come to it in Insert mode, and so does a click on it, which puts its cursor at the character clicked on, from anywhere in the dialog; rows that show none are no stop, and Tab goes past them; a click on a row takes the keys back to the rows ([ADR 0153](adr/0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md)). `search_input` goes before it: Ctrl+s and a letter take the filter as it is or as a regular expression and switch its case.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| View the file, from the line | `view` | ⏳ | F3 | F3 | F3 | — | — |
| Edit the file, at the line | `edit` | ⏳ | F4 | F4 | F4 | — | — |
| The next tab in the title, fd or rg, the filter taking text on | `next_tab` | ⏳ | Ctrl+PgDn | — | — | — | — |
| The previous tab in the title, the filter taking text on | `prev_tab` | ⏳ | Ctrl+PgUp | — | — | — | — |
| Leave the filter for the rows under it, or past them while none shows | `next_field` | ⏳ | Tab<br>Ctrl+i | — | — | — | — |
| Leave the filter for the field of the files | `prev_field` | ⏳ | Shift+Tab | — | — | — | — |

## Search of a whole tree (`find_input`, Insert and Normal mode)

A field of the dialog, which opens typing in its text. It falls back as the text fields of dialogs do: to `dialog_input`, then to `input`, then to `dialog`, then to `global`. In the field of the text, `search_input` goes before it. `/` is text in Insert mode, and in Normal mode types in the filter of the rows, as off the fields; Ctrl+o / reaches it from Insert mode, as Ctrl+o runs one command of Normal mode.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Filter what was found, in Normal mode: a line shows with its file | `quick_search` | ⏳ | / | — | — | — | — |
| View the file, from the line | `view` | ⏳ | F3 | F3 | F3 | — | — |
| Edit the file, at the line | `edit` | ⏳ | F4 | F4 | F4 | — | — |

## Checksums (`checksums`, Normal mode)

The window that `f #` shows when it ends, for several files: their checksums in a list under a filter, which shows only after `/` or while it has text, as in the search of a tree ([ADR 0154](adr/0154-the-filter-of-the-window-of-checksums-folds.md)), and under them, apart, the whole checksum of the file under the cursor, then the buttons Copy checksum, Copy all lines, View all, Save all…, and OK
([ADR 0058](adr/0058-the-window-of-checksums-filters-and-views-them.md),
[ADR 0061](adr/0061-a-picker-is-a-part-of-a-dialog.md)). It opens on the rows, which have the focus, and falls back to `dialog`: there the motions move the cursor of the rows and stop at the first and the last, and Left, Right, and Tab go on to the buttons, Shift+Tab to the filter over them while it shows; on the buttons the motions go through them and back to the rows, and Tab from the last to the filter while it shows. Once the filter hides every row, Tab and the motions go past them. Enter and Space press the button with the focus, or Copy checksum on a row; Alt and the letter of a button press it, as in every dialog. `/` types in the filter from anywhere, as in the lists, and so does a click on it, at the character clicked on ([ADR 0153](adr/0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md)). F3 shows every line in the viewer, as `sha256sum` prints them, and the window comes back when it closes. One file, or two compared, have no list: their window is a dialog, whose motions move the focus of the buttons, as in every dialog. One file offers Copy checksum, Save…, and OK; a comparison offers Copy first checksum, Copy all lines, and OK. mc and Far have no checksums; yazi and ranger neither.

Copy checksum and Copy first checksum require the selected or first file's checksum. Enter on a skipped row does nothing. Copy all lines, View all (F3) and saving require at least one computed checksum and include those hidden by the filter.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Type in the filter again, in Insert mode | `quick_search` | ⏳ | / | — | — | — | — |
| View the checksums, every line as sha256sum prints them | `view` | ⏳ | F3 | — | — | — | — |
| Half a page up | `half_page_up` | ⏳ | Ctrl+u | — | — | — | — |
| Half a page down | `half_page_down` | ⏳ | Ctrl+d | — | — | — | — |

## Checksums (`checksums`, Insert mode)

While its filter takes text. It falls back to `list`, then to `input`, then to `global`. F3 views all computed checksums if there are any. Tab moves to the rows under the filter, or to the first enabled button if the filter hides every row. Shift+Tab moves to the last button.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| View the checksums, every line as sha256sum prints them | `view` | ⏳ | F3 | — | — | — | — |
| Leave the filter for the rows under it, or past them while none shows | `next_field` | ⏳ | Tab<br>Ctrl+i | — | — | — | — |
| Leave the filter for the last button | `prev_field` | ⏳ | Shift+Tab | — | — | — | — |

## Key hints list (`key_hints`, Normal and Insert mode)

Ctrl+k: every key sequence of what is under the list, whole, after the keys typed, one row for each command, over everything, the dialogs too. It binds no keys of its own: it falls back to `list`, whose Enter closes it and runs the command under the cursor where the keys went before, with the count and the register typed before Ctrl+k, and whose Esc closes it; Ctrl+k there does nothing. Commands that need another key, such as Ctrl+/ and `f` in a text field, show but do not run. It opens with its filter taking text, in Insert mode, as `/` has it again, which falls back to `list`, then to `input`, then to `global`; Esc there goes to the rows. The rows show under the names of their groups, as Navigation and Files in the panels, and those of a context without groups under its name, as Everywhere, in the order of the keymap; the headings go while the filter ranks the rows best first, as fzf does, and when every row shown is under one. mc, Far, yazi, and ranger have no such list.

## Output of commands (`user_screen`, Normal mode)

The terminal's own screen, with the output of commands, in place of the panels. It falls back to nothing, `global` neither: only the keys that bring the panels back do anything: Enter and q, as the prompt under the output that vim's g < shows takes them, g <, Esc, and Ctrl+c. mc and Far show it and hide it with Ctrl+o.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Back to the panels | `cancel` | ⏳ | g <<br>Enter<br>Ctrl+m<br>q<br>Esc<br>Ctrl+[<br>Ctrl+c | Ctrl+o | Ctrl+o | — | — |

## Mouse

Not in the keymap: a press acts on what is under it. yazi and ranger take the mouse only in the panel, its columns, and its tabs, and ranger in its pager too; neither has a double click.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Move the cursor to a row, activate the panel | — | ⏳ | Click | Click | Click | Click | Click |
| Open the row (as Enter) | — | ⏳ | Double click | Double click | Double click<br>Middle click | Right click | Right click |
| Mark the row, cursor stays on it | — | ⏳ | Right click | Right click | Right click | — | — |
| Scroll a panel or the viewer | — | ⏳ | Wheel | Wheel | Wheel | Wheel | Wheel |
| Press an F key | — | ⏳ | Click on the F-key bar | Click on the button bar | Click on the key bar | — | — |
| Show a tab | — | ⏳ | Click on the tab | — | — | Click on the tab | Click on the tab |
| Open a menu of the menu bar / run a command | — | ⏳ | Click | Click | Click | — | — |
| Close the menu bar | — | ⏳ | Click outside it | Click outside it | Click outside it | — | — |
| Dialog: press a button, switch a check box, open the list of a combo box | — | ⏳ | Click | Click | Click | — | — |
| List of a combo box: take a choice / close it as it was (a box of marks: check a row / take the marks) | — | ⏳ | Click on a row / Click outside it | — | Click on a row / Click outside it | — | — |
| Dialog: put the cursor in a text field | — | ⏳ | Click | Click | Click | — | — |
| Switch how a field that searches matches, as Ctrl+s Ctrl+s, or its case, as Ctrl+s c: quick search, a filter, a field of a dialog, the list of completions | — | ⏳ | Click on the glyph of the way, or of the case, at the end of the field, or at the right end of the bottom line of the list | — | — | — | — |
| Menu or list in a window: move the cursor / open the row | — | ⏳ | Click / Double click | Click / Double click | Click / Click in a menu, Double click in a dialog's list | — | — |
| Close a menu or the list of completions | — | ⏳ | Click outside it | Click outside a menu | Click outside it | — | — |
| Scroll a menu, a list, the list of a combo box, or the help | — | ⏳ | Wheel | Wheel (not the help) | Wheel | — | — |
| Scroll a dialog's message that does not fit the screen | — | ⏳ | Wheel | — | — | — | — |
| Scroll bar of a panel, a list, a menu, a window, the viewer: a step of the wheel / a page | — | ⏳ | Click on an arrow / Click on the track | — | Click on an arrow / Click on the track | — | — |
| Scroll bar: scroll to where the thumb is dragged | — | ⏳ | Drag the thumb | — | Drag the thumb | — | — |
| Back / forward in the directory history | — | ⏳ | — | Click on < / > in the panel's frame | — | Back button / Forward button | — |
| Go up to a directory on the left, on the row clicked | — | ⏳ | — | — | — | Click in the parent column | Click in the parent column |
| Enter the directory previewed, on the row clicked | — | ⏳ | — | — | — | Click in the preview | Click in the preview |
| Scroll the preview | — | ⏳ | — | — | — | Wheel on the preview | Wheel on the preview of a file |
| The next / previous directory beside this one | — | ⏳ | — | — | — | — | Wheel on the parent column |
| The next / previous tab | — | ⏳ | — | — | — | — | Wheel on the tab bar |
| Go to a directory of the path in the title bar | — | ⏳ | — | — | — | — | Click on it |
| Scroll five times as far | — | ⏳ | — | — | — | — | Ctrl+Wheel |
| Resize the columns | — | ⏳ | — | — | — | Drag a border of the list | — |

## Editor (mc, Far)

noc edits files in an external editor: `edit.editor`, else `$VISUAL` or `$EDITOR`.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Character left / right | — | ⏳ | — | Left / Right | Left / Right | — | — |
| Character left without wrapping to previous line | — | ⏳ | — | — | Ctrl+s | — | — |
| Line up / down | — | ⏳ | — | Up / Down | Up / Down | — | — |
| Word left / right | — | ⏳ | — | Ctrl+Left / Ctrl+Right | Ctrl+Left / Ctrl+Right | — | — |
| Scroll screen up / down | — | ⏳ | — | Ctrl+Up / Ctrl+Down | Ctrl+Up / Ctrl+Down | — | — |
| Page up / down | — | ⏳ | — | PgUp / PgDn | PgUp / PgDn | — | — |
| Beginning / end of line | — | ⏳ | — | Home / End | Home / End | — | — |
| Beginning of file | — | ⏳ | — | Ctrl+Home<br>Alt+< | Ctrl+Home<br>Ctrl+PgUp | — | — |
| End of file | — | ⏳ | — | Ctrl+End<br>Alt+> | Ctrl+End<br>Ctrl+PgDn | — | — |
| Beginning / end of screen | — | ⏳ | — | Ctrl+PgUp / Ctrl+PgDn | Ctrl+n / Ctrl+e | — | — |
| Delete character | — | ⏳ | — | Delete<br>Ctrl+d | Delete | — | — |
| Delete character left | — | ⏳ | — | Backspace<br>Ctrl+h | Backspace | — | — |
| Delete line | — | ⏳ | — | Ctrl+y | Ctrl+y | — | — |
| Delete to end of line | — | ⏳ | — | Ctrl+k | Ctrl+k | — | — |
| Delete word left | — | ⏳ | — | Alt+Backspace | Ctrl+Backspace | — | — |
| Delete word right | — | ⏳ | — | Alt+d | Ctrl+t<br>Ctrl+Delete | — | — |
| Block selection | — | ⏳ | — | Shift+cursor keys<br>Ctrl+Shift+cursor keys<br>F3 (start, then end) | Shift+cursor keys<br>Ctrl+Shift+cursor keys | — | — |
| Vertical block | — | ⏳ | — | Alt+cursor keys<br>Shift+F3 (start, then end) | Alt+cursor keys (not on the numpad)<br>Alt+Shift+cursor keys<br>Ctrl+Alt+cursor keys (not on the numpad) | — | — |
| Select all text | — | ⏳ | — | — | Ctrl+a | — | — |
| Clear selection | — | ⏳ | — | — | Ctrl+u | — | — |
| Copy block to clipboard | — | ⏳ | — | Ctrl+Insert (to mcedit.clip) | Ctrl+Insert<br>Ctrl+c | — | — |
| Paste from clipboard | — | ⏳ | — | Shift+Insert | Shift+Insert<br>Ctrl+v | — | — |
| Cut to clipboard | — | ⏳ | — | Shift+Delete | Shift+Delete<br>Ctrl+x | — | — |
| Append block to clipboard | — | ⏳ | — | — | Ctrl+Numpad+ | — | — |
| Delete block | — | ⏳ | — | F8 | Ctrl+d | — | — |
| Copy block to cursor position | — | ⏳ | — | F5 | Ctrl+p (persistent blocks) | — | — |
| Move block to cursor position | — | ⏳ | — | F6 | Ctrl+m (persistent blocks) | — | — |
| Indent block left / right | — | ⏳ | — | — | Alt+u / Alt+i | — | — |
| Format the paragraph | — | ⏳ | — | Alt+p | — | — | — |
| Help | — | ⏳ | — | F1 | F1 | — | — |
| Save | — | ⏳ | — | F2 | F2 | — | — |
| Save as | — | ⏳ | — | Shift+F2<br>Ctrl+F2 | Shift+F2 | — | — |
| New file | — | ⏳ | — | Ctrl+n | Shift+F4 | — | — |
| Switch to viewer | — | ⏳ | — | — | F6 | — | — |
| Search | — | ⏳ | — | F7 | F7 | — | — |
| Replace | — | ⏳ | — | F4 | Ctrl+F7 | — | — |
| Continue search/replace forward / backward | — | ⏳ | — | Shift+F7 (search, forward)<br>Shift+F4 (replace, forward) | Shift+F7 / Alt+F7 | — | — |
| Code page | — | ⏳ | — | Alt+e | F8 (OEM/ANSI)<br>Shift+F8 (select) | — | — |
| Go to line and position | — | ⏳ | — | Alt+l | Alt+F8 | — | — |
| Far window size | — | ⏳ | — | — | Alt+F9 | — | — |
| Editor settings | — | ⏳ | — | — | Alt+Shift+F9 | — | — |
| Quit | — | ⏳ | — | F10<br>Esc | F10<br>F4<br>Esc | — | — |
| Save and quit | — | ⏳ | — | — | Shift+F10 | — | — |
| Locate file in panel | — | ⏳ | — | — | Ctrl+F10 | — | — |
| Plugin commands | — | ⏳ | — | — | F11 | — | — |
| View and edit history | — | ⏳ | — | Alt+E | Alt+F11 | — | — |
| Undo | — | ⏳ | — | Ctrl+u | Alt+Backspace<br>Ctrl+z | — | — |
| Redo | — | ⏳ | — | Alt+r | Ctrl+Z | — | — |
| Lock editing | — | ⏳ | — | — | Ctrl+l | — | — |
| User screen | — | ⏳ | — | Ctrl+o | Ctrl+o<br>Ctrl+Alt+Shift (temporarily) | — | — |
| Treat next key as character code | — | ⏳ | — | Ctrl+q | Ctrl+q | — | — |
| Set bookmark | — | ⏳ | — | Alt+k (on the line, or off) | RightCtrl+0…9<br>Ctrl+Shift+0…9 | — | — |
| Go to bookmark | — | ⏳ | — | Alt+j (next)<br>Alt+i (previous) | LeftCtrl+0…9 | — | — |
| Insert current panel file name | — | ⏳ | — | — | Shift+Enter | — | — |
| Insert passive panel file name | — | ⏳ | — | — | Ctrl+Shift+Enter | — | — |
| Insert full name of edited file | — | ⏳ | — | — | Ctrl+f | — | — |
| Functional key bar | — | ⏳ | — | — | Ctrl+b | — | — |
| Status line | — | ⏳ | — | — | Ctrl+B | — | — |
| Record macro | — | ⏳ | — | Ctrl+r (start/stop) | Ctrl+.<br>Ctrl+Shift+. (special mode) | — | — |
| Run macro | — | ⏳ | — | The key assigned to it | — | — | — |

## Directory tree (mc, Far)

mc's directory tree, from the Command menu, and Far's tree panel, Ctrl+t in the panels.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Rescan directory (Far: the whole tree) | — | ⏳ | — | Ctrl+r<br>F2 | Ctrl+r | — | — |
| Forget directory from tree | — | ⏳ | — | F3 | — | — | — |
| Static/dynamic navigation | — | ⏳ | — | F4 | — | — | — |
| Copy / move directory | — | ⏳ | — | F5 / F6 | — | — | — |
| Delete directory | — | ⏳ | — | F8<br>Delete | — | — | — |
| Search next match | — | ⏳ | — | Ctrl+s<br>Alt+s | Ctrl+Enter | — | — |
| The next / previous branch on the same level | — | ⏳ | — | — | Numpad+ / Numpad- | — | — |
| Delete last search character | — | ⏳ | — | Ctrl+h<br>Backspace | — | — | — |
| Help | — | ⏳ | — | F1 | — | — | — |
| Exit without changing directory | — | ⏳ | — | Esc<br>F10 | — | — | — |

## Diff viewer (mc)

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Help | — | ⏳ | — | F1 | — | — | — |
| Save changes | — | ⏳ | — | F2 | — | — | — |
| Edit left file | — | ⏳ | — | F4 | — | — | — |
| Edit right file | — | ⏳ | — | Shift+F4 | — | — | — |
| Merge current hunk | — | ⏳ | — | F5 (left to right)<br>Shift+F5 (right to left) | — | — | — |
| Search | — | ⏳ | — | F7 | — | — | — |
| Continue search | — | ⏳ | — | Shift+F7 | — | — | — |
| Quit | — | ⏳ | — | F10<br>Esc<br>q<br>Q | — | — | — |
| Hunk status | — | ⏳ | — | Alt+s<br>s | — | — | — |
| Line numbers | — | ⏳ | — | Alt+n<br>l | — | — | — |
| Maximize left panel | — | ⏳ | — | f | — | — | — |
| Equalize panel widths | — | ⏳ | — | = | — | — | — |
| Shrink right / left panel | — | ⏳ | — | > / < | — | — | — |
| Tab size | — | ⏳ | — | 2, 3, 4, 8 | — | — | — |
| Swap panels | — | ⏳ | — | Ctrl+u | — | — | — |
| Refresh screen | — | ⏳ | — | Ctrl+r | — | — | — |
| Show command screen | — | ⏳ | — | Ctrl+o | — | — | — |
| Next hunk | — | ⏳ | — | Enter<br>Space<br>n | — | — | — |
| Previous hunk | — | ⏳ | — | Backspace<br>p | — | — | — |
| Go to line | — | ⏳ | — | g<br>G | — | — | — |
| Line down / up | — | ⏳ | — | Down / Up | — | — | — |
| Page up / down | — | ⏳ | — | PgUp / PgDn | — | — | — |
| Beginning of line | — | ⏳ | — | Home | — | — | — |
| Beginning of file | — | ⏳ | — | Ctrl+Home | — | — | — |
| End of file | — | ⏳ | — | Ctrl+End | — | — | — |

## Sort modes menu (Far)

Ctrl+F12 in the panels.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Ascending / descending / invert | — | ⏳ | — | — | + / - / * | — | — |
| Criteria: ascending / descending / invert | — | ⏳ | — | — | + / - / * | — | — |
| Additional criteria | — | ⏳ | — | — | F4 | — | — |
| Criteria: add / remove / replace | — | ⏳ | — | — | Insert / Delete / F4 | — | — |
| Criteria: inherit order from sort mode | — | ⏳ | — | — | = | — | — |
| Criteria: move up / down | — | ⏳ | — | — | Ctrl+Up / Ctrl+Down | — | — |
| Criteria: reset | — | ⏳ | — | — | Ctrl+r | — | — |

## Screen grabber (Far)

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Start | — | ⏳ | — | — | Alt+Insert | — | — |
| Stream/block mode | — | ⏳ | — | — | Space | — | — |
| Move the cursor | — | ⏳ | — | — | Cursor keys<br>Click | — | — |
| Selection | — | ⏳ | — | — | Shift+cursor keys<br>Drag | — | — |
| Resize selected area | — | ⏳ | — | — | Alt+Shift+cursor keys | — | — |
| Move selected area | — | ⏳ | — | — | Alt+cursor keys | — | — |
| Copy to clipboard | — | ⏳ | — | — | Enter<br>Ctrl+Insert<br>Right click<br>Double click | — | — |
| Append to clipboard | — | ⏳ | — | — | Ctrl+Numpad+ | — | — |
| Cancel | — | ⏳ | — | — | Esc | — | — |
| Select whole screen | — | ⏳ | — | — | Ctrl+a | — | — |
| Clear selection | — | ⏳ | — | — | Ctrl+u | — | — |
| Selection horizontally by 10 | — | ⏳ | — | — | Ctrl+Shift+Left / Ctrl+Shift+Right | — | — |
| Selection vertically by 5 | — | ⏳ | — | — | Ctrl+Shift+Up / Ctrl+Shift+Down | — | — |

## Task list (Far)

Ctrl+w in the panels.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Kill task | — | ⏳ | — | — | Delete | — | — |
| Refresh list | — | ⏳ | — | — | Ctrl+r | — | — |
| Window title / module path | — | ⏳ | — | — | F2 | — | — |

## Spot (yazi)

Tab in the panels: what yazi knows of the file under the cursor, in a table.

| Description | Action | Status | noc | mc | far | yazi | ranger |
| ----------- | ------ | :----: | --- | -- | --- | ---- | ------ |
| Close the spot | — | ⏳ | — | — | — | Esc<br>Ctrl+[<br>Ctrl+c<br>Tab | — |
| One line up | — | ⏳ | — | — | — | k<br>Up | — |
| One line down | — | ⏳ | — | — | — | j<br>Down | — |
| The previous file | — | ⏳ | — | — | — | h<br>Left | — |
| The next file | — | ⏳ | — | — | — | l<br>Right | — |
| Copy the cell under the cursor | — | ⏳ | — | — | — | c c | — |
