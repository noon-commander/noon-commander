# Noon Commander interface text, en-US.
#
# Each section below belongs to one module. Message IDs are kebab-case and start with the
# section's prefix; arguments are written { $name }. A text faint in an empty field has an ID
# that ends in -placeholder and starts in lowercase.

## F-key bar (src/tui). Prefix: fkey-. Keep labels short, as mc does: a slot has about
## seven cells in an 80-column terminal.

fkey-help = Help
fkey-view = View
fkey-edit = Edit
# Wraps the long lines in the viewer, which it cuts.
fkey-wrap = Wrap
# Cuts the long lines in the viewer, which it wraps.
fkey-unwrap = Unwrap
# Shows the plain text of the comparison.
fkey-raw = Raw
# Returns from raw text to the previous formatted view.
fkey-parsed = Parsed
# Shows what f c compared side by side, including from raw text.
fkey-split = Split
# Shows what f c compared one below the other again in the viewer, which shows it side by side.
fkey-unsplit = Unsplit
fkey-copy = Copy
fkey-move = RenMov
# Renames a workspace.
fkey-rename = Rename
# Saves the tabs of both panels as a new workspace.
fkey-new = Save as
# Saves the tabs of both panels in place of the workspace under the cursor.
fkey-save = Replace
fkey-mkdir = Mkdir
fkey-delete = Delete
fkey-quit = Quit
# Disconnects the host under the cursor or the one in the SFTP timeout dialog.
fkey-disconnect = Disconn
# Edits the settings of the host under the cursor.
fkey-edit-host = Edit
# Closes a dialog.
fkey-cancel = Cancel
# Opens the pull-down menu.
fkey-pulldown = Menu
# Closes the tab under the cursor in the tab menu.
fkey-close-tab = Close

## The mode keys are typed in, on the line above the F-key bar (src/tui/app), as lualine shows
## it: in capitals, then what kind of window has the keys. Prefix: mode-.

mode-normal = NORMAL
mode-insert = INSERT
mode-visual = VISUAL
mode-visual-line = VISUAL LINE
# After Ctrl+o in Insert mode, for the one command of Normal mode, as vim says it.
mode-insert-once = (insert)
mode-insert-visual = (insert) VISUAL
# While the command that Ctrl+x runs in the other panel has the keys, which then come back:
# the key as vim's showcmd writes it (^X), then the mode.
mode-other = ({ $key }) { $mode }
mode-alt = Alt

## What kind of window has the keys, after the mode on its line (src/tui/app), by the keys
## that work there: INSERT · Dialog, NORMAL · List. The panels go by the mode alone, and quick
## search and the command line take the line. Prefix: window-.

# The name of an entry, edited in its row, r or Shift+F6.
window-rename = Rename
# The windows that list rows to choose from: the location menu, the tab menu, the zoxide window,
# the workspaces, the command history, and the list of the key hints.
window-list = List
# The pull-down menu of F9.
window-menu = Menu
# Every dialog: questions, forms, errors, prompts of ssh, the Configuration dialog, the search
# of a whole tree, the jobs, and the checksums.
window-dialog = Dialog
# The field of a dialog for a path in Insert mode, where Tab completes: Go to directory, F5, F6,
# F7, and Save. In the other modes it is a Dialog.
window-path-field = Path field
# The list of completions under a path field, from the Tab that opens it on.
window-completion = Completion list
# The open list of a combo box, a box with a choice and an arrow in a dialog, which opens a list
# of the others.
window-combo-box = Combo box
window-help = Help
window-viewer = Viewer

## Messages on the line of the mode, in its place until the next key, as vim's on its command
## line (src/tui/app): n or N with no search before, a search that goes on round the end of the
## rows or their start, g x on a host, and where a panel is, Ctrl+g. Prefix: message-.

message-search-none = No previous search
message-search-bottom = search hit BOTTOM, continuing at TOP
message-search-top = search hit TOP, continuing at BOTTOM
# What quick search, n, or N looked for matches no name, as vim's E486.
message-search-not-found = Pattern not found: { $text }
# g x on a host: the programs of the desktop open local files only.
message-open-remote = Only local files open externally
message-attributes-remote = Attributes can only be changed on local files, directories and symlinks
# Ctrl+g in a panel, as vim's: where it is, in quotes, then where the cursor is, as the viewer's
# title writes it: its row, `..` counting as in 5G, of the rows, as a pair, such as 5/42, and how
# far down.
message-panel-info = "{ $place }" { $position } { $percent }%
# The same in a / with no entries: 0/0.
message-panel-empty = "{ $place }" { $position }

## The title of the terminal's window or tab (src/tui/app), with ui.terminal_title. Prefix:
## terminal-.

# Where the active panel is: a directory with ~ for home, or host:path. noc is the program's
# name, not to be translated.
terminal-title = { $place } — noc
# The same while Noon Commander runs as root, or the active panel is on a host as root.
terminal-title-root = [root] { $place } — noc

## Panels (src/tui/panel). Prefixes: panel-, error-.

# Column headers.
panel-name = Name
panel-size = Size
panel-time = Modify time
# The type and permissions, as `ls -l` writes them (`-rw-r--r--`).
panel-mode = Permissions
# The numbers of the owner and its group (`501:20`).
panel-owner = Owner
# The name column's title while the panel is sorted by extension.
panel-name-by-extension = Name, by extension
# The size column of the `..` row and of directories.
panel-up-dir = UP--DIR
panel-dir = DIR
# Quick search, on the line of the mode, as vim's search on its command line: what was typed so
# far, after the key of the search. The glyphs of whether case counts and how it matches (plain,
# fzf, or regex; the keys after Ctrl+s switch them) show at the right end of the line.
panel-search = /{ $text }
# Quick search up the rows, as vim's ?: the same.
panel-search-back = ?{ $text }
# Below the listing: the size of the marked files in bytes, written as the region writes
# numbers, and how many entries are marked.
panel-marked = { $size } B in { $count ->
        [one] { $count } file
       *[other] { $count } files
    }
# On the bottom of a panel's frame at the left: the size of the files shown, such as 12M, and
# how many files and directories are shown.
panel-total = { $size } in { $files ->
        [one] { $files } file
       *[other] { $files } files
    }, { $dirs ->
        [one] { $dirs } dir
       *[other] { $dirs } dirs
    }
# On the bottom of a panel's frame at the right, as in mc: the free space and size of the file
# system that holds the directory, as a pair, such as 212G/460G, and the share that is free.
panel-space = { $space } ({ $percent }%)
# The units after sizes in powers of 1024, from bytes up, as mc writes them: 512B, 78.5K, 12M,
# 3.0G, in panels and a job's window. Each takes one cell, as the size column is narrow.
size-bytes = B
size-kilo = K
size-mega = M
size-giga = G
size-tera = T
size-peta = P
size-exa = E
# A part of a whole, or where something is of all, written the same everywhere: the row under the
# cursor of the rows, 5/42, the free space of a volume of its size, 212G/994G, the files a job has
# done of all, 150/1,000. Where pairs stand in rows, each part comes padded, so that the slashes
# line up: 212G/ 994G over 12.0G/64.0G.
pair = { $first }/{ $second }
# Why something failed, on a line of its own under what failed.
error-not-found = No such file or directory
error-permission-denied = Permission denied
error-already-exists = Already exists
# A copy or a move whose target leads to its source: the same name in another case, where the
# file system ignores case, or a hard link.
error-same-file = It is the source itself
# A path that leads to another file than a job counted or read there, as one an editor saved anew,
# or a directory put in its place since.
error-changed = It is not what the job found there
error-ownership-changed = Ownership changed, but the operation did not finish: { $reason }
error-mode-not-set = Requested permissions: { $requested }. Actual permissions: { $actual }.
# A server without the extension it needs, as hardlink@openssh.com for hard links.
error-unsupported = The SFTP server cannot do this

## The dialog after a failed connection (src/tui/app): Retry tries again, Cancel leaves the
## panels where they were. Prefix: reconnect-. Why it failed goes on a line of its own.

reconnect-title = Connection
reconnect-failed = Cannot connect to { $host }
reconnect-lost = Lost the connection to { $host }
# A command needs the host of an offline panel. Connect reads the directory again.
# Switch to local returns to the tab's last local directory, or home.
reconnect-not-connected = Not connected to { $host }
# The SFTP server of a host has sent nothing for ssh.sftp_timeout_secs, or a multiple of it,
# while requests waited. Its buttons: Reconnect, Wait, Disconnect.
reconnect-silent = { $host } has not answered for { $seconds ->
        [one] { $seconds } second
       *[other] { $seconds } seconds
    }
reconnect-silent-hint =
    Wait if the server is busy, for example closing a large file.
    Reconnect resumes jobs. Disconnect stops them.

## Disconnecting a host that jobs work on (src/tui/app): F8 in the location menu, Disconnect
## host, Cancel after a lost connection, or Disconnect after an SFTP timeout. Yes
## disconnects it and stops them; No, the default, keeps them. Prefix: disconnect-.

disconnect-title = Disconnect
disconnect-jobs = { $count ->
        [one] { $count } job is running on { $host }. Disconnect and stop it?
       *[other] { $count } jobs are running on { $host }. Disconnect and stop them?
    }

## The dialog after a directory could not be read (src/tui/app): Go up to parent skips missing
## directories. Change path… opens Go to directory with the path that failed.
## Prefix: list-. The path, and why, go on lines of their own.

list-failed = Cannot open the directory

## Connection errors (src/tui/describe). Prefix: error-. Most of the time ssh's own words are
## shown instead.

error-connection-closed = The connection is closed
# The SFTP server sent nothing for ssh.sftp_timeout_secs while requests waited for it.
error-sftp-silent = No answer for { $seconds ->
        [one] { $seconds } second
       *[other] { $seconds } seconds
    }
# What the host printed first for a program Noon Commander runs there, such as ripgrep, was not
# the line the command prints before it: its shell runs no commands.
error-no-programs = The host runs no programs: it may serve SFTP alone
error-ssh-exited = ssh ended with { $status }
error-ssh-signal = ssh was ended by signal { $signal }
error-ssh-spawn = Cannot run { $program }: { $reason }
error-ssh-too-old = OpenSSH { $found } is too old; Noon Commander needs { $required } or newer
error-not-openssh = { $program } is not OpenSSH

## What the windows that list rows to choose from share (src/tui/picker): the location menu,
## the tab menu, the workspaces, the command history, and the list of the key hints. Prefix:
## picker-.

# When the filter leaves no row.
picker-nothing = Nothing matches.
# In the regex mode of the filter (Ctrl+s r), when what is typed is no regular expression: what is
# wrong with it, as the regex engine says.
picker-not-regex = Not a regular expression: { $reason }

## The location menu of g l, and of Ctrl+x g l for the other panel (src/tui/menu), as Far
## Manager's menu to change drives. Prefix: menu-.

# The title. The menu is centered over both panels; the one it changes is drawn active.
menu-title = Location
# Headings of the groups of places.
menu-favorites = Favorites
menu-mounts = Mounts
menu-sftp = SFTP
# The row that opens the home directory.
menu-home = Home
# The last row of a group that shows only its first places, after a chevron down where the
# others have their icons: how many more it holds, which Enter shows and the filter finds.
menu-more = { $count } more…
# In place of the sizes of a volume that did not answer in 5 seconds, or whose answer failed, in
# the colors of warnings.
menu-space-not-responding = not responding
# In place of the sizes of a volume that tells none, faint.
menu-space-unknown = size unknown
# Right of the filter, in the colors of errors, when R could not list them again.
menu-reload-failed = Not listed again: { $reason }
# The card of the place under the cursor, under the rows: on the line over it, at its right end,
# what kind of place it is, or of volume the home directory is on; then two lines: what it is,
# with where it comes from at the right end, and how it is.
# Two parts of the line over the card: the type of the file system of a volume, and its kind.
menu-card-both = { $first } · { $second }
# The kinds of volumes, after the type of the file system on the line over the card.
menu-card-system = system
menu-card-local = local
menu-card-network = network
# The kind of a host, on the line over its card.
menu-card-sftp = sftp
# At the right end of the first line of the card of a volume, after its mount point, in place of
# what it mounts: in the colors of warnings when the volume did not answer, faint when it told
# none.
menu-card-source-unknown = source unknown
# The free space and the size of a volume, and the share free.
menu-card-space = { $free } free of { $total } ({ $percent }%)
# In place of the space of a volume that did not answer in time, or whose answer failed, in the
# colors of warnings.
menu-card-not-responding = Not responding
# In place of the space of a volume that tells none, faint.
menu-card-size-unknown = Size unknown
# At the right end of the first line of the card of a host: the file of its Host line in the ssh
# config, and the line.
menu-card-defined = { $file }:{ $line }
# At the start of the first line of the card of a host: its address, and the host ssh jumps
# through to reach it.
menu-card-via = { $address } via { $jump }
# In place of the address of a host, in the colors of errors, when ssh -G failed for it; why goes
# to the log.
menu-card-not-resolved = ssh -G failed
# How a host is, under its address: not connected, connected, or connecting.
menu-card-not-connected = Not connected
menu-card-connected = Connected
menu-card-connecting = Connecting…
# Under the address of a host whose last attempt failed, where ssh told no reason.
menu-card-failed = Could not connect
# Between the names of the places a row of the rest stands for, over two lines.
menu-card-separator = {", "}

## The zoxide window of g z (src/tui/jump): the directories zoxide ranks highest for the
## keywords typed, as `z` picks them in a shell. Prefix: jump-.

jump-title = zoxide
# When zoxide lists no directory.
jump-nothing = zoxide knows no directory that matches. It learns the directories you work in.
# The zoxide program is not there.
jump-not-installed = zoxide is not installed: cannot run { $program }. Get it from https://github.com/ajeetdsouza/zoxide, or set its path in Tools → Configuration.

## The search of a whole tree (src/tui/find): f / in a panel, or F9 → Search → Find text…; f f
## and Find files and dirs… open it in its Files and dirs mode.
## ripgrep finds the lines that match the text in the files under the panel's directory. Prefix:
## find-. As in every dialog, an & marks the letter that Alt and it act on, and && stands for &;
## letters must differ within a dialog, and Cancel has none.

# The title. Where it searches, as the panel's title shows it, is on the line over the rows.
find-title = Find
# Its modes, the tabs of its title, which Alt and their numbers, Ctrl+PgDn, Ctrl+PgUp, g t, g T,
# and a click switch: files and directories by name, with fd, or text in the files, with
# ripgrep. The title shows the mode that shows after it, then its program, as
# Find · Files and dirs · fd; the tabs at the end of its line show the programs after their
# numbers. The programs are their commands, which stay as they are.
find-mode-names = Files and dirs
find-mode-text = Text
find-tool-names = fd
find-tool-text = rg
# The label of the first field, in both modes: the text to find in the files, or what the names
# must match, whose field ends with the glyphs of whether case counts and how it matches, as it
# is, as a regular expression, or by name as a shell pattern too (the keys after Ctrl+s). $flags
# is the arguments ripgrep or fd takes it with, parted by spaces, as --fixed-strings --smart-case
# or --regex, which stay as they are.
find-pattern = &Pattern ({ $flags }):
# The label of the second field in the Text mode: the shell patterns of the files to search,
# whose field ends with the glyphs of whether case counts and of shell patterns. $flag is the
# argument ripgrep takes them with, --glob or --iglob, which stays as it is. Its letter differs
# from those of the buttons and of the other fields.
find-glob = G&lob ({ $flag }):
# The label of the second field in the Files and dirs mode: the shell patterns of what fd leaves
# out, each with the argument --exclude, which stays as it is. Its letter differs from those of
# the buttons and of the other fields.
find-exclude = E&xclude glob (--exclude):
# Faint in the second field while it is empty, in both modes.
find-globs-placeholder = separated by spaces
# The box of marks under the fields, whose list checks the arguments that change how fd or
# ripgrep walks the tree, or how ripgrep reads the files, and what it shows when none is checked.
# The arguments are those of fd and ripgrep, which stay as they are: only the & that marks the
# letter of each, which Alt and it check in the open list, may move, to another letter that
# differs from the others' of its tab.
find-options = &Options:
find-options-none = none
find-flag-hidden = --&hidden
find-flag-no-ignore = --no-&ignore
find-flag-follow = --fo&llow
find-flag-full-path = --full-&path
find-flag-one-file-system = --&one-file-system
find-flag-search-zip = --search-&zip
find-flag-crlf = --&crlf
find-flag-no-unicode = --no-&unicode
find-flag-null-data = --null-&data
find-flag-text = --&text
# What each argument does, after it in the open list; cut at the end where the terminal is
# narrow, so the first words should say the most.
find-flag-hidden-detail = Hidden files and directories too
find-flag-no-ignore-detail = What ignore files hide
find-flag-follow-detail = Into directories behind symlinks
find-flag-full-path-detail = Pattern matches the whole path
find-flag-one-file-system-detail = Not into other file systems
find-flag-search-zip-detail = Inside compressed files too
find-flag-crlf-detail = CRLF ends lines for ^ and $
find-flag-no-unicode-detail = ASCII classes and case; . any byte
find-flag-null-data-detail = Lines end at NUL; binary as text
find-flag-text-detail = Binary files as text too
# On the line over the buttons, at its left end: how many lines matched, in how many files.
find-count = { $lines ->
        [one] { $lines } line
       *[other] { $lines } lines
    } in { $files ->
        [one] { $files } file
       *[other] { $files } files
    }
# Right of a file: how many of its lines matched, once they are [search] max_per_file, after
# which the search takes no more of them.
find-file-count-more = { $count }+
# On the line over the buttons, with no text, which lists the files: how many files.
find-count-files = { $files ->
        [one] { $files } file
       *[other] { $files } files
    }
# On the line over the buttons, by name: how many files, any entry but a directory, and how
# many directories it found, 0 too.
find-count-entries = { $files ->
        [one] { $files } file
       *[other] { $files } files
    } and { $dirs ->
        [one] { $dirs } dir
       *[other] { $dirs } dirs
    }
# The counts above, while the filter of the rows (`/`) has text: how many of each it shows, of
# all those found.
find-count-filtered = { $lines_shown } of { $lines ->
        [one] { $lines } line
       *[other] { $lines } lines
    } in { $files_shown } of { $files ->
        [one] { $files } file
       *[other] { $files } files
    }
find-count-files-filtered = { $files_shown } of { $files ->
        [one] { $files } file
       *[other] { $files } files
    }
find-count-entries-filtered = { $files_shown } of { $files ->
        [one] { $files } file
       *[other] { $files } files
    } and { $dirs_shown } of { $dirs ->
        [one] { $dirs } dir
       *[other] { $dirs } dirs
    }
# On the line over the buttons in place of the count, while a skeleton stands for the rows:
# before the first come, or over those of the search before.
find-searching = Searching…
# Nothing matches.
find-none = Nothing found.
# It cannot search: no ripgrep, or a host that is not connected.
find-failed = Cannot search here: { $reason }
# ripgrep is not installed where it searches.
find-not-installed = ripgrep is not installed: cannot run { $program }. Get it from https://github.com/BurntSushi/ripgrep, or set its path in Tools → Configuration.
# fd is not installed where it searches: neither fd nor fdfind, but where its setting names a program.
find-fd-not-installed = fd is not installed: cannot run { $program }. Get it from https://github.com/sharkdp/fd, or set its path in Tools → Configuration.
# At the bottom of the rows: it stopped at [search] max_results.
find-limit = { $count ->
        [one] Stopped at the limit of { $count } result.
       *[other] Stopped at the limit of { $count } results.
    }
# At the bottom of the rows: what ripgrep could not do, such as read a file, and the last of it.
find-errors = { $count ->
        [one] { $count } error
       *[other] { $count } errors
    }: { $last }

## Tabs (src/tui/tabs, src/tui/app). Prefix: tabs-. Each side has tabs of its own.

# The title of the tab menu of t /, centered over both panels; the panel whose tabs it lists is
# drawn active. Each row is where a tab is.
tabs-title = Tabs

## Workspaces (src/tui/workspaces, src/tui/app): the tabs of both panels, saved under a name in
## workspaces.toml. Prefix: workspaces-.

# The window of t w, F9 → Window → Workspace list….
workspaces-title = Workspaces
# When no workspace is saved yet.
workspaces-none = No workspace is saved yet. a here, or t W in a panel, saves the tabs of both panels under a name.
# Under the workspaces, the tabs of the one under the cursor, in a column for each panel: the
# last line of a column that shows only its first tabs, after a chevron down, says how many more
# the panel has.
workspaces-more = { $count } more…
# The dialog of t W, and of a and F7 in the window. The & of a prompt marks the letter of its
# field.
workspaces-save-title = Save workspace
workspaces-save-prompt = &Save the tabs of both panels as:
# The name of an existing workspace was typed.
workspaces-replace-title = Replace workspace
workspaces-replace = Workspace "{ $name }" exists. Replace it with the tabs of both panels?
# W and F2 in the window, under the title of the one above.
workspaces-overwrite = Replace workspace "{ $name }" with the tabs of both panels?
# F6 in the window.
workspaces-rename-title = Rename workspace
workspaces-rename-prompt = &New name for "{ $name }":
# The new name is that of another workspace.
workspaces-rename-replace = Workspace "{ $name }" exists. Replace it?
# F8 in the window.
workspaces-delete-title = Delete workspace
workspaces-delete = Delete workspace "{ $name }"? Its tabs stay as they are.
# A workspace chosen in the menu was removed meanwhile, by another Noon Commander.
workspaces-gone = Workspace "{ $name }" is not saved any more.
# Over why, on a line of its own, which names the file.
workspaces-save-error = Cannot save the workspaces
workspaces-load-error = Cannot read the workspaces

## The pull-down menu of F9 (src/tui/pulldown). Prefix: pulldown-. An & marks the
## letter that, typed with Alt, opens a menu from the bar, or runs a command while its menu is
## open; letters must differ on the bar and within a menu, and && stands for &. A command ends
## in … when it asks for something before it acts: text, a choice from a list, or settings, in a
## dialog, a field, or a window. A question that only confirms does not count, nor does a window
## that is the result itself, such as the viewer, the help, the jobs, or the log.

# The menu bar. Every command acts on the active panel; Ctrl+x F9 acts on the other.
pulldown-file = &File
pulldown-view = &View
pulldown-go = &Go
pulldown-search = &Search
pulldown-tools = &Tools
pulldown-window = &Window
pulldown-help-menu = &Help
# File.
pulldown-view-file = &View
pulldown-edit = &Edit
# g x: with the program the desktop has for the file, as a double click (open, xdg-open).
pulldown-system-open = &Open externally
pulldown-attributes = A&ttributes…
pulldown-checksum = Chec&ksums…
# f c: what differs between the files, or the directories, under the cursors of both panels.
pulldown-diff = Di&ff
pulldown-copy = &Copy…
# Shift+F5: the entry under the cursor only, by default beside itself under a new name.
pulldown-duplicate = Du&plicate…
pulldown-move = Re&name/Move…
# r and Shift+F6: the new name is typed in the entry's row. Its letter is r, as its key in the
# panels, so Rename/Move above takes another one.
pulldown-rename = &Rename in place…
pulldown-mkdir = &Mkdir…
pulldown-delete = &Delete
# f s, f v, and f l: links to the marked entries, or the one under the cursor, in the other panel
# by default. A relative symlink holds the path from where it is.
pulldown-symlink = Sym&link…
pulldown-relative-symlink = Rel&ative symlink…
pulldown-hard-link = &Hard link…
# f S: what the symlink under the cursor holds.
pulldown-edit-symlink = Edit s&ymlink…
pulldown-select = &Select group…
pulldown-unselect = &Unselect group…
pulldown-invert = &Invert selection
pulldown-exit = E&xit
# View.
pulldown-sort-name = Sort by &name
pulldown-sort-extension = Sort by &extension
pulldown-sort-time = Sort by &time
pulldown-sort-size = Sort by &size
pulldown-hidden = Show &hidden files
pulldown-full = Show &whole names
pulldown-rescan = &Rescan
pulldown-redraw = Redraw s&creen
# Go.
pulldown-location = Change &location…
# The host of the active panel, which Change location… lists with the others; the panels have
# no keys for these, only the location menu (e, d d).
pulldown-edit-host = &Edit host settings…
pulldown-disconnect-host = Dis&connect host
pulldown-goto = &Go to directory…
# Opens the zoxide window.
pulldown-jump = &Jump to a directory (zoxide)…
# g s: to the directory of where the symlink under the cursor leads, with the cursor on it.
pulldown-follow-symlink = Follow &symlink
# Ctrl+o and Ctrl+i: back and forward through the jump list, as vim's, which holds the moves of
# the cursor within a directory (G, g g) as well as the directories.
pulldown-jump-back = Jump &back
pulldown-jump-forward = Jump &forward
# Where the other panel goes: the directory under the cursor, or this panel's.
pulldown-other-open = &Open in the other panel
pulldown-other-sync = This &directory in the other panel
# Search.
pulldown-quick-search = &Quick search…
# n and N: the next and the previous name that the last quick search matches, the way it went.
pulldown-next-match = &Next match
pulldown-prev-match = &Previous match
# Searches the files of the whole tree under the panel's directory for text, as f / does, in the
# Text mode of the dialog.
pulldown-find = &Find text…
# The same search in its Files and dirs mode, by name, as f f opens it.
pulldown-find-names = Find f&iles and dirs…
# Tools. Opens the command line for a shell command, as ! does, in the active panel's directory.
pulldown-shell = &Shell command…
pulldown-command-history = Command &history…
pulldown-user-screen = Command &output
pulldown-jobs = &Background jobs
pulldown-configuration = &Configuration…
# Window. The panels, the tabs of the active panel, then the workspaces, which save and restore
# them. Swap panels has w, as Previous tab has p.
pulldown-swap = S&wap panels
pulldown-new-tab = &New tab
pulldown-close-tab = &Close tab
# g t and g T: round the tabs of the active panel.
pulldown-next-tab = Ne&xt tab
pulldown-prev-tab = &Previous tab
pulldown-tab-list = &Tab list…
pulldown-save-workspace = &Save workspace…
# Opens the window of the saved workspaces, to restore, rename, or delete them.
pulldown-workspace-list = Workspace &list…
# Help.
pulldown-help = &Help
pulldown-key-hints = &Key hints…
pulldown-view-log = &View the log

## The Configuration dialog, Tools → Configuration… (src/tui/configuration): the settings of
## config.toml by category. Prefix: config-. Each setting has a name and a hint, a line shown
## below the settings while it has the cursor. As in every dialog, an & in a setting's name marks
## the letter that Alt and it act on, and && stands for &; letters must differ within a category.
## The categories get the digits 1, 2, … in front of their names, for Alt and them.

config-title = Configuration
# Categories.
config-interface = Interface
# Settings of the interface, [ui].
config-language = &Language
config-language-hint = A language tag, such as en-US, or auto for the system locale.
config-formats = &Formats
config-formats-hint = Dates, numbers, and the order of names: auto as the system has them, iso for neutral ones, or a language tag for a region's.
config-theme = &Theme
config-theme-hint = Colors: mc-classic, as mc; terminal, the terminal's own; noon, from the logo, and catppuccin, each dark or light.
config-borders = &Borders
config-borders-hint = The frames of panels and dialogs.
config-borders-double = Double ═ ║ ╔
config-borders-single = Single ─ │ ┌
config-icons = &Icons
config-icons-hint = Nerd Font icons in front of names; without them, mc's markers.
config-show-hidden = Show &hidden files
config-show-hidden-hint = Names that begin with a dot; o h switches them.
config-natural-sort = Natural so&rt
config-natural-sort-hint = Names in the order of their language, numbers by value: file2 before file10. Off: by their characters, ignoring case.
config-highlight-changes = Highlight &changes
config-highlight-changes-hint = As a panel reads its directory again, the rows of files that came, changed, or went light for 3 seconds, those that went staying in place.
config-default-search-mode = Default &search mode
config-default-search-mode-hint = How each field that searches matches what is typed the first time it opens: the text anywhere, the letters in order as fzf does, or a regular expression. Ctrl+s Ctrl+s switches it in a field, which keeps it, and its case, until Noon Commander quits. f / and f f take fzf as a regular expression, g + and g - as a shell pattern; the list of completions takes the text as the start of a name, a regular expression too.
config-default-search-mode-plain = Plain
config-default-search-mode-fzf = fzf
config-default-search-mode-regex = Regular expression
config-mouse = &Mouse
config-mouse-hint = Clicks move the cursor, open, and mark, and the wheel scrolls. The terminal then selects text with Shift held, or Option in iTerm2.
config-wheel = Mouse &wheel
config-wheel-hint = How far a step of the wheel scrolls: a number of lines, or page.
config-wheel-invalid = "{ $text }" is not a step of the wheel: it takes a number of lines from 1 to { $most }, or page.
config-terminal-title = T&erminal title
config-terminal-title-hint = The title of the terminal's window or tab shows the active panel's directory.
config-which-key = &Key hints
config-which-key-hint = After a key that starts longer sequences, such as g or Ctrl+w, show the keys that can follow it, as which-key does.
config-which-key-delay = Key hints &delay
config-which-key-delay-hint = How long after such a key the hints show, in milliseconds.
config-which-key-delay-invalid = "{ $text }" is not a delay: it takes a whole number of milliseconds, from 0 to 65535.
config-menu-bar = Me&nu bar
config-menu-bar-hint = When the menu bar of F9 shows.
config-menu-bar-on-demand = While a menu is open
config-menu-bar-always = Always
config-tab-bar = T&ab bar
config-tab-bar-hint = Where a panel with more than one tab shows them.
config-tab-bar-line = A line above the panel
config-tab-bar-frame = In the panel's frame
# Settings of what moves on screen, [animations].
config-animations = Animations
config-animations-windows = &Windows
config-animations-windows-hint = A window's frame grows from its middle as it opens and shrinks back as it closes.
config-animations-spinners = &Spinners
config-animations-spinners-hint = Dots turn in front of what waits, and a shine crosses what is still to come; off, a still mark stands for the dots and the shine rests.
config-animations-changes = &Changes
config-animations-changes-hint = The rows that Highlight changes lights fade out, or the light leaves them from left to right where the theme names its colors; off, they go at once.
# Settings of copying and moving, [transfer].
config-transfers = Transfers
config-atomic-upload = &Atomic copies
config-atomic-upload-hint = Write each copy, and each file saved, under a hidden name and rename it when complete, so the target never holds part of a file.
config-parallel-jobs = &Parallel jobs
config-parallel-jobs-hint = How many jobs run at once; later ones wait. Editing with F4 never waits.
config-parallel-jobs-invalid = "{ $text }" is not a number of jobs: it takes a whole number, at least 1.
# Settings of ssh, [ssh], and of the hosts of the location menu, [discovery]. Lists are words separated by
# spaces, with "…" around a word that has spaces.
config-ssh = SSH
config-ssh-program = &Program
config-ssh-program-hint = The OpenSSH client, 8.7 or later: a name in PATH, or a path; empty: ssh in PATH. Applies to new connections.
config-ssh-config-file = &Config file
config-ssh-config-file-hint = Read this file instead of ~/.ssh/config, like ssh -F; empty: the default. Applies to new connections.
config-ssh-args = &Extra arguments
config-ssh-args-hint = For every ssh run, such as -o ServerAliveInterval=15. Forwarding is refused. Applies to new connections.
config-ssh-args-invalid = Invalid extra ssh arguments: { $reason }
config-multiplex = &Share connections
config-multiplex-hint = One authenticated connection per host for panels and transfers; off for servers with MaxSessions 1.
config-sftp-timeout = SFTP &timeout, seconds
config-sftp-timeout-hint = When a host's SFTP server sends nothing for so long while requests wait, a dialog asks whether to reconnect or to wait as long again; 0 waits forever.
config-sftp-timeout-invalid = "{ $text }" is not a number of seconds: it takes a whole number from 0 to { $most }.
config-hide-hosts = &Hidden hosts
config-hide-hosts-hint = Hosts from ssh_config to leave out, as patterns with * and ?, separated by spaces.
# Settings of the volumes of the location menu, [volumes].
config-volumes = Volumes
config-hide-volumes = &Hidden volumes
config-hide-volumes-hint = Mount points to leave out of the location menu, as patterns with * and ?, separated by spaces. The system volume always shows.
# Settings of zoxide, [zoxide].
config-zoxide = zoxide
config-zoxide-record = &Record directories
config-zoxide-record-hint = Add a local directory to zoxide once you copy, delete, view, or edit something there; passing through does not count.
config-zoxide-program = &Program
config-zoxide-program-hint = The zoxide program: a name in PATH, or a path; empty: zoxide in PATH. g z jumps to the directories it ranks.
config-shell = Command line
# A list of words, as the lists of [ssh]: a program and its arguments.
config-run = &Shell
config-run-hint = The shell and its arguments; the command comes after them. $NAME is a variable where the command runs, here or on the host. -i reads the shell's rc files, with their aliases; without it, the shell starts faster.
config-run-empty = Shell needs a program: it takes words, the first of them the program.
config-run-unclosed = "{ $text }" has no closing { "}" }.
config-run-name = "{ $text }" names no variable: a name is letters, digits, and _, and does not start with a digit.
config-pause = &Wait after a command
config-pause-hint = When the output of a command stays on screen until a key; g < shows it again either way.
config-pause-always = Always
config-pause-on-error = When it fails
config-pause-never = Never
config-history-size = &History size
config-history-size-hint = How many commands of ! and : the history keeps, of all hosts together; 0 keeps none.
config-history-size-invalid = "{ $text }" is not a number of commands: it takes a whole number, 0 or more.
config-search = Search
config-search-program = &ripgrep program
config-search-program-hint = The ripgrep program for local directories, which searches the text of files: a name in PATH, or a path; empty: rg in PATH. On a host, rg runs as the host's PATH finds it.
config-fd-program = &fd program
config-fd-program-hint = The fd program for local directories, which finds files and directories by name: a name in PATH, or a path; empty: fd in PATH, or else fdfind. On a host, fd runs as the host's PATH finds it, or fdfind.
config-max-results = &Most results
config-max-results-hint = The search stops after finding so many lines, or files and directories when it lists them; 1 or more.
config-max-results-invalid = "{ $text }" is not a number of results: it takes a whole number, 1 or more.
config-max-per-file = Most &lines in a file
config-max-per-file-hint = The search finds no more lines in one file than so many, so that a large file leaves room for others; 1 or more.
config-max-per-file-invalid = "{ $text }" is not a number of lines: it takes a whole number, 1 or more.
config-search-delay = Search &delay
config-search-delay-hint = How long the search waits after a key before it searches again, in milliseconds, so that a word typed starts one search; 0 searches at each key.
config-search-delay-invalid = "{ $text }" is not a delay: it takes a whole number of milliseconds, from 0 to { $most }.
config-viewer = View and edit
config-viewer-part = Local &part, MiB
config-viewer-part-hint = F3 reads a local file in parts of so many MiB, the next one at the end of what it holds; 1 or more. Takes effect at the next F3.
config-viewer-part-invalid = "{ $text }" is not a number of MiB: it takes a whole number, 1 or more.
config-viewer-host-part = Part on a &host, KiB
config-viewer-host-part-hint = F3 reads a file on a host in parts of so many KiB; a smaller one shows sooner on a slow connection; 1 or more. Takes effect at the next F3.
config-viewer-host-part-invalid = "{ $text }" is not a number of KiB: it takes a whole number, 1 or more.
config-viewer-window = &Window, MiB
config-viewer-window-hint = F3 holds at most so many MiB of a file, and at least two parts; scrolled back past them, it reads them again. Takes effect at the next F3.
config-viewer-window-invalid = "{ $text }" is not a number of MiB: it takes a whole number, 1 or more.
# A list of words, as the lists of [ssh]: a program and its arguments.
config-editor = E&ditor
config-editor-hint = The editor of F4 and e, and its arguments, such as code -w; empty: the first of $VISUAL, $EDITOR, editor, vi, and nano that PATH has.
config-edit-large = &Edit asks above, MiB
config-edit-large-hint = F4 and e ask first before they edit a larger file, as they do for one that looks binary; 0 never asks for the size.
config-edit-large-invalid = "{ $text }" is not a number of MiB: it takes a whole number, 0 or more.
config-diff-program = Di&ff program
config-diff-program-hint =
    Local diff for f c: a path or a name in PATH. Empty: diff. Hosts use diff from their own PATH.
config-diff-split = Diff &side by side
config-diff-split-hint =
    Show files side by side with line numbers on the next f c. Ctrl+w v or F8 switches views.
config-log = Log
config-log-level = &Level
config-log-level-hint = The least severe events the log of this run gets, in a file of its own under ~/.local/state/noc/logs. Debug and Trace say much more, to find out what went wrong, and every program run with its arguments, commands of the command line among them.
config-log-level-off = Off
config-log-level-error = Errors
config-log-level-warn = Warnings
config-log-level-info = Info
config-log-level-debug = Debug
config-log-level-trace = Trace
config-log-filter = &Filter
config-log-filter-hint = Takes the place of Level unless empty: a level, then one for each crate or module named, such as info,noc_ssh=trace.
config-log-filter-invalid = "{ $text }" is not a filter of the log: { $reason }
config-log-keep-days = &Keep, days
config-log-keep-days-hint = How many days a log file is kept after it was last written to; older ones are removed, but never this run's. 0 keeps them all.
config-log-keep-days-invalid = "{ $text }" is not a number of days: it takes a whole number from 0 to { $most }.
# After the hint of a setting that the running Noon Commander cannot change.
config-restart = Takes effect after a restart.
# Over why, on a line of its own, which names the file.
config-save-error = Cannot save the configuration
# At the start, over the file or directory and why; Noon Commander runs on without a log.
log-open-error = Cannot write the log
# Ctrl+\ when the log could not be written; the reason says why.
log-none = This run has no log: { $reason }
# The language field holds something else.
config-language-invalid = "{ $text }" is not auto or a language tag such as en-US.
# The formats field holds something else.
config-formats-invalid = "{ $text }" is not auto, iso, or a language tag.

## Dialogs (src/tui/dialog). Prefix: dialog-. Their text comes from ssh; these are the buttons.
## In every dialog, as in mc and Far, an & marks the letter that Alt and it act on: it presses a
## button, switches a check box, picks a choice, or puts the focus in a field; the & of the prompt
## over a lone field marks the field's. && stands for &. Letters must differ within a dialog;
## Cancel and its SFTP timeout label, Disconnect, have none. Esc and F10 do the same.

dialog-ok = &OK
dialog-cancel = Cancel
dialog-yes = &Yes
dialog-no = &No
# Buttons of a failed file operation, in this order: try again, leave this entry, stop. Skip also
# keeps the file there for a taken name.
dialog-retry = &Retry
dialog-skip = &Skip
dialog-abort = &Abort
dialog-abort-job = &Abort job
# Replaces Abort while an F4 upload waits for an SFTP reply. Keep the same letter.
dialog-stop-and-recover = Stop &and recover…
# Buttons of a taken name: replace the file there, give the new one a name of its own. They show
# with Skip and Abort, or Cancel.
dialog-overwrite = &Overwrite
dialog-rename = Use anothe&r name…
# Reopen the field with the previous input.
dialog-change-name = &Change name…
dialog-change-destination = &Change destination…
dialog-change-path = Chan&ge path…
# Title of error dialogs.
dialog-error = Error
# Why something failed, its errors each on a line of their own, then after the last the number
# the system gave it (errno), or the status of SFTP on a host. Where neither gave one, as for what
# Noon Commander found itself, the reason stands alone.
dialog-reason-errno = { $reason } (errno { $code })
dialog-reason-sftp = { $reason } (SFTP { $code })
# Fills Remote directory with the directory open on this host.
dialog-use-current = &Use current dir
# Buttons of a list of files found, as in mc's results of Find File: go to the file in the
# panel, view it, edit it; search again, as the files may have changed.
dialog-go-to = &Go to result
dialog-view = &View
dialog-edit = &Edit
dialog-refresh = &Refresh
# Button of the question before f c copies here what is on a host, with Cancel.
dialog-copy = &Copy locally
# Buttons of a directory that could not be read: go to its nearest parent that is there.
dialog-up = Go &up to parent
# Buttons of a panel on a host that is not connected: connect again, go to a local directory.
dialog-connect = &Connect
dialog-local = Switch to &local
# The operation runs as soon as the connection is ready.
dialog-connect-retry = &Connect and retry
dialog-connect-delete = &Connect and delete
dialog-connect-run = &Connect and run command
# The connection is still open, but the SFTP server has stopped replying.
dialog-reconnect = &Reconnect
dialog-wait = &Wait
dialog-disconnect = Disconnect
# Buttons of the checksums a job found: the checksum of the selected file on the clipboard;
# every line, as sha256sum prints them, on the clipboard; a file of them. Five buttons share
# a line of 72 cells. A comparison has no cursor and always copies the first checksum.
dialog-to-clipboard = &Copy checksum
dialog-first-to-clipboard = &Copy first checksum
dialog-all-to-clipboard = Copy &all lines
dialog-view-all = &View all
dialog-save = &Save…
dialog-save-all = &Save all…
# Recovery of an edited copy. The quit warning can open several copies, each in its own tab.
dialog-connect-upload = &Connect and upload
dialog-retry-upload = &Retry upload
dialog-upload = &Upload
dialog-save-as = &Save as…
dialog-show-in-tab = { $count ->
    [one] S&how in tab
   *[other] S&how in tabs
}
dialog-keep = &Keep

## Help screen (src/tui/help). Prefix: help-. One line per key: say what it does, briefly.

# The title of the help names the section shown: About, or a group of keys under Keys.
help-title = Help · { $section }
help-title-keys = Help · { $keys } · { $group }
# In the bottom frame, on the right: how far the last row on screen is; once the end of the
# help shows, the viewer's viewer-mark-end in its place.
help-position = { $percent }%
# The sections down the left of the help, as the categories of the Configuration dialog. Keys
# is a title over a group for each part of the app, and Search modes, after them, says what the
# glyphs at the end of the fields that search mean; keep their names short, for a narrow column.
# An & marks the letter that Alt and it show the section by, as in the dialogs; letters must
# differ among all of them, and && stands for &.
help-section-about = &About
help-section-keys = &Keys
help-group-everywhere = &Everywhere
help-group-panels = &Panels
help-group-text = &Text fields
help-group-search = &Search and renaming
help-group-command-line = &Command line
help-group-lists = &Lists and menus
help-group-dialogs = &Menus and dialogs
help-group-viewer = &Viewer
help-group-tips = T&ips
help-section-search-modes = Sea&rch modes
# The About page: what the app is, what it was built from, what it runs on, and its files. Each
# fact has a short name on the left.
help-about-name = Noon Commander { $version }
help-about-description = A two-panel terminal file manager for macOS and Linux, written in Rust, where SFTP hosts work just like the local disk.
help-about-license = License
help-about-source = Source
help-about-build = Build
help-about-commit = Commit
# Whether the sources it was built from had changes not in the commit: yes or no.
help-about-dirty = Modified
help-about-commit-time = Commit time
help-about-target = Target
help-about-profile = Profile
help-about-system = System
help-about-os = OS
help-about-kernel = Kernel
help-about-arch = Architecture
help-about-terminal = Terminal
# The terminal's name and version, as it answers or as its variables tell.
help-about-terminal-program = Program
help-about-term = TERM
help-about-multiplexer = Multiplexer
help-about-colors = Colors
# Whether the terminal speaks the kitty keyboard protocol: kitty or legacy.
help-about-keyboard = Keyboard
# The programs other than ssh that Noon Commander runs, what each says it is, and under each
# where it is, as found in PATH.
help-about-tools = External tools
help-about-editor = Editor
help-about-editor-path = Editor path
help-about-zoxide = zoxide
help-about-zoxide-path = zoxide path
help-about-ripgrep = ripgrep
help-about-ripgrep-path = ripgrep path
help-about-fd = fd
help-about-fd-path = fd path
# The diff of f c: what it says it is, and where it is.
help-about-diff = diff
help-about-diff-path = diff path
# The language of the interface, and where the formats of dates, numbers, and the order of
# names come from: ui.formats, a variable such as LC_TIME, or the settings of the system.
help-about-region = Language and formats
help-about-language = Language
help-about-formats = Formats
help-about-files = Files
help-about-config = Settings
help-about-hosts = Host settings
help-about-workspaces = Workspaces
help-about-history = History
help-about-recent = Recent places
help-about-log = Log
# In place of the file of the log, which could not be written.
help-about-log-none = none: { $reason }
# A fact that could not be found.
help-about-unknown = unknown
# A program that is not there.
help-about-missing = not found
# The groups of the keys of a part of the app, over their keys in the help and in the list of
# the key hints (Ctrl+k twice), in the order of the keymap.
help-keys-navigation = Navigation
help-keys-panels = Two panels
help-keys-tabs = Tabs
help-keys-workspaces = Workspaces
help-keys-options = Options and sorting
help-keys-marks = Marks and selection
help-keys-names = Long names
help-keys-search = Search
help-keys-command-line = Command line
help-keys-go-to = Go to
help-keys-files = Files
help-keys-lines = Long lines
help-keys-motions = Motions
help-keys-modes = Modes
help-keys-changes = Changes
help-keys-other = Other
# Over the keys of a part of the app without groups, in the list of the key hints, where the
# headings of the help below do not say it.
help-context-input = Editing text
help-context-search = Fields that search
help-context-dialog = Dialogs
help-context-jump = zoxide window
help-context-key-hints = Key hints list
help-context-user-screen = Output of commands
help-everywhere = Everywhere
help-panels = Panels
help-panels-visual = Panels in Visual mode
help-text-insert = Text fields in Insert mode
help-text-normal = Text fields in Normal mode
help-text-visual = Text fields in Visual mode
help-lists = Lists
help-lists-filter = The filter of a list
help-list-filter = Type in the filter again, in Insert mode
help-list-rows = Back to the rows, with the filter kept
help-list-take = Take the row under the cursor
help-list-close = Close the window
help-menu = Location menu
help-tab-menu = Tab menu
help-workspaces = Workspaces
help-checksums = Checksums of several files
help-checksums-filtering = Checksums of several files, in the filter
help-checksums-view = View the checksums, every line as sha256sum prints them
help-find = Search of a whole tree
help-find-fields = Search of a whole tree, in its fields
help-find-fields-normal = Search of a whole tree, in its fields, in Normal mode
help-find-filtering = Search of a whole tree, in the filter of what it found
help-filter-next = Leave the filter for the rows under it, or past them while none shows
help-filter-prev = Leave the filter for the field or button before
help-history = Command history
help-history-hosts = The commands of the panel's host, or of all hosts
help-history-take = Put the command on the command line, without running it
help-history-delete = Remove the command from the history
help-pulldown = Pull-down menu
help-quick-search = Quick search
help-search-fields = Every field that searches, while it has the focus
help-renaming = Renaming in place, in Normal mode
help-renaming-insert = Renaming in place
help-command-line = Command line
help-command-line-normal = Command line in Normal mode
help-command-line-visual = Command line in Visual mode
help-dialogs = Dialogs and help
help-combo-box = The list of a combo box
help-combo-box-next = One row down, from the last to the first
help-combo-box-prev = One row up, from the first to the last
help-combo-box-take = Take the choice under the cursor, or the marks checked, and close the list
help-combo-box-check = Take the choice under the cursor; or check it, or take its check
help-combo-box-close = Close the list, keeping the choice or the marks it had
help-this-help = This help
help-this-help-top = The top
help-this-help-end = The end
help-this-help-close = Close this help
help-this-help-search = Search this help, which shows only what matches until Enter goes to it
help-this-help-go = Go to the line marked, in the whole text
help-text-fields = Text fields of dialogs
help-path-fields = Path fields
help-completion = Completion list
help-complete = Complete the path: one match goes in; of several, the start they share, and a list shows them
help-complete-list = List the matches, putting none in; typing filters them. In the list, put back what was typed and list them again
help-complete-tab = The next match, put in at once; the only one left, kept
help-complete-next = The next match, put in at once; after the last, what was typed
help-complete-prev = The match before; before the first, what was typed
help-complete-page-down = As many matches down as the list shows; after the last, what was typed
help-complete-page-up = As many matches up as the list shows; before the first, what was typed
help-complete-parent = Complete in the directory above the one listed, as vim's pop-up menu
help-complete-into = Complete in the directory chosen, as vim's pop-up menu; where the text names no directory, close the list and move the cursor
help-complete-take = Keep the match, or where none is chosen the one Tab puts in, and close the list
help-complete-keep = Keep what is in the field, the match or what was typed, and close the list
help-complete-close = Put back what was typed, and close the list; typing filters it, and other keys close it and go to the field, Ctrl+c too
help-viewer = Viewer
help-viewer-top = The start of the file
help-viewer-end = The end of the file
help-viewer-left = One column left, when lines are cut
help-viewer-right = One column right, when lines are cut
help-viewer-scroll-left = A column left, when lines are cut; with a count, that many
help-viewer-scroll-right = A column right, when lines are cut; with a count, that many
help-viewer-scroll-half-left = Half the screen left, when lines are cut
help-viewer-scroll-half-right = Half the screen right, when lines are cut
help-viewer-scroll-start = The start of the lines, when they are cut
help-viewer-scroll-end = The end of the longest line on screen, when lines are cut
help-viewer-wrap = Wrap long lines, or cut them
help-viewer-raw = Show the raw output of f c, or return to the previous formatted view
help-viewer-split = What f c compared, side by side, or one below the other
help-viewer-edit = Edit the file in the editor at the line on top, then view it again
help-viewer-system-open = Open the file with the programs of the desktop; local files only
help-viewer-reload = Reload the file, keeping the end in view if visible, or repeat the comparison
help-viewer-next-file = The next file: of the panel, of the files found, or of the directory of the log; with a count, that many on
help-viewer-prev-file = The file before: of the panel, of the files found, or of the directory of the log; with a count, that many back
help-viewer-follow = Follow the end of the file as it grows, as tail -f; again, or a move up, stops
help-viewer-jobs = Show the Diff dialog while comparing directories
help-viewer-quit = Close the viewer
help-row-up = One row up
help-row-down = One row down
help-page-up = One page up
help-page-down = One page down
help-window-up = A whole page up, as less's b
help-window-down = A whole page down, as less's Space and f
help-half-page-up = Half a page up
help-half-page-down = Half a page down
help-first-row = First row
help-last-row = Last row
help-enter = Open the directory under the cursor
help-mark = Mark or unmark, then the next row
help-mark-up = Mark or unmark, then the row above
help-names-left = The names a column left; with a count, that many
help-names-right = The names a column right; with a count, that many
help-names-half-left = The names half their column left
help-names-half-right = The names half their column right
help-names-start = The names from their start
help-names-end = The end of the name under the cursor at the right edge
help-show-full = Show the whole name under the cursor on the status lines, or stop
help-panel-info = Where the panel is: its directory and the row under the cursor; with a count, the whole path
help-invert-marks = Invert the marks on files
help-select = Mark the names that match a pattern
help-unselect = Unmark the names that match a pattern
help-parent = Parent directory
help-jump-back = Back to where the panel was before its last jump, as vim's jump list
help-jump-forward = Forward again, where Ctrl+o came from
help-visual = Visual mode: select rows from here to the cursor; in Visual mode by lines, switch to it, else end it
help-visual-line = Visual mode by lines, as vim's V: select rows from here to the cursor; in Visual mode, switch to it, else end it
help-reselect = Select again the rows selected last
help-other-end = The other end of the selection
help-visual-end = Normal mode again
help-visual-mark = Mark the rows selected, and Normal mode again
help-visual-copy = Copy the rows selected
help-visual-move = Move or rename the rows selected
help-visual-delete = Delete the rows selected
help-visual-attributes = Attributes: edit permissions, owner and group of local entries
help-visual-checksum = Checksums of the files selected
help-visual-system-open = Open the rows selected with the programs of the desktop
help-visual-symlink = Symlinks to the rows selected, by their absolute paths
help-visual-relative-symlink = Symlinks to the rows selected, by their paths from where the links go
help-visual-hard-link = Hard links to the rows selected
help-switch-panel = The other panel
help-focus-left = The left panel
help-focus-right = The right panel
help-swap-panels = Swap the panels
help-other-open = Open the directory under the cursor in the other panel
help-other-sync = Show this directory in the other panel
help-reload = Read the directory again
help-stop = Stop loading or connecting
help-configuration = The settings, as Tools → Configuration…
help-toggle-hidden = Show or hide names that start with a dot
help-sort-name = Sort by name; again: reverse
help-sort-extension = Sort by extension; again: reverse
help-sort-time = Sort by modification time, newest first; again: reverse
help-sort-size = Sort by size, largest first; again: reverse
help-quick-search-start = Quick search, typed as vim's search
help-quick-search-back = Quick search up the rows, as vim's ?; n then goes up too, and N down
help-find-open = Search the files below for text, in a dialog
help-find-names = Find the files and directories below by name, in the same dialog
help-match-next = The next name that matches the last quick search, the way it went
help-match-prev = The previous name that matches the last quick search, the other way
help-shell = Run a shell command in the active panel's directory
help-command = Open the command line for a command of Noon Commander; :!command runs a shell command
help-view = View the file under the cursor; on a directory, open it
help-edit = Edit the file under the cursor in the editor
# open on macOS, xdg-open on Linux: the program a double click would start.
help-system-open = Open the marked entries, or the one under the cursor, with the programs of the desktop
help-copy = Copy the marked entries, or the one under the cursor
help-duplicate = Copy the entry under the cursor, not the marked ones, beside it under a new name, or where typed
help-move = Move or rename the marked entries, or the one under the cursor
help-rename = Rename the entry under the cursor in its row
help-mkdir = Make a directory
help-delete = Delete the marked entries, or the one under the cursor
help-symlink = Symlinks to the marked entries, or the one under the cursor, by their absolute paths
help-relative-symlink = Symlinks to the marked entries, or the one under the cursor, by their paths from where the links go
help-hard-link = Hard links to the marked entries, or the one under the cursor
help-edit-symlink = Change what the symlink under the cursor points to
help-jobs = The running jobs: bring one to the front, or abort it
help-attributes = Attributes: edit local permissions, owner and group, also recursively
help-checksum = Checksums of the marked files, or the one under the cursor
help-diff = What differs between the files, or the directories, under the cursors of both panels
help-other-panel = Before a command: run it in the other panel, then come back here
help-location-menu = Change the panel's location: a volume or a host
help-goto = Go to a directory by its path: ~, .., - (the previous one), host:path
help-jump-open = Jump to a directory that zoxide ranks, in this panel
help-follow-symlink = Go where the symlink under the cursor leads, with the cursor on it
help-jump-go = Open the directory in the active panel
help-find-view = View the file, from the line
help-find-edit = Edit the file, at the line
help-find-reload = Search again, as Refresh does
help-find-filter = Filter what it found, in Insert mode: a line shows with its file
help-new-tab = A new tab in this panel, on the same directory
help-close-tab = Close this tab; the last one stays
help-next-tab = The next tab in this panel
help-prev-tab = The previous tab in this panel
help-go-to-tab = The tab of that number in this panel
help-last-tab = The last tab in this panel
help-tab-list = The tabs of this panel, to choose one
help-save-workspace = Save the tabs of both panels as a workspace
help-workspaces-open = The saved workspaces: restore, rename, or delete one
help-workspaces-save = Save the tabs of both panels as a new workspace
help-workspaces-replace = Save the tabs of both panels in place of the workspace, once asked
help-workspaces-restore = Replace the tabs of both panels with the workspace's
help-workspaces-rename = Rename the workspace
help-workspaces-delete = Delete the workspace
help-workspaces-close = Close the window
help-help = This help
help-quit = Quit
help-redraw = Redraw the screen
help-view-log = The log of this run, from its end, in front of what is open, which is there again once it closes
help-disconnect = Disconnect the host under the cursor
help-edit-host = Edit the settings of the host under the cursor
help-view-host-config = View the ssh_config that defines the host under the cursor, from its Host line
help-menu-open = Open the volume or host in the panel
help-menu-reload = Read the volumes and hosts again
help-menu-close = Close the menu
help-tab-menu-show = Show the tab in the panel
help-tab-menu-close = Close the tab under the cursor; the last one stays
help-pulldown-open = The pull-down menu: File, View, Go, Search, Tools, Window, Help
help-pulldown-last = The pull-down menu, on the command of it that ran last
help-pulldown-up = The command above
help-pulldown-down = The command below
help-pulldown-left = The menu to the left
help-pulldown-right = The menu to the right
help-pulldown-home = The first command
help-pulldown-end = The last command
help-pulldown-run = Open the menu, or run the command
help-pulldown-close = Close the menu, then the menu bar
help-search-end = End the search; the cursor stays on the match
help-search-abort = Give the search up and go back to where it started
help-search-next = The next match; with nothing typed, the last search
help-search-next-match = The next match
help-search-prev = The previous match
help-search-mode = Next search mode
help-search-plain = Plain text
help-search-fzf = As fzf matches
help-search-regex = Regular expression
help-search-glob = Shell pattern
help-case-mode = Next case mode
help-case-smart = Smart case
help-case-ignore = Ignore case
help-case-match = Match case
help-dialog-up = Previous button; in this help, the section above, or one line up
help-dialog-down = Next button; in this help, the section below, or one line down
help-dialog-left = Previous button; in this help, back to the sections
help-dialog-right = Next button; in this help, go to the text
help-dialog-page-up = The first field or button; in a list or this help, one page up
help-dialog-page-down = The last field or button; in a list or this help, one page down
help-dialog-home = The first field or button; in a list or this help, the top
help-dialog-end = The last field or button; in a list or this help, the end
help-dialog-next-tab = The next tab in the title, as the modes of Find; after a count, the tab of that number
help-dialog-prev-tab = The previous tab in the title; after a count, as many before
# Ctrl+PgDn and Ctrl+PgUp while typing in a field, or in the filter of the search of a tree.
help-dialog-next-tab-insert = The next tab in the title, as the modes of Find
help-dialog-prev-tab-insert = The previous tab in the title
help-next-field = Next field or button; in this help, the sections or the text
help-prev-field = Previous field or button; in this help, the sections or the text
help-confirm = Press the button with the focus
help-toggle = Switch the check box, open the list of the combo box, or press the button
help-dialog-cancel = Cancel, or close this help
help-field-home = Start of the line
help-field-first-non-blank = The first character of the line that is not blank
help-field-end = End of the line
help-field-prev-line = The first character of the line above that is not blank; an operator takes the lines
help-field-next-line = The first character of the line below that is not blank; an operator takes the lines
help-field-this-line = The first character of the line that is not blank; with a count, of the line a count less one below; d _ deletes the line as d d
help-field-backspace = Delete the character before the cursor
help-field-delete = Delete the character at the cursor
help-field-delete-to-start = Delete to the start of the line
help-field-delete-to-end = Delete to the end of the line
help-field-delete-word = Delete the word before the cursor
help-field-left = One character left
help-field-right = One character right
help-field-char-forward = One character right; from the end of a line, to the start of the next
help-field-char-backward = One character left; from the start of a line, to the end of the one before
help-field-word-forward = The start of the next word
help-field-word-backward = The start of the word before the cursor
help-field-word-end = The end of the word
help-field-big-word-forward = The start of the next word, where only blanks part words
help-field-big-word-backward = The start of the word before, where only blanks part words
help-field-big-word-end = The end of the word, where only blanks part words
help-field-find = The next character typed after it, in the line
help-field-find-back = Back to the character typed after it
help-field-till = Right before the next character typed after it
help-field-till-back = Back to right after the character typed after it
help-field-repeat-find = Find again, as the last f, t, F, or T
help-field-repeat-find-back = Find again, the other way
help-field-insert = Insert mode, before the cursor
help-field-append = Insert mode, after the cursor
help-field-insert-at-start = Insert mode, at the start of the line
help-field-append-at-end = Insert mode, at the end of the line
help-field-visual = Visual mode: select from here to the cursor
help-field-normal = Normal mode
help-field-normal-once = One command of Normal mode, then Insert mode again
help-field-substitute = Delete the character at the cursor, then Insert mode
help-field-substitute-line = Delete the text of the line, then Insert mode
help-field-change-to-end = Delete to the end of the line, then Insert mode
help-field-replace = Replace the character at the cursor with the one typed after it
help-field-toggle-case = Switch the case, and move on
help-field-delete-operator = Delete what the motion after it moves over, or the line for d d; in Visual mode, the selection
help-field-change-operator = Delete as d does, then Insert mode
help-field-yank-operator = Copy what the motion after it moves over to a register, or the line for y y
help-field-put-after = Put the text of the register after the cursor
help-field-put-before = Put the text of the register before the cursor
help-field-undo = Undo the last change
help-field-redo = Redo what undo took back
help-field-paste-register = Put the text of the register typed after it
help-field-literal = Type the next key as it is
help-rename-confirm = Rename to the name typed
help-rename-cancel = Keep the name as it was
help-command-up = The line above; from the first line, the command before in the history of the panel's host
help-command-down = The line below; from the last line, the command after in the history
help-command-visual-up = The line above
help-command-visual-down = The line below
help-command-older = The command before in the history of the panel's host
help-command-newer = The command after in the history; after the last, what was typed
help-user-screen = The output of commands, in place of the panels; g < again, Enter, q, or Esc brings them back
help-command-history = The command history: filter it, and take a command of this host or another
help-command-home = Start of the line
help-command-end = End of the line
help-command-new-line = A new line in the command; Shift+Enter where the terminal tells it from Enter
help-command-normal = Normal mode, to edit the command with vim's keys
help-command-run = Run the command; after a \ at the end of the line, a new line
help-command-complete = Complete the word before the cursor, as vim's :! does: the first word as a command of $PATH, the others as files, escaped for the shell; on a host, files there
help-command-close = Close the command line
help-command-cancel = Close the command line; after Ctrl+f, leave Insert mode for Normal mode, as in vim's window of the command line
# The tips after the keys: a title for each, then its points, a line or two each.
help-tip-modes = Modes
help-tip-modes-keys = Keys are vim's, in its modes; the F-keys of the panels are mc's, in Normal and Visual mode and in quick search.
help-tip-modes-fields = Text fields open in Insert mode, where characters are text; Esc goes to Normal mode, and Esc there closes.
help-tip-modes-close = Quick search and the command line close on Esc, as vim's search and command line do.
help-tip-modes-line = The line above the F-key bar says the mode, NORMAL, INSERT, or VISUAL, and the window that has the keys, as INSERT · Dialog, or INSERT · Path field where Tab completes; quick search and the command line are typed there in its place, as in vim. (insert) is the one command of Normal mode after Ctrl+o. The cursor is a bar in Insert mode.
help-tip-modes-alt = Alt and a key stand for Esc and the key in Insert and Visual mode and in the panels, but on a password, and in the dialogs and the pull-down menu, where Alt and a highlighted letter act on what has it.
help-tip-modes-ctrl-slash =
    Press Ctrl+/ to add Alt to the next key. For example, Ctrl+/ 2 works like Alt+2.
    Alt appears above the F-key bar. Repeating Ctrl+/ keeps it there. Esc or Ctrl+[ cancels.
    Without the kitty keyboard protocol, try Ctrl+7 or Ctrl+_ if Ctrl+/ does not work.
help-tip-modes-cancel = Ctrl+c closes or cancels in every mode.
help-tip-counts = Counts and registers
help-tip-counts-count = In Normal mode, a count goes before a command: 5j goes five rows down, 3G to the third row, 2g t to the second tab, and d3w deletes three words.
help-tip-counts-register = In text fields, "a names a register, which every field shares, and A appends to it.
help-tip-lists = Lists
help-tip-lists-open = The lists open in Insert mode, typing in the filter: Esc goes to the rows, in Normal mode, / types in the filter again, and Esc there closes the list.
help-tip-lists-jump = In the zoxide window, what is typed filters its directories, or, in the plain search mode, is keywords, as z takes them in a shell.
help-tip-workspaces = Workspaces
help-tip-workspaces-what = A workspace holds the tabs of both panels: where each is, its sort order, and the row under its cursor.
help-tip-workspaces-list = t w and F9 → Window → Workspace list… list them; restoring one replaces every tab.
help-tip-command = Command line
help-tip-command-open = In panels and viewers, ! opens a shell prompt. : accepts only :!command.
help-tip-command-run =
    Commands run in the active panel's directory. A key brings back the panels or the viewer.
    cd and export last for one command. Ctrl+z offers to resume it.
help-tip-command-shell = The shell of Configuration → Command line → Shell runs it, $SHELL -i -c at first: interactive, it has the aliases and functions of its rc files. F4 on a host gives the host its own; ! $SHELL starts a shell of its own in the shell.
help-tip-pulldown = Pull-down menu
help-tip-pulldown-letters = Alt and the highlighted letter of a menu open it, and Alt and that of a command run it.
help-tip-dialogs = Dialogs
help-tip-dialogs-letters = Alt and a highlighted letter press its button, switch its check box, open the list of its combo box, or put the focus in its field, from anywhere in the dialog; in the open list, Alt and a letter take its choice. In Configuration, Alt and a digit open a category, and in this help, Alt and a letter show a section.
help-tip-dialogs-combo-box = A combo box, a choice in brackets with an arrow, in the colors of a text field, opens its list of choices with Space, Alt and its letter, or a click; j and k move in the list, Enter takes the choice, and Esc keeps the one it had. In Configuration, h and l take the choice before and the next without the list.
help-tip-key-hints = Key hints
help-tip-key-hints-show = After a key that starts longer sequences, such as g or Ctrl+w, the keys that can follow show after a moment, and wait for one.
help-tip-key-hints-keys = Esc closes them, and Backspace takes back the last key, or closes them when none is typed.
help-tip-key-hints-list = Ctrl+k lists the keys that can be typed now, whole, after those typed, whether the hints show or not: what is typed filters the list, and Enter runs the command under the cursor.
# The Search modes section, after Keys: how the fields that search match, and whether case
# counts, each a title, then a paragraph, then a line for each glyph at the end of the fields,
# which goes before it.
help-modes-ways = How it matches
help-modes-ways-where = Quick search, the filters of the lists (the location menu, the tab menu, the zoxide window, the workspaces, the command history, and the key hints), the Pattern field of f / and that of f f, and the filter of what they found (/), the pattern of g +, and the search of this help (/) open in the default search mode of Configuration the first time, or in their own way if they have not that one; then each opens as it was last, until Noon Commander quits. The last glyph at the end of each field says which; Ctrl+s Ctrl+s in the field, or a click on the glyph, goes to the next for that field alone, and Ctrl+s p, f, r, or g to plain text, fzf, a regular expression, or a shell pattern, of those it has. The glyph is crossed out while what is typed is no regular expression, or, in the Glob and Exclude fields, no glob; a faint glyph, of the way or of the case, does not switch, as the field has that one alone.
help-modes-plain = Plain: the text anywhere.
help-modes-fzf = fzf: the letters typed in order, not necessarily together, best match first. Words separated by spaces must all match; 'word matches as it is, ^word at the start, word$ at the end, and !word where it is not.
help-modes-regex = Regular expression: a match anywhere in the text.
help-modes-glob = Shell pattern, in g + and g -, the Glob field of f /, and the Pattern and Exclude fields of f f: *, ?, [a-z], and { "{" }a,b{ "}" }, which the whole name must match; with --full-path checked in its Options, f f matches its Pattern against the whole path.
help-modes-case = Whether case counts
help-modes-case-where = Every field starts with smart case. The glyph before the mode says whether case counts; Ctrl+s Ctrl+c or Ctrl+s c, or a click on it, goes round smart case, ignore case, and match case, and Ctrl+s a, i, or m goes to one. The Glob field of f / tells case apart in all its globs alike, with smart case once one of them has a capital letter; the Exclude field of f f always does, as fd does.
help-modes-smart = Smart case: case counts only once what is typed has a capital letter.
help-modes-ignore = Ignore case: a and A are the same letter.
help-modes-match = Match case: a and A are different letters.
help-key-hints = The keys that can be typed now and what they do, in a list to filter and run from
help-key-hints-run = Close the list and run the command, with the count typed before Ctrl+k
help-key-hints-close = Close the list
help-alt = Add Alt to the next key. Esc or Ctrl+[ cancels
help-register = The register for the next command: a … z, which text fields share, and A … Z to append to it

## Key hints, as which-key shows them (src/tui/which_key): the keys that can follow those
## typed so far, at the bottom of the panels. Prefix: which-key-.

# The title while no key is typed; otherwise it is the keys typed, such as Ctrl+w.
which-key-title = Keys
# After a key that starts longer sequences: how many.
which-key-more = { $count ->
        [one] +{ $count } key
       *[other] +{ $count } keys
    }
# In the last cell, after a chevron down, for the keys that do not fit.
which-key-hidden = { $count } more…
# On the bottom of the frame.
which-key-close = Ctrl+k lists, Esc closes, Backspace goes back

## Host settings, F4 on a host (src/tui/app), saved to hosts.toml. Prefix: host-.

# Title: the host alias.
host-edit-title = Host { $host }
# Field labels.
host-start-dir = &Remote directory:
# Faint in the empty field: the directory opened on connect without one.
host-start-dir-placeholder = the home directory
# Where the other panel goes when the host opens; empty, it stays where it is.
host-other-dir = Other panel &directory:
# Faint in the empty field.
host-other-dir-placeholder = optional: a local path, / or ~/…
host-remember-dir = Re&member the last directory in this session
# Words, as Command line → Shell in the Configuration dialog; empty, that one counts, and the
# field shows it faint.
host-run = &Shell:
# The reason is one of the config-run- errors.
host-run-invalid = Shell: { $reason }
# Over why, on a line of its own, which names the file.
host-save-error = Cannot save the host settings
# The other panel directory must be a local path.
host-other-dir-invalid = The other panel directory must start with / or ~/

## Marking by pattern, g + and g - (src/tui/app). Prefix: pattern-. As mc's + and -.

# Dialog titles.
pattern-select = Select
pattern-unselect = Unselect
# The prompt of the pattern, whose field ends with the glyphs of whether case counts and how it
# matches (shell patterns, text, or a regular expression), as every field that searches does.
pattern-text = &Pattern:
# Check box: leave directories alone.
pattern-files-only = &Files only

## Go to directory, g d (src/tui/app, src/tui/cd). Prefix: goto-. mc's Quick cd.

goto-title = Go to directory
# Above the field: a path as cd takes it in a shell, with ~, .., -, and host:path.
goto-prompt = &Path:

## Making directories, F7 (src/tui/app). Prefix: mkdir-. As in mc.

mkdir-title = Create a new directory
# Above the name field; the name under the cursor is filled in.
mkdir-prompt = &Enter directory name:
# Over the path and why, each on a line of its own.
mkdir-error = Cannot create the directory

## Saving a file, as Save… of the checksums does (src/tui/save). Prefix: save-. The title comes
## from what saves.

# Above the field, with the name offered: a name or a path, from the panel's directory.
save-prompt = &File name:
# Over the path and why, each on a line of its own.
save-error = Cannot save the file

## The window of a running job (src/tui/progress). Prefix: job-.

# While a job counts what it has to do.
job-scanning = Counting…
# On a line of its own, between the entry a copy is at and where it puts it, as in Far:
# /home/u/a.jpg, to, nas:/backup/a.jpg. Until the first entry, between the directory of what
# it copies and where it copies it.
job-to = to
# Under it, the files found so far: any entry but a directory, symlinks among them. Each count
# of the line has a letter for what it counts, to keep the line short. After the directories,
# job-skipped and job-errors, each once there is some.
job-found-files = F: { $count }
# The directories found so far, 0 too.
job-found-dirs = D: { $count }
# As the job works, the files done or skipped, of all, as a pair: F: 150/1,000. While a move
# renames what it was given, whose kinds it learns only as it renames each, the entries done or
# skipped, of all, alone: 3/5.
job-files = F: { $count }
# The directories done or skipped, of all, as a pair, 0/0 too: D: 12/234.
job-dirs = D: { $count }
# After them, on the same line, once there is one: the entries a job left as they were, skipped
# after a failure or as their names were taken, or directories kept as something in them was.
# The number stands out in the color of what warns.
job-skipped = S: { $count }
# Once there is one, the failures it skipped, asked about or not; one that a retry put right is
# none. The number stands out in the color of errors.
job-errors = E: { $count }
# Two parts of the line of the counts, such as F: 150/1,000 and D: 12/234, or D: 12/234 and
# S: 3. Only the blanks between them count: the parts keep their order.
job-parts = { $first }   { $second }
job-aborting = Aborting…
# Abort, or Esc, in the window of a running job or the list of jobs, under the job's title: Yes
# aborts it, No, the default, lets it go on.
job-abort-ask = Abort the job? What it has done is not undone.
# The same, for a job that waits for other jobs to finish: Yes takes it away, No, the default,
# lets it wait. Once it starts, the question above takes its place.
job-abort-ask-waiting = Abort the job? It has not started yet.
job-abort-edit = Stop sending the changes and open recovery options if the upload did not finish?
# In place of what the job does while it waits for a host whose connection was lost.
job-away = Waiting for { $host } to connect…
# In place of what the job does while the SFTP server of a host it works on has sent nothing
# for a few seconds while requests wait: for how long, as M:SS or H:MM:SS, which runs.
job-quiet = { $host } has not answered for { $time }
# The time a job has counted and worked, without the time it waited for answers: M:SS or
# H:MM:SS. On the line of the counts, against its right side, its colon under those of the
# times left of job-pace-left, the number right-aligned under theirs. None while the job waits
# its turn.
job-elapsed = Time: { $elapsed }
# For a job that moves data, on the line under its gauge, and under the gauge of the file at
# hand, after the bytes: its speed, in a column that stays in place whatever the sizes before
# it, such as 25.0M/100M   Speed: 2.0M/s. The speed is job-speed, or job-unknown until it is
# known.
job-pace-speed = Speed: { $speed }
# Against the right side of the same line: its time left, as M:SS or H:MM:SS, or
# job-unknown-time until it is known, such as ETA: 0:40. The times left of the lines and
# job-elapsed under them line up their colons, their numbers right-aligned in room for the
# widest: ETA:  3:47 over ETA: 17:55.
job-pace-left = ETA: { $left }
job-unknown-time = -:--
# In place of a speed a job does not know yet.
job-unknown = -
# The speed over the last few seconds: the size with its unit, such as 1.5M. In the list of
# jobs too, in a column before the time left, once it is known.
job-speed = { $size }/s
# After the gauge: how far the job is. On the line under it, its bytes done of all, as a pair
# of sizes with their units, such as 25.0M/100M: those copied or hashed, or those of the files
# removed; under the gauge of the file at hand over it, those of the file, its size for the
# second. As the job counts, no percentage, and the size of the files found so far alone, such
# as 4.2G, where the pair will be. In the list of jobs too, as its state, once it works. With a
# tenth, which 100.0 has only once the job or the file is done.
job-percent = { NUMBER($percent, minimumFractionDigits: 1, maximumFractionDigits: 1) }%
# While a job waits for others to finish, as transfer.parallel_jobs allows.
job-waiting = Waiting for other jobs to finish…
# In place of what the job does while Pause holds it, until Resume: for how long, as M:SS or
# H:MM:SS, which runs.
job-paused = Paused for { $time }

## The list of jobs, f j (src/tui/jobs), as mc's Background jobs. Prefix: jobs-.

jobs-title = Jobs
jobs-none = No jobs are running.
# The button that brings the selected job to the front, in its window.
jobs-show = &Show progress
# How far a job is, in the list, in a column of 9.
jobs-state-waiting = waiting
jobs-state-counting = counting
jobs-state-aborting = aborting
jobs-state-paused = paused
# A job that waits for the answer to a question: a failure, or a taken name.
jobs-state-asking = asking
# A job that waits for a host whose connection was lost.
jobs-state-away = offline
# A job on a host whose SFTP server has sent nothing for a few seconds while requests wait.
jobs-state-quiet = no answer
# The time left of a job that moves data, in a column of 12, once it is known.
jobs-left = ETA { $left }
# The button that sends the job behind the panels, where it goes on.
job-background = Send to &background
# The button that holds the job between operations, and in its place the one that lets it go on,
# in the window of a job and in the list of jobs.
job-pause = &Pause
job-resume = &Resume
# At the top right while jobs run in the background: how many, and how far they are together,
# with a tenth, as job-percent.
jobs-count = { $count ->
        [one] { $count } job
       *[other] { $count } jobs
    }
jobs-running = { jobs-count } { job-percent }
# After jobs-running, while jobs in the background wait for the user or a host: how many of
# them wait for the most pressing of what they wait for, in the words of the list of jobs;
# $state is away, quiet, asking, or paused.
jobs-awaits = { $state ->
        [away] { $count } offline
        [quiet] { $count } no answer
        [asking] { $count } asking
       *[paused] { $count } paused
    }
# Both, which then stand out in bold and the colors of warnings.
jobs-running-awaits = { $running }, { $awaits }
# F10 and Z Z.
quit-title = Quit
quit-ask = Quit Noon Commander?
quit-checking-edits = Checking temporary files…
quit-edits = { $count ->
        [one] { $count } edited file was left in temporary storage. The system may remove it.
       *[other] { $count } edited files were left in temporary storage. The system may remove them.
    }
quit-jobs = { $count ->
        [one] { $count } job is still running. Quit and stop it?
       *[other] { $count } jobs are still running. Quit and stop them?
    }
# What quitting still waits for, each on a line of stderr once its wait takes a second, after
# the terminal is the shell's again (src/tui/tasks): the jobs told to stop, which clean up, the
# files that Save… writes, and the renames of Shift+F6, then the connections, and the changes
# of config.toml, hosts.toml, workspaces.toml, history.toml, and recent.toml.
quit-waiting-jobs = Waiting for the jobs to stop…
quit-waiting-files = Waiting for the files to be saved…
quit-waiting-renames = Waiting for the renames to end…
quit-waiting-connections = Waiting for the connections to close…
quit-waiting-saves = Waiting for the changes to be saved…
# A wait of quitting that ran out after five seconds, on a line of stderr after its Waiting line.
quit-late-jobs = The jobs did not stop in time and may have left unfinished files
quit-late-files = Some files were not saved in time and may be left unfinished
quit-late-renames = Some renames did not end in time and may have left a file under another name
quit-late-connections = The connections did not close in time
quit-late-saves = Some changes were not saved in time and may be lost

## The marked entries that F8, F5, F6, f E, and f # take (src/tui/app). Prefix: marked-.

# How many of them are files and how many directories, in the messages that name them, which
# pass on their own $files and $dirs; symlinks to directories count as directories. One of the
# two may be 0, never both.
marked-entries = { $dirs ->
        [0] { $files ->
                [one] { $files } file
               *[other] { $files } files
            }
       *[other] { $files ->
                [0] { $dirs ->
                        [one] { $dirs } directory
                       *[other] { $dirs } directories
                    }
               *[other] { $files ->
                        [one] { $files } file
                       *[other] { $files } files
                    } and { $dirs ->
                        [one] { $dirs } directory
                       *[other] { $dirs } directories
                    }
            }
    }

## Deleting, F8 (src/tui/app). Prefix: delete-. As in mc.

delete-title = Delete
delete-file = Delete file "{ $name }"?
delete-directory = Delete directory "{ $name }" and everything in it?
delete-many = Delete { marked-entries }?
# Above the entry the job works on.
delete-deleting = Deleting
# Over the path and why, each on a line of its own.
delete-error = Cannot delete

## Attributes, f E (src/tui/app/attributes.rs). Prefix: attributes-.

attributes-follow-links = { $count ->
        [one] Following { $count } symlink
       *[other] Following { $count } symlinks
    }
attributes-link-owners = { $count ->
        [one] { $count } symlink: owner and group only
       *[other] { $count } symlinks: owner and group only
    }
attributes-skip-other = { $count ->
        [one] Skipping { $count } unsupported entry
       *[other] Skipping { $count } unsupported entries
    }
attributes-link-unavailable = Cannot read the symlink's permissions
attributes-unsupported = The target is not a regular file or directory
attributes-unresolved = { $count ->
        [one] Skipping { $count } symlink: { $reason }
       *[other] Skipping { $count } symlinks. First error: { $reason }
    }
attributes-changing = Changing attributes

## Copying, moving, and making links, F5, F6, Shift+F5, f s, f v, and f l (src/tui/transfer,
## src/tui/app): one dialog, as in mc, whose words alone differ. Prefix: transfer-. $kind is copy,
## move, symlink, relative-symlink (a symlink that holds the path from where it is), or hard-link.

transfer-title = { $kind ->
        [move] Move
        [symlink] Symlink
        [relative-symlink] Relative symlink
        [hard-link] Hard link
       *[copy] Copy
    }
# Above the target field, which opens with the other panel's directory, or with the name itself
# after Shift+F5; the & marks its letter. A new name in the field of a move renames; that of a
# link names the link.
transfer-one = { $kind ->
        [move] &Move "{ $name }" to:
        [symlink] &Symlink to "{ $name }" at:
        [relative-symlink] &Relative symlink to "{ $name }" at:
        [hard-link] &Hard link to "{ $name }" at:
       *[copy] &Copy "{ $name }" to:
    }
transfer-many = { $kind ->
        [move] &Move { marked-entries } to:
        [symlink] &Symlinks to { marked-entries } at:
        [relative-symlink] &Relative symlinks to { marked-entries } at:
        [hard-link] &Hard links to { marked-entries } at:
       *[copy] &Copy { marked-entries } to:
    }
# The check box under the field, for moves too: where a move copies, between file systems. Links
# have none.
transfer-preserve = &Preserve attributes
# Above the entry the job works on.
transfer-working = { $kind ->
        [move] Moving
        [symlink] Linking
        [relative-symlink] Linking
        [hard-link] Linking
       *[copy] Copying
    }
# Over the target and why a copy, a move, or links cannot start, each on a line of its own.
transfer-error = { $kind ->
        [move] Cannot move to
        [symlink] Cannot make a symlink at
        [relative-symlink] Cannot make a symlink at
        [hard-link] Cannot make a hard link at
       *[copy] Cannot copy to
    }
transfer-same = The source and the target are the same
# The target is in a source directory.
transfer-into-itself = It is in { $path }
# A link to a local file on a host, or the other way round.
transfer-link-elsewhere = A link goes on the machine of what it leads to

## What a job could not do to a path, over the path and why, each on a line of its own
## (src/tui/app). Prefix: step-.

# Find what the entry is: its kind, size, and times.
step-inspect = Cannot read the attributes of
step-list = Cannot read the directory
step-read = Cannot read
step-create = Cannot create
step-write = Cannot write to
# Its permissions or times.
step-set-attributes = Cannot set the attributes of
step-rename = Cannot rename
step-remove = Cannot delete

## The failures that come after one in a job, in the combo box The rest of its dialog, which
## comes only where entries come after it (src/tui/app). Prefix: failure-. Ask each time is
## copy-exists-ask. The same code is the number in parentheses after the reason.

failure-skip-all = Skip every failure
failure-skip-same = Skip failures with the same code

## A taken name in a copy or a move (src/tui/app). Prefix: copy-.

# Over the path of the file there.
copy-exists-title = File exists
# The file to copy and the file there, each on a line that views it: its name on the left, its
# size and time on the right. The size is copy-exists-size or copy-exists-unknown; the time is a
# date and a time of the region, to the second.
copy-exists-new = &New
copy-exists-existing = E&xisting
copy-exists-file = { $size }  { $time }
# In bytes, written as the region writes numbers.
copy-exists-size = { $bytes ->
        [one] { $bytes } byte
       *[other] { $bytes } bytes
    }
# One character, in place of a size that a file does not tell, as from a server that does not,
# and of each digit and letter of a time it does not tell, in the shape of a time of the region,
# as job-unknown: ---------- --:--:--. What a save of checksums writes has no time yet.
copy-exists-unknown = -
# A combo box of what to do about the taken names that come after this one: ask about each, do
# what the button pressed now does, or replace each file there that is older, smaller, or larger
# than the new one, or not of its size, and leave the others.
copy-exists-rest = &The rest:
copy-exists-ask = Ask each time
copy-exists-same = Same as this one
copy-exists-older = Overwrite if older
copy-exists-smaller = Overwrite if smaller
copy-exists-larger = Overwrite if larger
copy-exists-size-differs = Overwrite if the size differs
# Use another name…: a name or path relative to the directory of the existing file. It opens
# with a name that is free there.
copy-rename-title = Rename
copy-rename-prompt = &New name:

## Copying the entry under the cursor beside it, Shift+F5 (src/tui/app), in the dialog of F5
## with its name in the field, as in mc. Prefix: duplicate-.

duplicate-not-utf8 = "{ $name }" cannot be edited: the name is not valid UTF-8; F5 can copy it

## Renaming in place, Shift+F6 (src/tui/app, src/tui/tasks). Prefix: rename-.

# Over the path and why, each on a line of its own.
rename-error = Cannot rename
# Why a rename, or a save, does not go to a name that a directory has.
rename-dir-exists = A directory has that name
# The name of the file that had the new name, or the name a save went to: put aside to make
# way, it could not go back, as when the connection is lost. Then, on lines of its own, why the
# rename failed, which its code follows.
rename-left-aside =
    The original file may be under "{ $name }"
    { $reason }
# The new name of a rename that quitting waited for, which a file has: with no one to ask what
# to do, it is a failure, under rename-error and the path of the entry renamed.
rename-taken = "{ $name }" already exists
# A name with a slash, or . or ..: renaming only gives a new name in the same directory.
rename-invalid = "{ $name }" cannot be a name: renaming does not move
rename-not-utf8 = "{ $name }" cannot be edited: the name is not valid UTF-8; F6 can rename it

## Symlinks (src/tui/app): changing what one holds, f S, as mc's Ctrl+x Ctrl+s, and going where
## one leads, g s. Prefix: symlink-.

# Panel status and Attributes: keep the name first and the stored path last. A narrow line
# cuts the name at the end and the path at the start. The arrow follows the icon setting.
symlink-name = { $name } { $arrow } { $target }
symlink-edit-title = Edit symlink
# Above the field, which opens with what the symlink holds, as stored: a path, absolute or from
# the directory of the symlink.
symlink-edit-prompt = &Symlink "{ $name }" points to:
# Over the path of the symlink and why, each on a line of its own.
symlink-edit-error = Cannot change the symlink
symlink-edit-not-utf8 = "{ $name }" cannot be edited: what it holds is not valid UTF-8
# Over the path of the symlink and why, each on a line of its own.
symlink-follow-error = Cannot follow the symlink
# f S or g s on an entry that is not a symlink.
symlink-not = "{ $name }" is not a symlink

## Checksums, f # (src/tui/app, src/tui/sums). Prefix: checksum-.

checksum-title = Checksum
# Above the algorithm. Directories count with the files in them.
checksum-one = Checksum of "{ $name }"
checksum-directory = Checksums of the files in "{ $name }"
checksum-many = Checksums of { marked-entries }
# The label of the combo box of the algorithms.
checksum-algorithm = &Algorithm:
# Above a field for a checksum to compare with, as a download page gives it.
checksum-expected = &Expected checksum:
# Faint in that field while it is empty. A line of a checksum file is one that sha256sum and its
# kin print: the checksum, then the file's name.
checksum-expected-placeholder = optional: a hex checksum or a line of a checksum file
# Faint in that field where it is disabled: for a directory, or more than one entry.
checksum-expected-single-placeholder = only for a single file
# A check box: also hash the file under the cursor of the other panel, and compare the two.
checksum-compare = &Compare with { $path }
# The names of the algorithms, the choices of the combo box with their letters, which Alt and
# they take in its open list; the title of the window of the checksums without them.
checksum-sha256 = SHA-&256
checksum-sha512 = SHA-&512
checksum-sha1 = SHA-&1
checksum-md5 = &MD5
checksum-blake3 = &BLAKE3
checksum-expected-invalid = "{ $text }" is not a checksum: it takes the hex digits of an MD5, SHA-1, SHA-256, BLAKE3, or SHA-512 checksum.
# Above the file the job reads.
checksum-hashing = Hashing
# Over the path and why, each on a line of its own.
checksum-error = Cannot read
checksum-no-files = There are no files to hash.
# In place of the checksum of a file that was skipped after a failure.
checksum-skipped = skipped
checksum-matches = Matches the expected checksum.
checksum-differs = Does not match the expected checksum.
checksum-same = The files are the same.
checksum-different = The files differ.
# The title of the dialog of saving them.
checksum-save-title = Save checksums

## The viewer, F3 (src/tui/app). Prefix: viewer-. Its own text is in crates/noc-viewer.

# Over the path and why, each on a line of its own.
viewer-error = Cannot view
# A part after the first could not be read; the viewer keeps what it holds.
viewer-read-error = Cannot read more of
# The file changed between two parts the viewer read; it reads it again from the start.
viewer-changed = { $path } changed; reading it again.
# The viewer followed the end of the file, F, and could no longer look at it, for this reason.
viewer-follow-stopped = Stopped following { $path }: { $reason }
# ] f or [ f in the viewer of a file whose directory could not be listed, for this reason.
viewer-list-error = Cannot list { $path }: { $reason }
# The window over the viewer while it reads a part of the file that takes a while. Under its
# gauge, how much of the part it has read, as a pair of sizes, such as 4.0M/16.0M, then how
# fast it reads and how long it has left, in the words of a job's: job-pace-speed and
# job-pace-left.
viewer-reading = Reading
# Where the part starts in the file, of the size of the file, as a pair; sizes are short, as
# 32.0M/100M.
viewer-read-at = At { $place }
viewer-read-at-unknown = At { $offset }

## Comparing, f c (src/tui/app): what differs between the files, or the directories, under the
## cursors of both panels, in the viewer. Prefix: diff-.

# The title of the viewer: the path under the cursor of the active panel, then of the other.
diff-title = { $left } ↔ { $right }
# The title of the dialog with OK that says one of the two below.
diff-dialog = Diff
# In a dialog, where a panel has nothing under its cursor.
diff-nothing = Nothing to compare under the cursors of both panels.
# In a dialog, where the two are not both files or both directories.
diff-kinds = Diff compares two files, or two directories.
diff-only-in = Only in { $dir }: { $name }
diff-types = { $left } and { $right } have different types.
diff-special = Cannot compare special or unknown entries: { $left } and { $right }.
diff-tree-error = { $path }: { $reason }
diff-symlink = Symlink
diff-ask-pairs = Download matching files as needed, one pair at a time?
diff-abort-ask = Abort the comparison?
diff-aborted = Comparison aborted.
diff-comparing = Comparing
diff-scanning = Scanning
diff-downloading = Downloading { $bytes }
diff-formatting = Formatting differences…
diff-skipped = Skipped { $path }
diff-copy-error = Cannot write the temporary copy of
diff-counts = { $dirs ->
    [one] { $dirs } dir
   *[other] { $dirs } dirs
} · { $files ->
    [one] { $files } file
   *[other] { $files } files
} · { $differences ->
    [one] { $differences } difference
   *[other] { $differences } differences
}
# An info callout below the viewer's title when diff found no differences.
diff-same = No differences.
# A warning under the viewer's title, above the differences diff could report.
diff-trouble = Not all compared: { $reason }
# Over the path and why, each on a line of its own.
diff-error = Cannot compare
diff-not-installed = diff is not installed: cannot run { $program }. Get it from https://www.gnu.org/software/diffutils/, or set its path in Tools → Configuration.
# The Diff dialog lists the remote paths that need local copies, one per line.
diff-ask-copy = { $count ->
    [one] diff cannot compare it where it is. Copy it here first?
   *[other] diff cannot compare them where they are. Copy them here first?
}
# A check box under the question: with it, the app copies from the hosts named from then on without
# asking. $other is the second host, where there are two.
diff-ask-remember = { $count ->
    [one] Copy from { $host } &without asking until Noon Commander quits
   *[other] Copy from { $host } and { $other } &without asking until Noon Commander quits
}

## Editing, F4 (src/tui). Prefix: edit-. The editor of [edit] editor, else of $VISUAL or $EDITOR, or another in PATH.

# Over the path and why, each on a line of its own.
edit-error = Cannot edit
edit-copy-path = Local copy: { $copy }
edit-copy-kept = Could not safely remove the edited copy
edit-copy-unsent = The local changes may not have reached the host.
edit-copy-unchecked = The upload succeeded. Verification of the local copy was cancelled.
edit-copy-changed = The local copy changed while it was being sent back.
edit-save-unchecked = The file was saved. Verification of the temporary copy was cancelled.
edit-save-changed = The temporary copy changed while it was being saved.
edit-exited = The editor exited with { $status }
# The remote path comes first, then any error and the path of the copy that F4 kept.
edit-review-changes = Review changes
edit-upload-not-started = Upload not started
edit-upload-failed = Upload failed
edit-original-aside = The original file may still be on the host at "{ $path }".
edit-temporary = Keep leaves a temporary copy the system may remove:
edit-kept-stopped = The upload did not finish.
edit-save-title = Save as a local file
edit-save-failed = Could not save a local copy:
# Why the editor did not run.
edit-cannot-run = Cannot run { $program }: { $reason }
# Why F4 cannot edit a symlink on a host: its SFTP server resolves paths without following
# symlinks, so F4 cannot tell which file to copy and send back to.
edit-link-unresolved = The host does not tell where the symlink leads.
# Asked before the editor opens a file that looks binary, or a large one, with Edit and Cancel,
# Cancel the default. A file looks binary with a NUL byte among its first 8000 bytes, as git
# tells one; a large one is larger than edit.large_mib. Sizes are short, as 812M.
edit-ask-title = Edit
edit-ask-binary = "{ $name }" looks like a binary file: an editor may damage it as it saves it. Edit it anyway?
edit-ask-large = "{ $name }" is { $size }: an editor may take long to open it. Edit it anyway?
edit-ask-binary-large = "{ $name }" looks like a binary file, and is { $size }: an editor may damage it as it saves it. Edit it anyway?
# On a line of its own under the question, for a file on a host, which is copied here first.
edit-ask-remote = It is copied from { $host } first.
# Asked, under edit-ask-title, before the edited copy of a file on a host goes over that file,
# which changed on the host while it was edited: under the path of the file there. Then, each on
# a line that views its file, the edited copy and the file there, with their sizes and times as
# copy-exists-file writes them; then where the copy stays, the path on the next line. Buttons:
# Overwrite, Use another name… (puts the copy beside it), and Cancel, the default.
edit-changed = It changed while it was edited.
edit-changed-edited = &Edited
edit-changed-host = On the &host
edit-changed-kept = Cancel keeps the changes in

## Opening externally, g x (src/tui). Prefix: open-. The program the desktop has for the file:
## open on macOS, xdg-open on Linux.

# Over the path and why, each on a line of its own.
open-error = Cannot open
# Why the opener did not run.
open-cannot-run = Cannot run { $program }: { $reason }

## The command line of ! and : (src/tui). Prefix: command-. Commands run with shell.run, or a
## host's run, by default $SHELL -i -c.

# A command after : that Noon Commander does not have.
command-unknown = Unknown command: { $command }. :!command runs a shell command.
# The shell, or ssh for a host, did not start or could not be waited for; over why, on a line of
# its own.
command-error = Cannot run { $program }
# Over why the command could not run at all, as without a connection to the host.
command-failed = Cannot run the command
# Printed in the terminal after a command, with the panels hidden.
command-exit-code = The command exited with { $code }.
command-signal = The command was ended by signal { $signal }.
command-press-key = Press any key to return to Noon Commander.
# A command was stopped, as by Ctrl+z, and waits: a mark, as those of failures, then the keys of
# a dialog's OK and Cancel, as Enter and Esc.
command-stopped-mark = [stopped]
command-stopped-keys = { $resume } continue · { $end } end
# The same, once the command was asked to end and went on, as one that takes no SIGHUP: now the
# key kills it.
command-stopped-kill-keys = { $resume } continue · { $end } kill
# Stays on the screen after a command that failed, after the key it waited for.
command-exit-mark = [exit { $code }]
command-signal-mark = [signal { $signal }]
# The window of the command history, q : in a panel or on the command line in Normal mode.
history-title = Command history
# Which commands the window shows; Tab switches.
history-this-host = { $host } ⇄ all
history-all-hosts = all hosts ⇄ this one
# The host of commands that ran on this machine.
history-local = local
# After the first line of a command of several: how many more it has.
history-more-lines = +{ $count }
history-none = No commands yet. Commands run with ! and : come here.
# When the filter leaves no command.
history-nothing = No command matches.
# history.toml could not be read or written; over why, on a line of its own, which names the
# file.
history-error = Cannot keep the command history

## File attributes (src/tui/dialog). Prefix: permissions-.

permissions-title = Attributes
permissions-selection = S&election
permissions-recursive = &Recursive
permissions-files = F&iles
permissions-directories = &Directories
permissions-keep-placeholder = keep
permissions-one-file-system = One file syste&m
permissions-symlink-read-only = Symlink permissions are read-only.
permissions-follow-outside = Links can lead outside the selected directories.
permissions-owner = Owner
permissions-group = Group
permissions-uid = O&wner (UID):
permissions-gid = Grou&p (GID):
permissions-identity = { $name } ({ $id })
permissions-checking-owner = Checking owner and group…
permissions-invalid-id = Enter an ID from 0 to 4294967294.
permissions-unknown-user = Unknown user. Enter a user name or UID.
permissions-unknown-group = Unknown group. Enter a group name or GID.
permissions-lookup-failed = Cannot look up the name. Try again or enter a numeric ID.
permissions-others = Others
permissions-read = Read
permissions-write = Write
permissions-execute = Execute
# Alt+1 through Alt+9 switch the nine boxes, from left to right, then top to bottom.
permissions-key = &{ $key }
permissions-setuid = set&uid
permissions-setgid = set&gid
permissions-sticky = &Sticky
permissions-octal = O&ctal:
permissions-mixed-placeholder = mixed
permissions-invalid = 3–4 digits (0–7)
permissions-follow = &Follow symlinks
