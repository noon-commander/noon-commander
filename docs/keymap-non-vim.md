# Keys that are not vim's

The keymap is vim's, in its modes, with mc's F-keys ([ADR 0022](adr/0022-vim-modes.md)). This file lists every key of [keymap/preset.rs](../crates/noc/src/tui/keymap/preset.rs) that does not come from vim, and why it is there: the program it comes from, or noc's own reason, and what vim does with the key in that place; which keys of vim's kind do the same; and what the key does in a terminal without the kitty keyboard protocol. [keymap-compare.md](keymap-compare.md) has every key, beside those of mc, Far, yazi, and ranger.

Change this file with the preset: a key that is not vim's gets its row here in the same change, and the row goes with the key; a change of the keys of an action changes its vim-style keys too. The sections follow the preset, one per context and mode, named as in keymap-compare.md, and merged where their keys and reasons are the same; a row has only the keys of its action that are not vim's. Keys are written as `keymap::describe` writes them.

## What counts as vim's

A key is vim's where vim, or nvim, binds it in that mode to the same command, or to what that command is in a list of files:

- Motions move over rows as over lines: `j`, `k`, `G`, `g g`, the arrows, the page keys, Ctrl+d, Ctrl+u, Ctrl+o, and the `z` keys; `/`, `?`, `n`, and `N` search the names, `/` the filter of a list too; `v` and `V` select rows.
- Commands of lines act on rows: `y y` and `Y` copy, as vim's yank lines; `d d` removes a row of a list, as vim's deletes a line; `K` shows the whole name under the cursor, as vim's looks up what is under it; `g x` opens it; `g f` views it, as vim's goes to the file whose name is under the cursor; `!` opens the command line for a shell command, as vim's starts `:.!`; `Z Z` quits.
- Ctrl+w acts on the panels as vim's on windows: Ctrl+w f opens the directory under the cursor in the other panel, as vim's opens the file under it in a new window, and Ctrl+w v shows this directory there, as vim's splits the window on the same file.
- Esc and Ctrl+c leave a mode and give a command up, as in vim, but for Ctrl+c after Ctrl+s in a field that searches, which switches its case, and in noc close what is in front too. Enter takes what was typed, as on vim's command line, or what is under the cursor, as in netrw and the quickfix list; Ctrl+y too in the lists and menus, as in vim's pop-up menu. Ctrl+[ and Ctrl+m are bound wherever Esc and Enter are, and Ctrl+i wherever Tab is but in the panels; they go with those keys here.
- Text fields, quick search, and the command line take the keys of vim's Insert, Normal, and Visual mode, of its command line and the window of it, and of its pop-up menu. Alt and a key stand for Esc and the key, as in nvim, but in dialogs, where Alt and a letter are the dialog's letters ([ADR 0033](adr/0033-letters-in-dialogs.md)).

Every other key is here: keys that vim does not bind, and keys that it binds to something that a listing, a dialog, or a pager has not. These contexts have only vim's keys, and no section: `input` and `rename` in every mode, `completion`, `jump`, `key_hints`, and `user_screen`; the letters of dialogs, which `path_input` and `completion` take too, are under `dialog`. The mouse is not in the keymap ([ADR 0018](adr/0018-mouse-support.md)); keymap-compare.md lists what it does.

## Vim-style keys

The column Vim-style keys says which keys of vim's kind do what the row's keys do, in the same context and mode. Keys of vim's kind are those that vim's Normal mode takes: letters, digits, symbols, and Space; Ctrl and a letter; Esc, Enter, and Backspace; and sequences of them. The F-keys, Tab, the arrows, the page keys, Home, End, Delete, Insert, and Alt with any key, or Shift with one that is not a letter, are not. Ctrl+[, Ctrl+m, and Ctrl+i go with Esc, Enter, and Tab.

- After each key, in brackets, where it comes from: vim, for vim's own keys, which this file lists nowhere else; otherwise the program, or noc, as the key's own row says.
- A row whose keys are all of vim's kind lists them again: they are their own vim-style keys.
- — means none: only the row's keys do it there. Keys that end a mode and act, such as the F-keys in Visual mode and quick search, have none, though Esc or Enter and then a key of the panel do it in two.
- A row with several actions has a line for each key, as the Action column does.

## Without the kitty keyboard protocol

noc asks for the kitty keyboard protocol where the terminal speaks it, and the preset lists the keys of such a terminal ([ADR 0019](adr/0019-shell-command-line.md), [ADR 0022](adr/0022-vim-modes.md)). Elsewhere some keys arrive as others: Ctrl+i as Tab, Ctrl+[ as Esc, Ctrl+m and Shift+Enter as Enter; and an Esc with a key typed quickly after it arrives as Alt and the key. The About section of the help, and `noc debug version`, say which keyboard the terminal has.

The column Without kitty says what a key does there, where that is something else; Same marks the others. A row whose keys differ has a line for each key.

- Ctrl+[ and Ctrl+m are bound wherever Esc and Enter are, so they lose nothing. Ctrl+i is bound wherever Tab is but in the panels; there the keymap drops the bindings of Tab and gives it those of Ctrl+i, so Tab differs only there.
- An Alt key that nothing binds stands for Esc and the key either way, but in dialogs and the pull-down menu, where Alt and a letter are their letters, and an Esc and a quick letter act on what the letter marks. Where an Alt key is bound itself, an Esc and a quick key do what the Alt key does, rather than what Esc and then the key would.

## noc's own groups

The panels group keys of noc's own under a first key, as vim groups its own under `g`, `z`, and Ctrl+w. Each takes a letter whose command in vim works in the text of a line, which a listing has not:

- `t`: the tabs and the workspaces. vim's `t` goes to before a character in the line.
- `o`: the order of the rows, as ranger's sort keys, the hidden names, and, doubled, the Configuration dialog. vim's `o` opens a line below.
- `f`: the file operations. vim's `f` goes to a character in the line. In a panel, `f` groups the file commands in the key hints alongside the searches, links, checksums, and jobs. Most commands keep a familiar letter, as `f r` does for `r`. `f c` compares the entries under both cursors. Two sequences stay unbound: `f d` is reserved for the trash and `f a` for creating a file ([ADR 0187](adr/0187-file-commands-under-f.md)).

## Everywhere (`global`, every mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Ctrl+k | `key_hints` | noc | Ctrl+k (noc) | Same | The keys that can be typed now, in a list, in every mode and every terminal. vim's Normal mode binds no Ctrl+k, and noc has not the digraphs that vim's Insert mode types with it. It arrives as a byte of its own without the kitty keyboard protocol, and is no prefix of tmux or screen. It replaced Alt+/, which an Esc and a quick `/` arrived as, so that Esc then `/` showed the hints rather than start quick search ([ADR 0022](adr/0022-vim-modes.md)). It opens the list at once, as Telescope's `keymaps` picker in nvim does, rather than the strip of which-key, which shows on its own after a key that starts others ([ADR 0092](adr/0092-ctrl-k-lists-the-keys-at-once.md)). |
| Ctrl+/ | `alt` | noc | — | Ctrl+7 also works. crossterm 0.29 reads byte `0x1F` as Ctrl+7. Ctrl+_ may send it too. | Add Alt to the next key when the terminal does not send Alt. Esc still acts at once and `/` starts quick search in a panel. In vim, Ctrl+_ toggles reverse insertion in Insert mode only if `allowrevins` is enabled (off by default). Ctrl+] jumps to a tag in Normal mode and expands an abbreviation in Insert mode ([ADR 0193](adr/0193-ctrl-slash-stands-for-alt.md)). |
| Ctrl+\\<br>Ctrl+4 | `view_log` | noc | — | Same: Ctrl+\\ arrives as Ctrl+4 | The log of this run, from its end, in front of what is open, in every mode. No Ctrl and a letter is free in every mode: Ctrl+b … Ctrl+y are bound, the roadmap leaves Ctrl+a, Ctrl+g, and Ctrl+q to vim's text fields, and Ctrl+z suspends; an Esc and a quick key arrive as Alt and the key; Ctrl+Shift+K arrives as Ctrl+k without the kitty keyboard protocol, and kitty and WezTerm take it for themselves. vim binds Ctrl+\\ only to start Ctrl+\\ Ctrl+n and Ctrl+\\ Ctrl+g, which go to Normal mode, as Esc does here. Raw mode turns off the SIGQUIT that it sends in a shell. Without the protocol Ctrl+\\ sends the byte 0x1C, which crossterm reads as Ctrl+4, and which many terminals send for Ctrl+4, so both are bound; Ctrl+4 is typed alike on every layout, where Ctrl+\\ is hard on some ([ADR 0051](adr/0051-ctrl-x-sends-a-command-to-the-other-panel.md)). |

## Panels (`panel`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| l<br>Right | `enter` | ranger, yazi | Enter (vim); l (ranger, yazi) | Same | Open the directory under the cursor, as in ranger and yazi: a row has no column for vim's l and Right to go to, so they go into the tree. |
| h<br>Left<br>Backspace<br>Ctrl+h | `parent` | ranger, yazi, noc | h (ranger, yazi); Backspace, Ctrl+h (noc) | Same | The parent directory, where h and Left go in ranger and yazi. vim's Backspace and Ctrl+h go left as its h does, so they go up with it; some terminals send Ctrl+h for Backspace. |
| R | `reload` | ranger | R (ranger) | Same | Read the directory again, as ranger's R does. vim's R starts Replace mode, which a listing has not. |
| g m<br>F9 | `pull_down` | noc, mc | g m (noc) | Same | F9 is mc's key for the pull-down menu, labeled Menu in noc. g m is its key among vim's g keys, m for menu; vim's g m goes to the middle of the screen line. |
| g M<br>Shift+F9 | `pull_down_last` | noc, mc | g M (noc) | Same | The menu on the command that ran from it last, as Far's Shift+F10, so that Shift+F9 Enter runs it again; Shift+F9 is mc's key for its menu where it was left. g M goes with g m; vim's g M goes to the middle of the text of the line. |
| Tab | `switch_panel` | mc, Far | Ctrl+w w, Ctrl+w Ctrl+w, Ctrl+w p (vim) | What Ctrl+i does: forward through the jump list | The other panel, as mc's and Far's Tab. Only the kitty keyboard protocol tells it from Ctrl+i, vim's key forward through the jump list, which noc keeps ([ADR 0022](adr/0022-vim-modes.md)). |
| Ctrl+x | `other_panel` | noc | Ctrl+x (noc) | Same | Before a command, as a register goes before it: the command runs in the other panel, which has the keys until it ends, then they come back, as vim's Ctrl+o in Insert mode runs one command of Normal mode ([ADR 0051](adr/0051-ctrl-x-sends-a-command-to-the-other-panel.md)). It takes any command, as if the other panel were active, with its count after it (Ctrl+x 2g t); the line of the mode starts with (^X) while the command has the keys. Esc gives it up, and so does Ctrl+x again. Without it, Tab or Ctrl+w w, the command, and Tab or Ctrl+w w again do the same. x as in crossing over to the other side; vim's Ctrl+x subtracts from the number under the cursor, which a listing has not. Ctrl+w, vim's for windows, cannot lead it, as Ctrl+w f and Ctrl+w v end their sequences. It arrives as a byte of its own without the kitty keyboard protocol too, and is no prefix of tmux or screen. mc's Ctrl+x leads its file commands. noc keeps mc's letters for links and jobs under f: f j lists jobs, while Ctrl+x j moves the cursor down in the other panel. |
| t n<br>t c | `new_tab`<br>`close_tab` | noc | t n (noc)<br>t c (noc) | Same | Group `t`: n for new, c for close. ranger's g n and g c are not bound: vim's g n selects the next match of the search, and vim binds no g c, which nvim comments with ([ADR 0101](adr/0101-t-t-goes-round-the-tabs-and-t-slash-lists-them.md)). |
| t t<br>t T | `next_tab`<br>`prev_tab` | noc | g t (vim); t t (noc); ] t (yazi)<br>g T (vim); t T (noc); [ t (yazi) | Same | Group `t`: vim's g t and g T, with t, so that the group has every key of the tabs; 3t t shows the third tab, as 3g t does ([ADR 0101](adr/0101-t-t-goes-round-the-tabs-and-t-slash-lists-them.md)). yazi makes a new tab with t t, which t n does here. |
| ] t<br>[ t | `next_tab`<br>`prev_tab` | yazi | g t (vim); t t (noc); ] t (yazi)<br>g T (vim); t T (noc); [ t (yazi) | Same | yazi goes through the tabs with ] and [; t says what to go to, as in vim's pairs of ] and [ (] s, ] c). vim binds no ] t; nvim 0.11 goes through tags with it. |
| Alt+1 … Alt+9<br>Alt+0 | `go_to_tab`<br>`last_tab` | ranger, noc | 2g t (vim)<br>— | An Esc and a quick digit show the tab too, rather than give up what is typed and start a count | The tab of the digit, as ranger's Alt+1 … Alt+9 and the browsers' keys; past the last tab nothing, as vim's g t after such a count, where ranger makes a new one. Alt+0, the last tab, as vim's `:tablast`, which has no key. Ctrl+x Alt+2, the other panel's. In Visual mode they keep it in the tab left, which has it again when it shows ([ADR 0066](adr/0066-visual-mode-stays-with-its-tab.md)). vim binds no Alt keys; an Esc and a quick digit arrive as them without the kitty keyboard protocol, and Esc then a count is rare in a listing. |
| t / | `tab_list` | noc | t / (noc) | Same | Group `t`: the tabs of the panel, listed in a menu, as vim's `:tabs` lists them; its filter takes text as it opens, as `/` searches; Ctrl+x t /, the other panel's ([ADR 0101](adr/0101-t-t-goes-round-the-tabs-and-t-slash-lists-them.md)). |
| t w<br>t W | `workspaces`<br>`save_workspace` | noc | t w (noc)<br>t W (noc) | Same | Group `t`: w for workspaces, and W saves one. |
| o o | `configuration` | noc | o o (noc) | Same | Group `o`: all the options, the Configuration dialog, where o h and the sort keys set one each; doubled as y y takes the whole line. vim opens its options with `:options`, which has no key. |
| o h | `toggle_hidden` | noc | o h (noc) | Same | Group `o`, with what the rows show. ranger switches the hidden names with z h, which scrolls the names left here, as vim's does. |
| o n<br>o e<br>o m<br>o s | `sort_by_name`<br>`sort_by_extension`<br>`sort_by_time`<br>`sort_by_size` | ranger | o n (noc)<br>o e (ranger)<br>o m (ranger)<br>o s (ranger) | Same | Group `o`: ranger's sort keys o e, o m, and o s; n for name, where ranger has o b, for basename. |
| Space | `mark` | yazi, ranger | Space (yazi, ranger) | Same | Mark and go down, as in yazi and ranger, leaving v to Visual mode. vim's Space goes right as l does. |
| Shift+Down<br>Shift+Up | `mark`<br>`mark_up` | mc, Far | Space (yazi, ranger)<br>— | Same | Mark and go down or up, as in mc and Far, so that K keeps vim's meaning: the whole name under the cursor ([ADR 0025](adr/0025-marks-of-text-cut-short.md)). vim's Shift+Down and Shift+Up turn the page, as Ctrl+f and Ctrl+b do here. |
| g +<br>g -<br>g \* | `select`<br>`unselect`<br>`invert_marks` | mc | g + (mc)<br>g - (mc)<br>g \* (mc) | Same | mc's +, -, and \*, under g: alone they are vim's line motions and search, which stay unbound rather than mark where a vim user moves. vim's g + and g - go through its undo tree and g \* searches for the word under the cursor, none of which a listing has ([ADR 0022](adr/0022-vim-modes.md)). |
| Shift+F7 | `next_match` | mc, Far | n (vim) | Same | Their key to search again. |
| f /<br>f f | `find_file`<br>`find_names` | noc | f / (noc)<br>f f (noc) | Same | Group `f`: search the files below for text, / as quick search's `/` ([ADR 0027](adr/0027-search-of-a-whole-tree.md)), or find them by name, in the Files and dirs mode of the same dialog, f f as telescope's `<leader>ff` finds files ([ADR 0029](adr/0029-files-and-directories-with-fd.md)). |
| i | `shell` | noc | i (noc); ! (vim) | Same | Open the command line for a shell command, in Insert mode, as typing in mc's panels goes into its command line. vim's i starts Insert mode, which a listing has not; this i starts it where there is text to type. |
| g z | `jump` | noc | g z (noc) | Same | z for zoxide, whose command is z. vim binds no g z. |
| g d | `go_to_dir` | noc | g d (noc) | Same | d for directory: go to one typed as for cd. vim's g d goes to a declaration, which a listing has not. |
| g l | `location_menu` | noc | g l (noc) | Same | The location menu of the panel, its home, volumes, and hosts, as Far's Alt+F1 and Alt+F2 change the drive of a panel ([ADR 0021](adr/0021-location-menu-replaces-the-virtual-root.md)); Ctrl+x g l, the other panel's, and the keys come back ([ADR 0051](adr/0051-ctrl-x-sends-a-command-to-the-other-panel.md)). l for location, beside g d and g z, which also choose where the panel goes. vim binds no g l; ranger's resolves the symlinks of this directory. Alt+F1 and Alt+F2, which desktops take, are not bound ([ADR 0049](adr/0049-menus-of-a-panel-keep-the-active-panel.md)). |
| g s<br>f t | `follow_symlink` | noc | g s, f t (noc) | Same | Go to the directory containing the symlink's target and place the cursor on it ([ADR 0172](adr/0172-links-are-made-in-the-dialog-of-copies.md)). s for symlink, beside g d, g l, and g z, which also choose where the panel goes. t for target, alongside the link commands under f. vim's g s sleeps, which a listing has no use for. yazi follows with g f, which views here, as vim's goes to the file under the cursor, and ranger with g L. |
| f g<br>F3 | `view` | noc, mc | g f (vim); f g (noc) | Same | f g reverses vim's g f to put the viewer under f. F3 is mc's key to view. |
| e<br>f e<br>F4 | `edit` | noc, mc | e, f e (noc) | Same | e for edit, alone or after f, as ranger's E; F4 is mc's. vim's e goes to the end of a word. |
| f o | `system_open` | noc | g x (vim); f o (noc) | Same | o for open: use the desktop's program for each local entry. f x already moves entries. |
| f y<br>F5 | `copy` | noc, mc | Y, y y (vim); f y (noc) | Same | y for yank, as in vim's y y. F5 is mc's key to copy. |
| y p<br>f p<br>Shift+F5 | `duplicate` | noc, mc | y p, f p (noc) | Same | p for put: copy the entry under the cursor beside it under a new name, as vim's y y p puts a copy of a line under it; Shift+F5 is mc's and Far's key for it. vim's y waits for a motion, which p is not, so y p does nothing there. ranger copies the path with y p; paths to the clipboard, when noc has them, take yazi's c keys. |
| x<br>f x<br>F6 | `move` | yazi, noc, mc | x (yazi); f x (noc) | Same | yazi cuts with x to move; noc uses x after f too. F6 is mc's. vim's x deletes the character under the cursor into a register. |
| r<br>f r<br>Shift+F6 | `rename` | yazi, noc, mc | r (yazi); f r (noc) | Same | yazi renames with r, and mc with Shift+F6. vim's r replaces the character under the cursor; r and f r replace the name in its row. |
| A<br>f A<br>F7 | `mkdir` | noc, mc | A, f A (noc) | Same | A adds a directory, alone or after f, as yazi's a adds an entry; F7 is mc's. vim's A appends at the end of the line. |
| d D<br>f D<br>F8 | `delete` | ranger, noc, mc | d D (ranger); f D (noc) | Same | f D takes the capital D of ranger's d D for permanent deletion. F8 is mc's. A lone d waits for what follows, as vim's operator does, and d d is kept for the trash ([roadmap](roadmap.md)). |
| f s<br>f v<br>f l<br>f S | `symlink`<br>`relative_symlink`<br>`hard_link`<br>`edit_symlink` | mc, noc | f s (mc)<br>f v (mc)<br>f l (mc)<br>f S (noc) | Same | Group `f`: mc's Ctrl+x s, Ctrl+x v, and Ctrl+x l, an absolute symlink, a relative one, and a hard link, in the dialog of F5; S for mc's Ctrl+x Ctrl+s, which changes what a symlink holds ([ADR 0172](adr/0172-links-are-made-in-the-dialog-of-copies.md)). |
| f E | `attributes` | noc | f E (noc) | Same | Group `f`: E edits local permissions and ownership in **Attributes…**, while f e edits the file. In vim, f E moves to the next E on the line. |
| f #<br>f c<br>f j | `checksum`<br>`diff`<br>`jobs` | noc, mc | f # (noc)<br>f c (noc)<br>f j (mc) | Same | Group `f`: # for a hash, which mc has not; c for compare, one command for files and directories ([ADR 0175](adr/0175-f-d-shows-what-differs-in-the-viewer.md)), where mc uses Ctrl+x Ctrl+d and Ctrl+x d; and j for jobs, as in mc's Ctrl+x j. |
| g ?<br>F1 | `help` | noc, mc | g ? (noc) | Same | F1 is mc's. ? is ranger's help, and alone vim's search up, so help goes under g, where vim's g ? encodes text in rot13. |
| F10 | `quit` | mc | Z Z (vim) | Same | mc's key to quit. |

## Panels (`panel`, Visual mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Space | `mark` | yazi, ranger | Space (yazi, ranger) | Same | Mark the rows selected, beside the marks already there, and leave Visual mode, as Space marks in Normal mode. |
| f y<br>F5 | `copy` | noc, mc | y (vim); f y (noc) | Same | As in Normal mode, on the rows selected. |
| x<br>f x<br>F6 | `move` | yazi, noc, mc | x (yazi); f x (noc) | Same | As in Normal mode, on the rows selected. vim's x deletes what Visual mode selects. |
| f D<br>F8 | `delete` | noc, mc | d, D, X (vim); f D (noc) | Same | As in Normal mode, on the rows selected. |
| f s<br>f v<br>f l | `symlink`<br>`relative_symlink`<br>`hard_link` | mc | f s (mc)<br>f v (mc)<br>f l (mc) | Same | As in Normal mode, on the rows selected. |
| f E | `attributes` | noc | f E (noc) | Same | As in Normal mode, on the selected local entries. |
| f # | `checksum` | noc | f # (noc) | Same | As in Normal mode, on the rows selected. |
| f o | `system_open` | noc | g x (vim); f o (noc) | Same | As in Normal mode, on the rows selected. |
| F1<br>F3<br>F4<br>Shift+F5<br>Shift+F6<br>F7<br>Shift+F7<br>F9<br>Shift+F9<br>F10 | `help`<br>`view`<br>`edit`<br>`duplicate`<br>`rename`<br>`mkdir`<br>`next_match`<br>`pull_down`<br>`pull_down_last`<br>`quit` | mc | — | Same | mc's F-keys work in Visual mode too ([ADR 0022](adr/0022-vim-modes.md)). These do not act on the rows selected, so they end Visual mode, then do what they do in Normal mode. |
| Tab | `switch_panel` | mc, Far | Ctrl+w w, Ctrl+w Ctrl+w, Ctrl+w p (vim) | Nothing, as Ctrl+i in Visual mode, as in vim | As in Normal mode. Visual mode does not end: the panel left keeps it, as it keeps its cursor, and has it again with the keys ([ADR 0066](adr/0066-visual-mode-stays-with-its-tab.md)). |
| Alt+1 … Alt+9<br>Alt+0 | `go_to_tab`<br>`last_tab` | ranger, noc | — | An Esc and a quick digit show the tab too, rather than leave Visual mode and start a count | As in Normal mode. Visual mode does not end: the tab left keeps it, as it keeps its cursor, and has it again when it shows ([ADR 0066](adr/0066-visual-mode-stays-with-its-tab.md)). |

## Quick search (`quick_search`, Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Up<br>Down<br>PgUp<br>PgDn | `up`<br>`down`<br>`page_up`<br>`page_down` | mc | — | Same | End the search and move in the panel, as in mc. On vim's command line they go through the history. |
| F1<br>F3<br>F4<br>F5<br>Shift+F5<br>F6<br>Shift+F6<br>F7<br>F8<br>F9<br>Shift+F9<br>F10 | `help`<br>`view`<br>`edit`<br>`copy`<br>`duplicate`<br>`move`<br>`rename`<br>`mkdir`<br>`delete`<br>`pull_down`<br>`pull_down_last`<br>`quit` | mc | — | Same | End the search and do what they do in the panel, as in mc ([ADR 0022](adr/0022-vim-modes.md)). |
| Shift+F7 | `next_match` | mc, Far | Ctrl+g (vim) | Same | The next match, with their key to search again. |

## Dialogs and help (`dialog`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Tab<br>Ctrl+i | `next_field` | mc | j, Ctrl+n (vim), but on a list and in the help | Same | The next field or button, as in mc's dialogs. vim's Tab is Ctrl+i, which goes forward through the jump list, which a dialog has not. |
| Shift+Tab | `prev_field` | mc | k, Ctrl+p (vim), but on a list and in the help | Same | The field or button before, as in mc's dialogs. |
| Space | `toggle` | mc | Space (mc) | Same | Switch the check box, open the list of the combo box, or press the button, as in mc's dialogs. vim's Space goes right. |
| q | `cancel` | less, ranger | Esc, Ctrl+c (vim); q (less, ranger) | Same | Close, as q quits less and closes ranger's windows. vim's q records a macro. |
| F10 | `cancel` | mc | Esc, Ctrl+c (vim); q (less, ranger) | Same | Cancel, as in mc's dialogs ([ADR 0022](adr/0022-vim-modes.md)). |
| Alt and a letter | — | Far, mc | g t and g T for tabs; Tab and Shift+Tab for focus, Space to toggle | Esc and a quick letter also act on the element | The highlighted letter focuses a field, switches a check box, opens a combo box, presses a button or shows a tab. Alt leaves the plain letters for vim's keys and text ([ADR 0033](adr/0033-letters-in-dialogs.md)). In every mode, in the text fields too (`dialog_input`, `path_input`, `completion`, `find`, `find_input`), `Context::alt_letters_are_hotkeys` handles the letters. Configuration uses Alt+1 … Alt+9 and Alt+0 for its categories. In Attributes, Alt+e and Alt+r show Selection and Recursive so Alt+1 … Alt+9 remain available for permissions. Alt+w focuses Owner (UID) and Alt+p Group (GID) on either tab. Alt+i and Alt+d focus Files and Directories. Alt+f toggles Follow symlinks, including nested links on Recursive. Alt+m toggles One file system ([ADR 0194](adr/0194-edit-local-permissions.md)). |

During an F4 upload, Alt+a activates Abort or **Stop and recover…**. Esc and F10 ask the same question. In F4 recovery, Alt+e always reopens the copy, even offline. In **Upload not started** and **Upload failed**, Alt+r activates **Retry upload** when connected and Alt+c activates **Connect and upload** when offline. In **Review changes** after another edit or an editor error with saved changes, Alt+u sends the copy to the host. You can also move to a button and press Enter. The same dialog letters work on legacy terminals ([ADR 0190](adr/0190-recover-an-edit-after-a-failed-upload.md)).

Alt+h activates **Show in tab** in both F4 recovery and the quit warning. In the warning it cancels quitting and opens one tab per remaining copy in the other panel. With several copies the button reads **Show in tabs**. Tab to the button and press Enter for the same result.

On an SFTP timeout, **Disconnect** has no letter. Esc or F10 disconnects the host, asking first if it has jobs.

In the list of jobs (f j), focus follows **Pause** and **Resume** as they replace each other. When **Abort** becomes disabled while focused, focus moves to **Show progress**. When the last job finishes, only **OK** takes focus. Alt+s and Alt+a do nothing in the empty list. Enter, Space, Alt+o and Esc close it ([ADR 0192](adr/0192-disabled-dialog-buttons.md)).

While a job is stopping, its progress window ignores Alt+a, Esc and F10. The F10 label is blank and clicking its slot does nothing. F10 still cancels a dialog over the job and keeps the copy in F4 recovery.

Tab and Shift+Tab skip disabled buttons. Their Alt letters do nothing, including Alt+u in host settings without a current directory on that host and Alt+o while a required field is empty. **Go to directory**, workspace names and **Use another name…** also need a character other than whitespace. File paths and selection patterns can consist of spaces alone.

In Find, Alt+g needs a current result; Alt+v and Alt+e need a file. In checksum results, Alt+c needs a checksum to copy. F3 still shows all computed checksums even if the filter hides every row, and does nothing if every file was skipped.

## Help (`help`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Alt and a letter | — | Far, mc | — | Esc and a quick letter arrive as Alt and the letter too, and show its section rather than close the help | Show the section whose letter it is, as the letters of dialogs, `dialog` above, act on their elements, Keys the group chosen last; the text gets the keys, to scroll it ([ADR 0033](adr/0033-letters-in-dialogs.md)). With Alt, so that the plain letters stay the help's keys. Not in the preset: `Context::alt_letters_are_hotkeys` asks for it. |
| b<br>Space<br>f<br>u<br>d | `window_up`<br>`window_down`<br>`window_down`<br>`half_page_up`<br>`half_page_down` | less | b (less)<br>Space, f (less)<br>Space, f (less)<br>Ctrl+u (vim); u (less)<br>Ctrl+d (vim); d (less) | Same | A whole page up or down, and half of one, as in less and ranger's pager. vim's b, Space, f, u, and d go back a word, go right, find a character, undo, and delete, none of which the help has; Space presses no button here. |

## Text fields (`dialog_input`, Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Up<br>Down | `up`<br>`down` | mc, Far | — | Same | The field or button before and after, as in the dialogs of mc and Far. vim's Up and Down in Insert mode go to the line above and below. |
| Tab<br>Ctrl+i<br>Shift+Tab | `next_field`<br>`next_field`<br>`prev_field` | mc | — | Same | As in `dialog`. vim's Tab in Insert mode types a tab. |
| F10 | `cancel` | mc | Ctrl+c (vim) | Same | As in `dialog`. |

## Text fields (`dialog_input`, Visual mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F10 | `cancel` | mc | Ctrl+c (vim) | Same | As in `dialog`. |

## Path fields (`path_input`, Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Shift+Tab | `complete` | noc | — | Same | Complete as Tab: one match goes in; of several, the start they share, and the list shows them with none chosen, in which Shift+Tab then goes on from the last ([ADR 0129](adr/0129-tab-puts-in-the-start-the-matches-share.md)). vim's first Shift+Tab on its command line puts in the last match at once. |
| Ctrl+Space | `list_completions` | Far | Ctrl+d (vim) | Same: terminals send it as NUL, which reads as Ctrl+Space | List the matches with none put in, as Far's Ctrl+Space lists those of its command line ([ADR 0125](adr/0125-the-list-of-completions-filters-as-it-is-typed.md)). vim's Ctrl+Space in Insert mode puts in the text typed last and leaves Insert mode, as Ctrl+@. macOS takes it to switch the input source where that shortcut is on; Ctrl+d does the same in every terminal. |

## Fields that search (`search_input`, Insert and Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Ctrl+s Ctrl+s<br>Ctrl+s s | `search_mode` | noc | Ctrl+s Ctrl+s (noc) | Same | Switch how the field with the focus matches, round through the ways it has: as it is, as fzf does, as a regular expression, or as a shell pattern ([ADR 0030](adr/0030-search-modes.md), [ADR 0045](adr/0045-ctrl-s-switches-the-field-typed-in.md), [ADR 0046](adr/0046-case-and-the-keys-of-search-fields.md)): quick search, the filter of a list while it takes text, the text of the search of a tree, and the pattern of g +; nowhere else, so that two such fields in one dialog never ask which. Ctrl+s leads every switch of the field, as g leads keys of the panels, so that each takes a letter rather than a key of its own: a text field in Insert mode has few keys left that vim does not bind. vim binds no Ctrl+s in Normal mode, in Insert mode, or on its command line; terminals stop their output with it (XOFF), which raw mode turns off, so it arrives, as a byte of its own without the kitty keyboard protocol too. Ctrl+x is vim's to subtract in Normal mode and to start completion in Insert mode, as Ctrl+x Ctrl+f completes file names; Ctrl+Shift+s arrives as Ctrl+s without the protocol, and kitty takes it to paste from the selection. mc's Ctrl+s searches again, which Ctrl+g does here, as on vim's command line. Ctrl+s replaced Alt+r, which an Esc and a quick r arrived as, so that Esc then r switched the mode rather than give the search up and rename ([ADR 0033](adr/0033-letters-in-dialogs.md)). |
| Ctrl+s p<br>Ctrl+s f<br>Ctrl+s r<br>Ctrl+s g | `search_plain`<br>`search_fzf`<br>`search_regex`<br>`search_glob` | noc | Ctrl+s p, f, r, g (noc) | Same | Match as it is, as fzf does, as a regular expression, or as a shell pattern, by its initial, if the field has that way; the key hints show only those it has, and none where it has one alone. |
| Ctrl+s Ctrl+c<br>Ctrl+s c | `case_mode` | noc | Ctrl+s Ctrl+c, c (noc) | Same | Switch whether case counts, round: smart case, case ignored, case. c for case; Ctrl+c too, with Ctrl still held, as Ctrl+s Ctrl+s. vim's Ctrl+c gives a pending command up, so its Ctrl+w Ctrl+c does nothing; after Ctrl+s here, Esc does that. Ctrl+c alone still closes the window or gives up the search, and so does Ctrl+c after Ctrl+s where the field does not search, as a path field without its list of completions; a switch that nothing matches keeps the list, which says so, for the next switch ([ADR 0161](adr/0161-a-switch-that-nothing-matches-keeps-the-list-of-completions.md)). |
| Ctrl+s a<br>Ctrl+s i<br>Ctrl+s m | `case_smart`<br>`case_ignore`<br>`case_match` | noc | Ctrl+s a, i, m (noc) | Same | Smart case (a for auto: case counts once a capital is typed), ignore case, or match case, as ripgrep's `--smart-case`, `--ignore-case`, and `--case-sensitive` name them. vim's `\c` and `\C` say it in the pattern, which a field that takes names as text cannot. |

## List of a combo box (`combo_box`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Tab<br>Ctrl+i<br>Shift+Tab | `next_field`<br>`next_field`<br>`prev_field` | noc | j, Ctrl+n; k, Ctrl+p (vim), but not round | Same | One row on or back, round, as in the list of completions ([ADR 0127](adr/0127-tab-goes-round-a-combo-box-and-ctrl-d-lists-in-place.md)). vim's Tab is Ctrl+i, which goes forward through the jump list, which a list has not. |
| Space | `toggle` | noc, mc | Enter (vim) | Same | Take the choice under the cursor and close the list, as Enter does: Space opened it on the box, so Space again takes what it shows, as the space bar does in the lists of macOS and of browsers ([ADR 0057](adr/0057-combo-boxes.md)). In a box of marks, check the row or take its check, the list staying open, as Space switches a check box in mc's dialogs; Enter takes the marks ([ADR 0162](adr/0162-the-search-of-a-tree-checks-the-arguments-of-its-walk-in-a-box-of-marks.md)). vim's Space goes right, which a list has not. |
| q<br>F10 | `cancel` | less, ranger, mc | Esc, Ctrl+c (vim); q (less, ranger) | Same | Close the list with the choice it had, as in `dialog`; the dialog stays. |
| Alt and a letter | — | Far, mc | — | Esc and a quick letter arrive as Alt and the letter too, and take its choice rather than close the list | Take the choice whose letter is highlighted in the list, or in a box of marks check it or take its check, as the letters of dialogs act on their elements ([ADR 0033](adr/0033-letters-in-dialogs.md)); other Alt keys do nothing. Not in the preset: `Context::alt_letters_are_hotkeys` asks for it. |

## Viewer (`viewer`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Space | `page_down` | less, noc | Ctrl+f (vim) | Same | Page down with the same overlap as Ctrl+f. In less, Space turns a whole page. |
| u<br>d | `half_page_up`<br>`half_page_down` | less | Ctrl+u (vim); u (less)<br>Ctrl+d (vim); d (less) | Same | Half a page up or down, as in the help. |
| F2 | `toggle_wrap` | mc, Far | — | Same | Their key to wrap long lines, or cut them. |
| g S<br>F6 | `toggle_raw` | noc | g S (noc) | Same | S for source: show the raw comparison of f c, including changes to symlink paths and directory entries, or return to the previous formatted view. Vim and Neovim leave g S free; g s sleeps. F6 leaves F8 for the columns. |
| F8 | `toggle_split` | noc | Ctrl+w v (vim) | Same | What f c compared, side by side, or one below the other again, from the F-key bar, as Ctrl+w v ([ADR 0175](adr/0175-f-d-shows-what-differs-in-the-viewer.md)). From raw text it always opens two columns. mc's viewer shows the same file raw or parsed with F8, and Far's in another code page: the same text shown another way. It deletes in the panels, but a viewer has nothing to delete. |
| e<br>F4 | `edit` | noc, mc | e (noc); v (less) | Same | Edit the file viewed, as e and F4 edit a file in the panels, at the line on top, as less's v does ([ADR 0080](adr/0080-the-viewer-edits-opens-and-follows-its-file.md)). less's and mc's e go a line down, as Ctrl+e does here; vim's e goes to the end of a word. mc's and Far's viewers switch to hex with F4, which noc has not. |
| R | `reload` | less, ranger | R (less) | Same | Read the file again, as less's R, and as R reads a directory again in the panels; or repeat `f c`. When `(EOF)` is visible in a file, R shows the new end once, without starting F ([ADR 0183](adr/0183-reloading-a-file-at-its-end.md)). vim's R starts Replace mode, which the viewer has not. |
| ] f<br>[ f | `next_file`<br>`prev_file` | vim-unimpaired | ] f (vim-unimpaired)<br>[ f (vim-unimpaired) | Same | The next file and the one before, as vim-unimpaired's; f says what to go to, as in vim's pairs of ] and [ and as ] t goes through the tabs. vim's own ] f and [ f are an old name of g f. mc goes there with Ctrl+f and Ctrl+b, which turn the page here, as in vim. |
| F | `follow` | less | F (less) | Same | Follow the end of the file as it grows, as less's F and tail -f. vim's F finds a character back in the line, which the viewer has not. |
| f j | `jobs` | noc | f j (noc) | Same | The same keys that list jobs in the panels bring back the Diff dialog after Send to background while the viewer compares directories ([ADR 0181](adr/0181-f-d-compares-trees-through-the-vfs.md)). |
| g ?<br>F1 | `help` | noc, mc | g ? (noc) | Same | As in the panels. |
| q<br>F3<br>F10 | `quit` | less, mc | Esc, Ctrl+c (vim); q (less) | Same | q quits less, mc's viewer, and ranger's pager; vim's q records a macro. F3 and F10 close mc's viewer. |

## Lists (`list`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| q<br>F10 | `cancel` | less, ranger, mc | Esc, Ctrl+c (vim); q (less, ranger) | Same | As in `dialog`; F10 closes mc's lists too. |

## Lists (`list`, Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F10 | `cancel` | mc | Ctrl+c (vim) | Same | As in Normal mode. |

## Location menu (`location_menu`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F3 | `view` | mc | g f (vim) | Same | View the ssh_config that defines the host under the cursor, from its Host line, as F3 views a file. |
| e<br>F4 | `edit_host` | noc, mc | e (noc) | Same | Edit the settings of the host under the cursor, as e and F4 edit a file in the panels ([ADR 0007](adr/0007-typed-host-settings-in-hosts-toml.md), [ADR 0021](adr/0021-location-menu-replaces-the-virtual-root.md)). vim's e goes to the end of a word. |
| F8 | `disconnect` | mc | d d (vim) | Same | Disconnect the host under the cursor, as F8 deletes. |
| R | `reload` | ranger | R (ranger) | Same | Read the volumes and hosts again, as R reads a directory again in the panels. |

## Location menu (`location_menu`, Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F3<br>F4<br>F8 | `view`<br>`edit_host`<br>`disconnect` | mc | — | Same | As in Normal mode, while the filter takes text. |

## Tab menu (`tab_menu`, Normal and Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F8 | `close_tab` | mc | d d (vim), in Normal mode | Same | Close the tab under the cursor, as F8 deletes. |

## Workspaces window (`workspaces`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| a<br>F7 | `save_workspace` | yazi, mc | a (yazi) | Same | Save as adds a workspace with the tabs of both panels, as yazi's a adds an entry and A and F7 add a directory in the panels; F7 is mc's. vim's a appends after the cursor. |
| W<br>F2 | `replace_workspace` | noc, mc | W (noc) | Same | Replace the workspace under the cursor with the tabs of both panels, after a question, as t W saves them in the panels; F2 saves in mc's editor. vim's W goes to the next WORD. |
| r<br>F6 | `move` | yazi, mc | r (yazi) | Same | Rename the workspace, as r and F6 rename in the panels. |
| F8 | `delete` | mc | d d (vim) | Same | Delete the workspace, as F8 deletes files. |

## Workspaces window (`workspaces`, Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F7<br>F2<br>F6<br>F8 | `save_workspace`<br>`replace_workspace`<br>`move`<br>`delete` | mc | — | Same | As in Normal mode, while the filter takes text. |

## Pull-down menu (`pull_down`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Shift+Tab<br>Tab<br>Ctrl+i | `left`<br>`right`<br>`right` | noc | h (vim)<br>l (vim)<br>l (vim) | Same | The menu to the left and the right, as Tab goes through the fields of a dialog. vim's Tab is Ctrl+i, which goes forward through the jump list. |
| q | `cancel` | less, ranger | Esc, Ctrl+c (vim); q (less, ranger) | Same | As in `dialog`. |
| F9<br>F10 | `cancel` | noc, mc | Esc, Ctrl+c (vim); q (less, ranger) | Same | F9 closes the menu, then the menu bar, as Esc does; F10 closes mc's menus. |
| Alt and a letter | — | mc | — | Esc and a quick letter arrive as Alt and the letter too, and run its command rather than close the menu | Open the menu, or run the command, whose letter it is, as mc's menus take the letter alone; with Alt, so that h, j, k, and l stay the motions ([ADR 0022](adr/0022-vim-modes.md)). Not in the preset: `Context::alt_letters_are_hotkeys` asks for it. |

## Command line (`command_line`, Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Ctrl+j<br>Shift+Enter | `new_line` | noc | Ctrl+j (noc) | Same<br>Shift+Enter arrives as Enter, and runs the command | A new line in the command, which may span lines ([ADR 0019](adr/0019-shell-command-line.md)). vim's command line has one line, and its Ctrl+j runs it, as Enter does. Ctrl+j arrives as LF where Enter arrives as CR, so it works in every terminal; Shift+Enter, only with the kitty keyboard protocol. |
| Shift+Tab | `complete` | noc | — | Same | As in `path_input`. |
| Ctrl+Space | `list_completions` | Far | Ctrl+d (vim) | Same: terminals send it as NUL, which reads as Ctrl+Space | As in `path_input`. vim's command line types Ctrl+Space as a character. |
| F10 | `abort` | mc | Ctrl+c (vim) | Same | Close the command line in any mode, as F10 cancels a dialog ([ADR 0022](adr/0022-vim-modes.md)). |

## Command line (`command_line`, Normal and Visual mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F10 | `cancel` | mc | Ctrl+c (vim); Esc (vim), in Normal mode | Same | As in Insert mode. |

## Command history (`command_history`, Normal and Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| Tab<br>Ctrl+i | `next_field` | noc | — | Same | The commands of the panel's host, or of all hosts: the window's one switch, as Tab goes to the next field of a dialog. vim's Tab is Ctrl+i, which goes forward through the jump list. |
| F8 | `delete` | mc | d d (vim), in Normal mode | Same | Remove the command, as F8 deletes. |

## Search of a whole tree (`find`, Normal mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F3 | `view` | mc, Far | g f (vim) | Same | View the file of the row from its line, as in the results of mc's and Far's Find file. |
| e<br>F4 | `edit` | noc, mc, Far | e (noc) | Same | Edit the file of the row at the line, as e edits a file in the panels, and F4 in the results of mc's and Far's Find file. vim's e goes to the end of a word. |
| R | `reload` | ranger, noc | R (ranger) | Same | Search again for what the fields ask, as Refresh does, as R reads the directory again in the panels and the file in the viewer ([ADR 0158](adr/0158-the-search-of-a-tree-has-the-same-buttons-in-both-tabs-and-refresh.md)). Off the fields alone: in a field it stays the field's. vim's R starts Replace mode, which the rows and the buttons have not. |

## Search of a whole tree (`find`, Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F3<br>F4 | `view`<br>`edit` | mc, Far | — | Same | As in Normal mode, while the filter of the rows takes text, whose letters stay text ([ADR 0152](adr/0152-the-search-of-a-tree-filters-what-it-found.md)). |
| Tab<br>Ctrl+i<br>Shift+Tab | `next_field`<br>`next_field`<br>`prev_field` | noc | — | Same | Leave the filter for the rows under it, or past them while none shows, or the field of the files, as Tab goes through the fields of a dialog in the order they show, and as in the window of checksums ([ADR 0153](adr/0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md)). vim's Tab is Ctrl+i, which goes forward through the jump list. |

## Search of a whole tree (`find_input`, Normal and Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F3<br>F4 | `view`<br>`edit` | mc, Far | — | Same | As in `find`, in the fields too, whose letters stay theirs: text, or the keys of a field in Normal mode, rather than g f and e. |

## Checksums (`checksums`, Normal and Insert mode)

| Keys | Action | From | Vim-style keys | Without kitty | Why |
| ---- | ------ | ---- | -------------- | ------------- | --- |
| F3 | `view` | mc | — | Same | View the lines of the checksums, as F3 views a file ([ADR 0058](adr/0058-the-window-of-checksums-filters-and-views-them.md)). |
| Tab<br>Ctrl+i<br>Shift+Tab | `next_field`<br>`next_field`<br>`prev_field` | noc | — | Same | From the filter in Insert mode, Tab moves to the rows, or to the first enabled button if the filter hides every row. Shift+Tab moves to the last button ([ADR 0153](adr/0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md)). vim's Tab is Ctrl+i, which goes forward through the jump list. |
