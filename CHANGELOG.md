# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Press Ctrl+/ to add Alt to the next key in any mode, even if your terminal uses Option to type characters. For example, `Ctrl+/ 2` selects the second tab like Alt+2. `Alt` appears above the F-key bar. Repeating Ctrl+/ keeps Alt ready. Esc or Ctrl+[ cancels the pending command ([ADR 0193](docs/adr/0193-ctrl-slash-stands-for-alt.md)).
- F4 shows **Upload not started** if there is no connection when it tries to send your changes. **Upload failed** means the transfer began but did not finish. The recovery dialog shows the error and the path of your changed copy before asking about other jobs. A line separates the remote path and any errors from the location of your temporary copy. After 5 seconds without an SFTP reply, **Stop and recover…** lets you stop just the upload. Choose **Retry upload** or **Connect and upload** to send the copy, **Save as…** to save locally, **Show in tab** to select the copy in a new tab, or **Keep** or Esc to leave it in temporary storage. **Edit** (Alt+e) always reopens the copy at the same line, even offline. If changes remain, choose **Upload** in **Review changes** to send them ([ADR 0190](docs/adr/0190-recover-an-edit-after-a-failed-upload.md)).
- On quit, Noon Commander checks for edited files left in temporary storage during this session. The warning skips copies you moved or deleted. **Show in tab** (Alt+h), or **Show in tabs** for several copies, cancels quitting and selects each remaining copy in a separate new tab in the other panel. Running jobs continue. If that panel shows Noon Commander's temporary directory or a folder inside it, **Save as…** in F4 recovery starts in your home directory.
- Panels read their directories again as they change, with the cursor on its entry: what other programs do shows within a second locally, and within about 5 seconds on a network file system or a host; a panel whose directory the system would not watch, past its limits, says so with a crossed eye, `!` without icons, in its title ([ADR 0170](docs/adr/0170-panels-read-their-directories-again-as-they-change.md)).
- A panel that reads its directory again lights for 3 seconds the rows of the files that came or changed, the one under the cursor of either panel too, and keeps those that went in their place, lit too, which the cursor passes by; with animations they fade, or the light leaves them from left to right in mc-classic and terminal. Tools → Configuration…: Highlight changes, and Animations → Changes ([ADR 0171](docs/adr/0171-panels-light-what-changed-in-their-directories.md)).
- Links, locally and on hosts ([ADR 0172](docs/adr/0172-links-are-made-in-the-dialog-of-copies.md)):
  - `f s`, `f v`, and `f l` make absolute symlinks, relative ones, and hard links to the marked entries, or the one under the cursor, in the other panel by default, through the dialog of F5; a taken name asks as for a copy. File → Symlink…, Relative symlink…, Hard link….
  - `f S` changes what the symlink under the cursor points to, as mc's Ctrl+x Ctrl+s. File → Edit symlink….
  - `g s` or `f t` opens the directory containing the symlink's target and places the cursor on it. Go → Follow symlink.
- `edit.editor` names the editor of F4 and its arguments, such as `["code", "-w"]`. Tools → Configuration… → View and edit → Editor ([ADR 0174](docs/adr/0174-an-empty-program-setting-finds-the-program.md)).
- `f c` shows in the viewer what differs between the files or directories under both cursors, using `diff -u` for pairs of files. Paths start at the common directory, as `v1/src/main.rs` and `v2/src/main.rs`. Across machines the viewer names the originals, as `src/main.rs` and `prod:src/main.rs`, even when comparing temporary copies. Where both are on one host that runs programs, `diff` runs there; else paired files on a host are copied here first, after a question that names the paths, whose check box stops it asking for that host until Noon Commander quits. A dialog says when there is nothing to compare. Under its title the viewer shows `No differences.` as an info callout or `Not all compared: …` as a warning that wraps to fit the screen and stays visible while you scroll. Ctrl+w v or F8 in the viewer shows the two side by side, or one below the other again, keeping the line on top, which the F-key bar says as `Split` or `Unsplit`; `[diff] split` starts it side by side. Side by side follows the width of the terminal as it changes, keeping the line on top. `R` in the viewer compares the same two again, keeping the view and the line on top. The words that changed in a line stand apart on a background of their line's color. Side by side, each line has its number and long lines wrap in their column. Each column shows the file time at the right edge of the path's row when both fit. Times show to the second in the formats of the region, in the time zone here where `diff` gives an offset, as GNU's does, else as `diff` printed them, as Apple's, which on a host is the host's. The parts that differ, as the day or the minute, stand apart. `diff.program` names the `diff` for local files and directories, empty for the one in `PATH`. Tools → Configuration… → View and edit → Diff program, Diff side by side. File → Diff. `noc debug version` adds `diff` and `diff-path` ([ADR 0175](docs/adr/0175-f-d-shows-what-differs-in-the-viewer.md)).
- In `f c`, F6 or `g S` switches between the formatted view and the raw comparison, including the original timestamps. The F-key bar shows `Raw` or `Parsed`. From raw text, F8 or Ctrl+w v opens two columns. Switching views reuses the same comparison.
- `!` and `:` open the command line in every viewer. Shell commands run in the active panel's directory, on its host if remote. Esc or the end of the command returns you to the same place in the viewer ([ADR 0180](docs/adr/0180-the-command-line-opens-in-the-viewer.md)).
- In a panel, press `f` to see file commands. Use `f g` to view, `f e` to edit, `f p` to duplicate, `f r` to rename and `f A` to make a directory. `f y` copies, `f x` moves, `f o` opens externally and `f D` asks before deleting permanently. These last four also work on the selection in Visual mode ([ADR 0187](docs/adr/0187-file-commands-under-f.md)).

### Changed

- **OK** is disabled while a required path, name or selection pattern is empty. Enter leaves the dialog open so you can finish typing. **Go to directory** and workspace names also require a character other than whitespace. File names and selection patterns can still consist of spaces alone.
- Dialog buttons say what happens next, including **Switch to local**, **Go up to parent**, **Connect and delete**, and **Disconnect** after an SFTP timeout. Checksum buttons distinguish the selected checksum from all lines. F9 reads **Menu**. In Workspaces, F2 reads **Replace** and F7 **Save as**. Shortcuts and defaults stay the same.
- If the editor saves changes and then exits with an error, F4 shows the exit status in **Review changes** with **Edit** selected. Recovery stays available if the editor fails to reopen a verified change or if you restore the original after an unconfirmed upload. Choose **Upload** to send the changes, including those found by retrying a failed check of the copy.
- Background overwrite questions wait for F4 recovery and for any lost connections they need.
- Cancelling a connection attempt from a panel or an ssh prompt now asks before stopping jobs on that host.
- The shortcut for Diff has moved from `f d` to `f c` (compare). All other file shortcuts still work ([ADR 0187](docs/adr/0187-file-commands-under-f.md)).
- `f c` shows progress in a Diff dialog over the viewer as it compares directories. Press Enter on **Send to background** to scroll and switch between raw text, one column and two columns as differences arrive. Press `f j` in the viewer to bring the dialog back. The spinner in the viewer's title runs until the comparison ends. Remote files are downloaded as needed, one pair at a time ([ADR 0181](docs/adr/0181-f-d-compares-trees-through-the-vfs.md)).
- In the viewer, Space now scrolls down like Ctrl+f. The single keys `f` and `b` no longer turn pages. Use Ctrl+b or PgUp to go back.
- Single-column diffs now show file times to the second and highlight only the parts that differ, just like side-by-side diffs. F6 shows the original timestamps.
- In both diff layouts, removed lines now have a red background and added lines a green one. The text keeps its normal color. The background reaches the edge of the column on every wrap and on empty lines. Changed words use a stronger shade.
- Single-column diffs now show file text without the leading `+`, `-` or space, so indentation and tabs line up as in the file. F6 shows the original markers.
- In side-by-side diffs, the line number and the `┃` beside it are red for removals and green for additions. The guide lines up with `│` beside common lines and continues when the text wraps. All line numbers share the same background.
- In both formatted diff layouts, a continuous line, dim like `(EOF)`, separates pairs of files and groups of messages. Side by side, a separate vertical guide connects each path to all its hunks, with `├─` before each range.
- In both diff layouts, messages such as `Only in` and `Binary files … differ` use the same plain text as common lines. Messages and `\ No newline at end of file` keep that background to the end of each row. Side by side, messages start at the left edge and span both columns.
- In every viewer, `(EOF)` and `(MORE)` now appear between two short lines in the center. The row and the space below it use the same background as diff headers, making blank lines at the end of a file easier to see.
- Info, success, warning, and error callouts wrap long messages to the available width. While a list shows any results, each callout below them takes just one line. A cut mark on the last visible line tells when more text would not fit ([ADR 0177](docs/adr/0177-callouts-wrap-to-the-available-width.md)).
- The viewer opens before `f c` copies files and stays open if the host has no `diff`. Read errors appear over the viewer. Retry keeps the requested line, and Cancel after a failed reload or step to another file brings back the file and position you were reading ([ADR 0176](docs/adr/0176-the-viewer-stays-open-while-it-waits.md)).
- `ssh.program`, `zoxide.program`, `search.program`, `search.fd`, and `edit.editor` are empty by default, and an empty one finds the program in `PATH`: fd as `fd`, or else as `fdfind`, its name on Debian and Ubuntu; the editor as the first of `$VISUAL`, `$EDITOR`, `editor`, `vi`, and `nano` that `PATH` has. A program that is set runs as it is: a `config.toml` that `noc config init` wrote before sets `fd = "fd"`, which finds no `fdfind` until it is emptied. `ssh.config_file` is empty, not left out, where it is not set ([ADR 0174](docs/adr/0174-an-empty-program-setting-finds-the-program.md)).

### Fixed

- In the SFTP timeout dialog, F10 reads **Disconn**. If disconnecting would stop jobs, F10 reads **Cancel** in the confirmation.
- When a directory shown in a panel disappears, the next check no longer reopens **Cannot open the directory** after Esc or resets the button you selected.
- Find disables **Go to result**, **View** and **Edit** when there is no current result. On a directory, **Go to result** opens it and **View** and **Edit** are disabled.
- In Find, focusing a result button keeps its target as more results arrive. A double click can no longer open a different file if a new search replaces the results between clicks.
- Checksum results disable copying a skipped or missing selection. If every file was skipped, you can no longer copy, view or save an empty list of checksums.
- While a job is stopping, **Abort** is disabled and the **Cancel** label for F10 disappears from the progress window. F10 still works in dialogs over the job.
- Host settings keep **Use current dir** visible but disabled when neither panel shows a directory on that host. **Use another name…** disables **OK** while the name is blank.
- When the list of jobs (`f j`) is empty, **Show progress** and **Abort** are dimmed and unavailable. Press Enter or Space on **OK** to close the list.
- In the list of jobs, clicking **OK** just as the last job finishes no longer crashes the app, and clicking **Abort** no longer closes the list by mistake.
- In the list of jobs (`f j`), a button click or a double click on a row can no longer affect another job if the selected job finishes.
- On narrow screens, clicking a dialog button now triggers the action shown even when earlier buttons are entirely off screen.
- In a large `f c` comparison, F6, F8 and `R` now keep your place after `G` or dragging the scroll bar, even if you scroll back up or more differences arrive ([ADR 0188](docs/adr/0188-diff-keeps-its-position-after-g.md)).
- Quitting during `f c` now waits for temporary copies of remote files to be removed, even between downloads ([ADR 0181](docs/adr/0181-f-d-compares-trees-through-the-vfs.md)).
- In `f c`, long lines keep their colors and count as one line even beyond 16 MiB or when scrolling back after a jump. The viewer also reads RGB colors such as `38:2::1:2:3` correctly ([ADR 0186](docs/adr/0186-diff-keeps-whole-lines.md)).
- A greeting printed by the remote shell no longer breaks searches with `f /` or `f f`, prompts `f c` to download files unnecessarily, or prevents the panels from identifying the remote user and groups ([ADR 0185](docs/adr/0185-ignore-shell-output-before-the-program-marker.md)).
- In both formatted views of `f c`, changing the width of text before a tab no longer highlights the tab as changed. Replacing a tab with spaces can now stand out even when the text stays aligned ([ADR 0184](docs/adr/0184-diff-distinguishes-tabs-from-spaces.md)).
- In the file viewer, `G` and End immediately show the last available lines with `(MORE)` or `(EOF)`. If more data is needed, the viewer then reads it and goes to the end of the file automatically.
- `R` in the file viewer keeps `(EOF)` visible after `G`, even if the file grew. Scrolling up before `R` no longer shifts the top line by one on each reload ([ADR 0183](docs/adr/0183-reloading-a-file-at-its-end.md)).
- Abort in the `f c` dialog keeps the differences already shown, with a `Comparison aborted.` warning. Cancel in F3 shows what it has read without waiting for another block. Both close the viewer only when there is nothing to show ([ADR 0182](docs/adr/0182-cancelling-viewer-operations.md)).
- `f c` compares the paths stored in symlinks inside directories, including broken links and cycles. A link in a remote tree can no longer make `diff` read a local file at the same path. Selecting a link directly still compares its target ([ADR 0181](docs/adr/0181-f-d-compares-trees-through-the-vfs.md)).
- The viewer no longer flashes blank when switching diff columns with F8 or Ctrl+w v, reloading, following changes, stepping between files or reopening the log. The previous text and its title stay together until the new view is ready.
- Restoring a workspace keeps the last rows visible until the new listing or its skeleton appears. Ctrl+l and returning from the editor, a shell command or `g <` no longer draw an empty frame before redrawing the screen.
- A command of the command line or the editor of F4 that stops itself as it starts shows `[stopped]` rather than being continued unseen ([ADR 0169](docs/adr/0169-a-job-takes-the-terminal-before-its-program-runs.md)).
- `f /` and `f f` on a host that serves SFTP alone, as with `ForceCommand internal-sftp` or `nologin`, say that the host runs no programs rather than showing that they found nothing ([ADR 0178](docs/adr/0178-a-program-on-a-host-shows-that-it-runs.md)).
- F2 in the viewer reads `Unwrap` on the F-key bar while long lines wrap, as they do from the start, and `Wrap` only while they are cut.
- F2 now cuts long lines in both columns of a side-by-side diff. `h`, `l`, Left, Right and the z keys scroll both sides together, keeping the line numbers and divider in place.
- Side-by-side diffs now mark wrapped lines with `»` at the start of each continuation, as in F3. The mark appears only on the side where the text continues.
- The viewer counts each pair of lines in a side-by-side diff once, even if one side wraps. F2 and resizing the terminal fit the columns without preparing the comparison again.
- In both diff layouts, file paths, times and hunk ranges share a background distinct from the file text. One below the other, `---` and `+++` are quieter than the paths, and both times line up one space after the wider path of each pair. Side by side, each column shows its path without a prefix and its own range. The divider and both line number fields share that background.
- In side-by-side diffs, the line number columns now keep their background when text wraps or one side is empty, including opposite `\ No newline at end of file`.
- The viewer cuts and scrolls lines by the width of whole graphemes, so an emoji made of several characters stays together and takes the right number of cells.
- Text wrapping, tab stops, clipped names and cursor positions now account for whole graphemes. In fields and on the command line, moving, selecting, deleting and replacing keep a letter with its accents and an emoji with its modifiers. Renaming and completing a path preserve its original spelling ([ADR 0179](docs/adr/0179-graphemes-in-terminal-text.md)).
- The viewer's title, the windows of jobs and checksums, the question about a taken name, and error dialogs and messages, those about `config.toml`, `hosts.toml`, and the other state files too, show a local path under the home directory with `~`, as the panels' titles do.

### Security

- F4 and `f c` download regular files into private directories. F4 detects edits even when size and modification time stay the same, keeps unsent changes and editor backups, and preserves the host file's access permissions on upload. Cancelling cleanup after a confirmed upload no longer offers to send the same edit again.
- Copies, moves, links and saves check temporary entries before using or removing them. Restricted transfers start in private storage and fail if the required permissions cannot be set. A late name conflict checks the new destination again. A lost connection can leave a temporary entry on the host. F6 keeps a source it can no longer identify after reconnecting ([ADR 0189](docs/adr/0189-check-temporary-files-before-cleanup.md)).
- Configuration writes and `noc config init` protect existing files on a failed or concurrent write. A relative `--config` stays relative to the starting directory when the active panel moves.
- SSH cleanup checks socket type, owner and identity and leaves live listeners alone. Screenshot runs use separate private directories.

## [0.4.0] - 2026-12-11

### Added

- Static Linux binaries for x86-64 and 64-bit ARM, linked with musl, which run on any distribution ([ADR 0089](docs/adr/0089-static-linux-binaries-with-musl.md)).
- Packages for Arch Linux in the AUR: `noon-commander`, `noon-commander-bin`, and `noon-commander-git` ([ADR 0090](docs/adr/0090-aur-packages.md)).
- The status line of a panel shows the mode and the owner of the entry under the cursor, by name where known, with what applies to you set apart, and the details of a symlink and the size of a directory too ([ADR 0096](docs/adr/0096-layouts-of-a-panel.md), [ADR 0097](docs/adr/0097-the-mode-and-the-owner-set-apart-what-is-ours.md), [ADR 0098](docs/adr/0098-owners-by-name-where-known.md)).
- Ctrl+g says where the panel is on the line of the mode, as vim's: `"~/src" 5/42 11%`.
- `..` stands for the directory shown, as in Far: F5, Shift+F5, F6, Shift+F6, F8, `f #`, and `g x` on it act on that directory, and the panels on a directory that is moved, renamed, or deleted follow it ([ADR 0122](docs/adr/0122-dotdot-stands-for-the-directory-shown.md)).
- Jobs:
  - Pause and Resume, in the window of a job and in the list of jobs (`f j`), hold it between two steps ([ADR 0104](docs/adr/0104-pause-holds-a-job-between-its-steps.md)).
  - The window of a job tells its files from its directories, counts what it skipped and its failures, says where a copy puts each entry, and has a gauge of the file at hand ([ADR 0110](docs/adr/0110-a-job-tells-its-files-from-its-directories.md), [ADR 0111](docs/adr/0111-a-job-tells-what-it-skipped-and-its-failures.md), [ADR 0113](docs/adr/0113-the-file-at-hand-has-a-gauge-of-its-own.md)).
  - The list of jobs shows their speed and which wait for an answer; the jobs in the top right corner say how many ask, and a click on them opens the list ([ADR 0105](docs/adr/0105-the-states-of-jobs-stand-out-by-what-they-ask.md), [ADR 0106](docs/adr/0106-the-window-and-the-corner-speak-as-the-list-of-jobs.md)).
  - The Reading window of the viewer shows its speed and time left.
- The search of a tree (`f /`, `f f`):
  - `/` filters what it found without searching again ([ADR 0152](docs/adr/0152-the-search-of-a-tree-filters-what-it-found.md)).
  - Options checks arguments of fd and ripgrep: `--hidden`, `--no-ignore`, `--follow`, `--one-file-system`, by name `--full-path`, and in the Text tab how ripgrep reads the files, as `--search-zip` ([ADR 0162](docs/adr/0162-the-search-of-a-tree-checks-the-arguments-of-its-walk-in-a-box-of-marks.md), [ADR 0165](docs/adr/0165-the-search-of-text-checks-how-ripgrep-reads-the-files.md)).
  - Refresh, or `R` off the fields, searches again; View and Edit work by name too ([ADR 0158](docs/adr/0158-the-search-of-a-tree-has-the-same-buttons-in-both-tabs-and-refresh.md)).
- The help (F1, `g ?`) has a search: `/` filters it as plain text or a regular expression, and `n` and `N` go through the matches ([ADR 0130](docs/adr/0130-the-help-searches-in-a-filter-over-it.md)). A new section, Search modes, says what the glyphs at the end of a field that searches mean.
- Help → About shows where the editor, zoxide, ripgrep, and fd are, and `noc debug version` prints them as `editor-path`, `zoxide-path`, `ripgrep-path`, and `fd-path`.
- Quitting says on the terminal what it waits for once that takes more than a second; when a wait runs out or something is not saved, it says so and exits with 1 ([ADR 0138](docs/adr/0138-quitting-says-what-it-waits-for.md)).
- At `log.level = "debug"`, the log says every program Noon Commander starts, with its arguments, and how it ended ([ADR 0146](docs/adr/0146-every-program-starts-through-noc-process-which-logs-it.md)).
- The line of the mode names path fields and the list of completions: `INSERT · Path field`, `INSERT · Completion list` ([ADR 0151](docs/adr/0151-the-line-of-the-mode-names-path-fields.md)).
- `Ctrl+s Ctrl+c` switches the case of a field that searches, as `Ctrl+s c` does.
- Settings, all in Tools → Configuration…: `search.delay_ms`, how long the search of a tree waits after a key (400 ms, where it waited 150 ms), and `ssh.sftp_timeout_secs`, how long a host's SFTP server may send nothing before Connection asks whether to reconnect (60 s; 0 waits forever).

### Changed

- Keys; the help lists them all:
  - `t t` and `t T` go to the next and the previous tab, as `g t` and `g T`; the tab menu moved to `t /` ([ADR 0101](docs/adr/0101-t-t-goes-round-the-tabs-and-t-slash-lists-them.md)).
  - Ctrl+k opens the list of the key hints at once, in place of Ctrl+k twice ([ADR 0092](docs/adr/0092-ctrl-k-lists-the-keys-at-once.md)).
  - Shift+Tab in a path field completes, as Tab does, rather than going to the field before; Up still does.
  - Tab and Shift+Tab go round the open list of a combo box, as in the list of completions ([ADR 0127](docs/adr/0127-tab-goes-round-a-combo-box-and-ctrl-d-lists-in-place.md)).
- The F9 menu is `File`, `View`, `Go`, `Search`, `Tools`, `Window`, and `Help`, without `Left` and `Right`: its commands act on the active panel, and Ctrl+x F9 on the other. Options → Configuration… is now Tools → Configuration…, and Find file… is Find text… ([ADR 0091](docs/adr/0091-pull-down-menu-without-left-and-right.md)).
- Quick search is typed on the line of the mode, `/text` or `?text`, as vim's search ([ADR 0093](docs/adr/0093-quick-search-on-the-line-of-the-mode.md)).
- `K` shows the whole name in two rows of the status line, in place of a frame below the panels, and the z keys scroll a name no further than its end ([ADR 0094](docs/adr/0094-k-shows-the-whole-name-on-the-status-line.md), [ADR 0095](docs/adr/0095-a-name-scrolls-no-further-than-its-end.md)).
- `user@host` stands in the right corner of the line of the mode, the keys typed so far left of it ([ADR 0031](docs/adr/0031-who-and-where-on-screen.md)).
- On a host, `~` and `web:` alone in Go to directory (`g d`) go to its home directory, not to its `start_dir` or its last directory.
- The search of a tree (`f /`, `f f`):
  - Its modes are tabs in its title, `╡ 1 fd │ 2 rg ╞`, in place of the combo box Mode: Alt+1, Alt+2, Ctrl+PgDn, Ctrl+PgUp, `g t`, and `g T` switch them, and each keeps what it found ([ADR 0156](docs/adr/0156-tabs-in-the-title-of-a-window.md), [ADR 0157](docs/adr/0157-each-tab-of-the-search-of-a-tree-keeps-what-it-found.md)).
  - Its fields are Pattern and Glob, by name Pattern and Exclude glob, labeled with the arguments ripgrep and fd take them with. ripgrep takes all globs in one case: under smart case, a capital letter in one makes all of them match case ([ADR 0164](docs/adr/0164-the-fields-of-the-search-of-a-tree-name-the-arguments-of-their-programs.md)).
  - By name, a glob of the names to find goes in Pattern, as a shell pattern after `Ctrl+s g`; every glob in Exclude glob leaves names out, and `!` means nothing there ([ADR 0160](docs/adr/0160-by-name-the-search-of-a-tree-takes-fds-pattern-and-excludes.md)).
  - It no longer follows `o h` once it has opened: check `--hidden` in Options ([ADR 0162](docs/adr/0162-the-search-of-a-tree-checks-the-arguments-of-its-walk-in-a-box-of-marks.md)).
  - Enter in a field goes to the rows, rather than to the file of the first row ([ADR 0166](docs/adr/0166-enter-in-a-field-of-the-search-of-a-tree-goes-to-the-rows.md)); the count of what it found, its limit, and its errors are on the line over the buttons ([ADR 0147](docs/adr/0147-the-search-of-a-tree-counts-on-the-line-over-its-buttons.md)).
  - The lines it found show tabs and control characters as the viewer does.
- The list of completions (Tab in a path field or on the command line):
  - It opens at once, a skeleton standing for the names still on their way, and typing filters it rather than closing it ([ADR 0125](docs/adr/0125-the-list-of-completions-filters-as-it-is-typed.md), [ADR 0150](docs/adr/0150-the-list-of-completions-waits-in-a-skeleton.md)).
  - Tab puts in the start the matches share, as vim's `wildmode=longest:full,full`, and Ctrl+d or Ctrl+Space lists the matches without putting one in ([ADR 0129](docs/adr/0129-tab-puts-in-the-start-the-matches-share.md)).
  - It matches as a field that searches, as fzf by default, and the keys after Ctrl+s switch how ([ADR 0128](docs/adr/0128-the-list-of-completions-matches-as-a-field-that-searches.md)).
  - Enter keeps what is in the field and Esc puts back what was typed, both closing the list alone; on the command line, the first Tab puts in the entry under the panel's cursor ([ADR 0124](docs/adr/0124-the-command-line-completes-the-entry-under-the-cursor-first.md)).
- Jobs:
  - Abort asks first, No by default, and so does disconnecting a host that jobs work on ([ADR 0102](docs/adr/0102-abort-asks-first.md), [ADR 0103](docs/adr/0103-disconnecting-a-host-with-jobs-asks-first.md)).
  - The speed and the time left stand under the gauge, after the bytes, and show `-` while the job stands still ([ADR 0100](docs/adr/0100-the-speed-of-a-job-that-stands-still-is-unknown.md), [ADR 0116](docs/adr/0116-the-pace-of-a-job-follows-its-gauge.md)).
  - Gauges show tenths, `37.5%`, and 100% only once done, where they rounded up from 99.5% ([ADR 0121](docs/adr/0121-a-gauge-shows-tenths-and-is-full-only-once-done.md)).
- The help names the section shown in its title, hangs the groups of keys on tree lines, and no longer folds Keys; headings look alike in the help and the lists ([ADR 0132](docs/adr/0132-one-look-for-headings.md)).
- The look:
  - What a window says apart from the rest, as an error or a pause, is a callout with bars and an icon ([ADR 0148](docs/adr/0148-callouts-look-as-marked-rows.md)).
  - A cursor without the focus looks as that of the inactive panel ([ADR 0163](docs/adr/0163-one-look-for-the-cursor-without-the-focus.md)).
  - A filter starts with a funnel, or `>` without icons, in place of `Filter:` and `Jump to:` ([ADR 0155](docs/adr/0155-the-prompt-of-a-filter-is-a-funnel.md)).
  - Dots turn in front of a title only while the window waits for what it shows ([ADR 0149](docs/adr/0149-dots-in-a-title-wait-for-what-the-window-shows.md)).
- In the window of checksums of several files, the filter shows only after `/` or while it has text, and Tab stops in it ([ADR 0153](docs/adr/0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md), [ADR 0154](docs/adr/0154-the-filter-of-the-window-of-checksums-folds.md)).
- The question about a taken name shows times to the second, and `-` for a size the server does not tell ([ADR 0145](docs/adr/0145-the-question-about-a-taken-name-shows-seconds.md)).
- F5, F6, and Shift+F5 whose target the job finds in its source offer Change…, to edit what was typed.
- Save… of the checksums with Overwrite writes under a temporary name: it replaces a symlink there rather than what it leads to, and needs the right to write in the directory; `transfer.atomic_upload = false` keeps the old way ([ADR 0137](docs/adr/0137-a-save-writes-under-a-temporary-name.md)).
- Error dialogs show each error of the reason on its own line, and the code after the last, `(errno 13)` ([ADR 0135](docs/adr/0135-a-reason-in-lines-and-its-code-after-it.md)).
- The viewer and the help mark the end as less does: `(END)`, `(EOF)`, `(MORE)`, and `(FOLLOW)` ([ADR 0131](docs/adr/0131-the-marks-of-the-end-are-capitals-in-parentheses.md)).
- A new `config.toml`, `hosts.toml`, `workspaces.toml`, or `recent.toml` gets the mode the umask allows, as `0644`, where Noon Commander made it `0600`; `history.toml` stays `0600` ([ADR 0139](docs/adr/0139-config-init-replaces-its-files-whole-and-new-files-go-by-the-umask.md)).
- Building from source needs Rust 1.100 or newer, in place of 1.88.

### Removed

- F9 → Workspace, now Window, no longer lists the saved workspaces: Workspace list… (`t w`) opens them ([ADR 0091](docs/adr/0091-pull-down-menu-without-left-and-right.md)).
- `g n` and `g c`, ranger's keys for a new tab and to close one: use `t n` and `t c` ([ADR 0101](docs/adr/0101-t-t-goes-round-the-tabs-and-t-slash-lists-them.md)).

### Fixed

- Copies and moves no longer lose data in rare cases ([ADR 0123](docs/adr/0123-a-rename-to-a-free-name-replaces-nothing.md), [ADR 0140](docs/adr/0140-a-copy-between-hosts-replaces-through-a-temporary-name.md), [ADR 0141](docs/adr/0141-a-name-spelled-otherwise-is-told-by-inodes-or-listings.md)):
  - F5 and F6 refuse to put a directory into itself through a symlink, `..`, a bind mount, or a name in another case, and a file onto itself through another alias of its host.
  - With Overwrite, a file that may be its own source, as between hosts, is replaced through a temporary name, so both names no longer end up empty.
  - F5, F6, and Shift+F6 no longer replace a file that took their target name while they worked, nor lose the file they replace when the rename fails.
  - On a host whose file system ignores case, F6 and Shift+F6 to the name of another file in another case ask about the taken name rather than replace it.
  - A FIFO in place of the target, or put in place of a file, and a symlink to `/dev/zero` put there, no longer hang a job ([ADR 0136](docs/adr/0136-jobs-work-through-what-they-opened.md)).
  - F6 of a directory onto a file with Overwrite replaces it within one file system.
  - F6 asks, `It is not what the job found there`, rather than remove a local source that changed after it was copied, as one an editor saved meanwhile.
- F4 on a host edits the file a symlink leads to, and asks before it replaces a file that changed there meanwhile; F4 on a FIFO no longer hangs ([ADR 0142](docs/adr/0142-an-edited-copy-asks-before-it-replaces-a-file-changed-meanwhile.md), [ADR 0144](docs/adr/0144-f4-on-a-host-edits-the-file-a-symlink-leads-to.md)).
- A job on a host whose connection died without a word no longer waits for hours: Connection asks whether to reconnect after `ssh.sftp_timeout_secs`, and an idle connection that died is found within a minute and a half ([ADR 0099](docs/adr/0099-connection-asks-about-a-host-that-says-nothing.md)).
- The settings, a host's settings, the workspaces, and the command history are no longer lost when two Noon Commanders change them at once, or when quitting follows a change: quitting waits up to five seconds for them, for Save… of the checksums, and for renames on a host ([ADR 0138](docs/adr/0138-quitting-says-what-it-waits-for.md)).
- Save… of the checksums and `noc config init --force` no longer leave a file cut short when the write fails, as on a full disk ([ADR 0137](docs/adr/0137-a-save-writes-under-a-temporary-name.md), [ADR 0139](docs/adr/0139-config-init-replaces-its-files-whole-and-new-files-go-by-the-umask.md)).
- `sudo noc` keeps root's files in root's own directories, out of those of the user who ran it; the location menu lists root's hosts ([ADR 0134](docs/adr/0134-root-goes-by-its-own-directories.md)).
- On a host, paths typed as `~/…` or `web:…` in Go to directory (`g d`), F5, F6, F7, and Save start from the host's home directory, where F5 made a directory named `~`, and `.` and `..` in them resolve by name.
- A viewer no longer closes when another opens over it, as the log (Ctrl+\\) ([ADR 0143](docs/adr/0143-a-viewer-opens-over-the-one-on-screen.md)).
- The viewer no longer slows down as it reads on through a large file, nor reads a file it follows from its start again.
- The search of a tree: the files it finds have the icon of their name, a row clicked keeps the cursor while more come, the rows of a search that failed no longer open, and many files it cannot read no longer stop it.
- Reading a directory again keeps its rows where they were on screen, and a panel that leaves a directory while work there ends is no longer brought back.
- Tab completes names that start with a dot where the panels show hidden files.
- Dates and times pad their numbers for columns, as `12/04/26 01:58 AM`, so that the `Modify time` column lines up.
- The help lists the keys that only the key hints showed, and the key hints after Ctrl+s no longer list switches that change nothing in a field.
- The window of an input method and the indicator of the input source of macOS show after the mode, not wherever the last frame ended.
- ssh that writes to stderr without line ends no longer makes Noon Commander take more and more memory, and the reason a connection ended no longer shows what ssh wrote while it connected, as the picture of `VisualHostKey`.

### Security

- An SFTP channel over a master that is gone no longer delegates Kerberos credentials where the ssh config asks for it ([ADR 0062](docs/adr/0062-forwarding-is-never-allowed.md)).
- A host can no longer drive the terminal through what the subcommands print: control characters show as `?`.
- F5, F6, and F8 no longer reach outside their tree when another program puts a symlink in place of a directory while they run ([ADR 0136](docs/adr/0136-jobs-work-through-what-they-opened.md)).
- F5 and F6 with Overwrite, without Preserve, through a temporary name give the new file the permissions of the one it replaces, where a `0600` file became readable by others ([ADR 0140](docs/adr/0140-a-copy-between-hosts-replaces-through-a-temporary-name.md)).
- serde_json is updated to 1.0.157 for RUSTSEC-2026-0650.

## [0.3.2] - 2026-11-16

### Added

- The viewer edits its file with `e` and F4, at the line on top, and reads it again once it changed; `g x` opens it externally, `R` reads it again, `] f` and `[ f` view the next file and the one before, and `F` follows the end of the file as it grows, as `tail -f` does ([ADR 0080](docs/adr/0080-the-viewer-edits-opens-and-follows-its-file.md)).
- Ctrl+\\ views the log of this run from its end, in every mode, as F9 → Command → View the log does; without the kitty keyboard protocol it arrives as Ctrl+4, which works too.
- In the location menu (`g l`), F3 and `g f` view the `ssh_config` file that defines the host under the cursor, at its `Host` line, and `e` edits the host's settings, as F4 does.
- In the search of a tree (`f /`, `f f`), `e` edits the file of the row at its line, as F4 does, and `g f` views it, as F3 does.
- In the Workspaces window (`t w`), `W` and F2 save the tabs of both panels in place of the workspace under the cursor, and F7 adds one, as `a` does ([ADR 0070](docs/adr/0070-workspaces-by-name-and-saved-in-place.md)).
- Alt+1 … Alt+9 show the tab of that number in the active panel, and Alt+0 the last one, in Visual mode too.
- `o o` opens the Configuration dialog.
- Go to directory (`g d`) leaves a host for a local directory with `:`: `:` alone goes back to the panel's last local directory, and `:/…` and `:~/…` are local paths ([ADR 0065](docs/adr/0065-a-colon-without-a-host-is-local.md)).
- F4 asks first, Cancel by default, before it edits a file that looks binary or is larger than `edit.large_mib`.
- A dialog at the start, and the About page of the help, say when the log cannot be written.
- Settings, all in Options → Configuration…: `viewer.host_part_kib`, how much of a file on a host F3 reads at once (256 KiB); `edit.large_mib`, the size above which F4 asks (64 MiB; 0 never asks); and, in a new Log category, `log.level`, `log.filter` (such as `info,noc_ssh=trace`), and `log.keep_days`, how long a log file stays after its last write (7 days; 0 keeps all).

### Changed

- Each run of the TUI writes a log of its own in `~/.local/state/noc/logs/`, readable by the user alone, whose lines name the host, job, or search they come from; the subcommands write none. `~/.local/state/noc/noc.log` is no longer written and can be removed ([ADR 0067](docs/adr/0067-a-log-file-for-each-run.md)).
- Errors say what failed, then the path, then why, with the code of the system, and offer a way on rather than OK: Retry, Connect for a host that is not connected, or Change… to edit what was typed. Dialogs show only the buttons that act ([ADR 0063](docs/adr/0063-errors-in-parts-and-the-order-of-buttons.md)).
- A failed copy, move, delete, or checksum names the step that failed and asks as the question about a taken name does: Retry, Skip, Abort, and what to do with the later failures. Ignore is now Skip. Renaming or saving onto a file asks the question about a taken name too.
- A copy, move, delete, or checksum on a host whose connection is lost waits for it: Retry connects again, and the job goes on where it was ([ADR 0064](docs/adr/0064-jobs-wait-for-a-lost-host.md)).
- F10 and `Z Z` always ask before quitting: Yes by default, or No while jobs run.
- `t W` asks before saving over any workspace: Yes by default over the one restored or saved last, which it replaced without asking, and No over another, where Yes was the default.
- The Workspaces window and F9 → Workspace list the workspaces by name. The window marks the one restored or saved last and opens on it; its columns of tabs mark the side with the keys rather than say Left and Right.
- Visual mode stays with its tab: going to the other panel or to another tab keeps the rows selected ([ADR 0066](docs/adr/0066-visual-mode-stays-with-its-tab.md)).
- A panel that reads another directory, or connects to a host, shows a skeleton in place of the rows it leaves ([ADR 0068](docs/adr/0068-a-panel-hides-the-rows-it-leaves.md)).
- The viewer:
  - `G` and End go to the end of the file at once, on a host too, and the log opens there ([ADR 0077](docs/adr/0077-the-viewer-jumps-to-the-end-of-a-file.md)).
  - It reads parts of 1 MiB where it read 16 (`viewer.part_mib`; a value set in `config.toml` stays), and of 256 KiB on a host, so that a file shows sooner ([ADR 0078](docs/adr/0078-the-viewer-reads-small-parts.md)).
  - A file that grows while it shows goes on past what was its end, rather than being read again.
- The location menu (`g l`):
  - It shows its rows within 150 ms, before the volumes answer; a volume that hangs says `not responding` and is not asked again until it answers ([ADR 0074](docs/adr/0074-the-location-menu-shows-its-rows-before-the-volumes-answer.md)).
  - It shows the size of each volume after its free space, as `212G / 994G`.
  - Under the rows, a card of the place under the cursor takes the place of the whole row; a host's gives its address and `ProxyJump`, from `ssh -G` once the cursor rests on it, and whether it is connected ([ADR 0075](docs/adr/0075-the-location-menu-shows-a-card-of-the-place-under-the-cursor.md), [ADR 0076](docs/adr/0076-ssh-g-for-the-host-under-the-cursor-of-the-location-menu.md)).
  - It lists the hosts not used lately by name, not in the order of the ssh config ([ADR 0085](docs/adr/0085-the-location-menu-lists-hosts-by-name.md)).
- The help (F1), the list of the key hints (Ctrl+k twice), the Configuration dialog, and the search of a tree take 80% of the screen, at least 76 cells ([ADR 0088](docs/adr/0088-large-windows.md)). Every other dialog and list is 76 cells wide where the screen has room, such as the dialogs of `g +` and `g -` and the tab menu (`t t`).
- The help and the list of the key hints show the keys in groups, such as Navigation, Tabs, and Marks and selection ([ADR 0086](docs/adr/0086-groups-of-keys-live-in-the-preset.md)). The list says in full what the command under the cursor does, and the key hints show a key that starts one sequence as that sequence, as `] t`, rather than `+1 key`.
- The window of a job and the list of jobs (`f j`) take the keys of every dialog, such as a count, `g g`, and `G`; the list moves its cursor with the motions and goes to its buttons with Tab ([ADR 0073](docs/adr/0073-a-window-with-buttons-is-a-dialog.md)).
- The command history (`q :`) shows only the command on each row, and under the rows where and when the command under the cursor ran ([ADR 0072](docs/adr/0072-the-command-history-shows-where-a-command-ran.md)). The tab menu and the zoxide window (`g z`) no longer repeat the row under the cursor ([ADR 0071](docs/adr/0071-the-tab-menu-and-the-zoxide-window-show-no-whole-row.md)).
- The window of checksums of several files shows the whole checksum of the file under the cursor in groups of 8 digits ([ADR 0087](docs/adr/0087-the-whole-checksum-under-the-list-is-in-blocks.md)).
- F4 on a host edits a copy that keeps the file's name, so that the editor knows its kind, as `Makefile` or `.bashrc`.
- ssh: a question about a host key shows in the colors of warnings, a server's yes/no question as one of its own, and a notice such as a request to touch a security key has Cancel, which stops connecting ([ADR 0003](docs/adr/0003-askpass-bridge.md)).
- What a list says of the rows it does not show, as `24 more…`, is faint.
- A window that waits for its rows, such as the location menu, takes a fifth of the processor it took ([ADR 0069](docs/adr/0069-a-frame-for-time-alone.md)).
- In Options → Configuration…, Viewer is now View and edit, and Command line → Run with is Shell. The fields of the host settings (F4 on a host) have shorter labels.

### Removed

- Host labels: a host is named by its alias everywhere. A `label` left in `hosts.toml` is an error; delete the line ([ADR 0082](docs/adr/0082-hosts-are-named-by-their-alias.md)).
- The cache of `ssh -G` results, `~/.cache/noc/resolve.json`, which can be deleted. The rows of hosts in the location menu no longer show addresses, which their cards do, and `noc debug hosts` has no `--resolve` any more ([ADR 0079](docs/adr/0079-ssh-g-results-are-not-cached.md)).
- `NOC_LOG`: set `log.level` or `log.filter` instead.
- Stop and Close in the window over the viewer while it reads: Cancel takes their place ([ADR 0073](docs/adr/0073-a-window-with-buttons-is-a-dialog.md)).

### Fixed

- The viewer froze on a file of very long lines, such as one of zero bytes, and could read the same part again and again when scrolling back up.
- A failed reload (`R`) of the location menu was crossed out, as text typed wrong is; it shows in the colors of errors.
- A copy or a move that could not read its source said `Cannot copy to` the source.
- Disconnecting a host while a job ran on it did not end the job.
- A copy retried after a failure asked whether to replace its own partial file, or left its temporary file behind.
- Cancel or Esc on a password, a code, or a server's question did not stop connecting: ssh sent the server an empty answer and asked again.
- A lost connection could give as its reason something ssh wrote while it connected.
- ssh's repeated question about a host key on the terminal did not show what was typed.
- Dialogs dropped the indent of their lines, such as that of the other names of a host key.
- What a list says in place of its rows, such as why the zoxide window is empty, showed only its first line.

## [0.3.1] - 2026-11-01

### Changed

- The question about a taken name in a copy or a move views both files, chooses for the later taken names, and Rename… copies under a free name, such as `report_2.txt`, or one typed ([ADR 0060](docs/adr/0060-the-question-about-a-taken-name.md)).
- The default button of a dialog is drawn bold in braces, `{ OK }`, rather than as `[< OK >]`.
- The window of checksums is a dialog: Tab takes the focus from its rows to its buttons, and a double click on a row copies its checksum, as Enter does ([ADR 0061](docs/adr/0061-a-picker-is-a-part-of-a-dialog.md)).
- Space on a row of the search of a tree goes to it, as Enter does.
- On a narrow screen every window leaves two cells free on either side, as dialogs did.
- Marked rows keep the colors of their names and are no longer underlined: a bar `▌` in the panel's frame shows the mark, and the Noon and Catppuccin themes tint the row.

### Removed

- The `forwarding` build feature: no build forwards ports, the agent, X11, or tunnels ([ADR 0062](docs/adr/0062-forwarding-is-never-allowed.md)). Drop `--features forwarding` from builds; `noc debug version` and the About page have no `features` line.

### Fixed

- A panel, a list, or the viewer made taller, or the viewer wider, no longer shows empty rows after the end while rows above it hide.
- In error dialogs and warnings of the Noon and Catppuccin themes the letters for Alt have a color, as in other dialogs, rather than only an underline.
- A move between two local disks asked twice about a taken name.

## [0.3.0] - 2026-10-31

### Added

- `f /` searches the text of the files below the panel's directory with [ripgrep](https://github.com/BurntSushi/ripgrep), and `f f` their names with [fd](https://github.com/sharkdp/fd), locally or on a host; F3 views a result and F4 edits it at its line ([ADR 0027](docs/adr/0027-search-of-a-whole-tree.md)).
- Search modes: quick search and the filters of the lists match as fzf does, as plain text, or as a regular expression, and `g +` and `g -` take the last two besides shell patterns, in smart case at first. Ctrl+s and a key switch them, as `Ctrl+s s` and `Ctrl+s c` ([ADR 0030](docs/adr/0030-search-modes.md)). Quick search highlights what matches.
- Ctrl+x runs the next command in the other panel, then gives the keys back: Ctrl+x `g l` opens its location menu, Ctrl+x F5 copies from it ([ADR 0051](docs/adr/0051-ctrl-x-sends-a-command-to-the-other-panel.md)).
- `g x` opens the marked entries, or the one under the cursor, with the desktop's program, as vim's `gx` ([ADR 0026](docs/adr/0026-open-externally.md)).
- Shift+F5 or `y p` copies the entry under the cursor beside it, as mc's Shift+F5.
- The command line runs commands with `shell.run`, `["$SHELL", "-i", "-c"]` by default, so the shell's aliases and functions work; a host may have its own `run` (F4 on it in the location menu). Local commands and the editor run as jobs: Ctrl+c and Ctrl+z reach them alone ([ADR 0054](docs/adr/0054-shell-run.md)).
- The viewer reads a file in parts, so it shows all of a large file rather than its first 16 MiB ([ADR 0038](docs/adr/0038-viewer-reads-a-window-of-the-file.md)).
- Dates, times, and numbers follow the formats of the region (`ui.formats`); a time always shows its year, and numbers are grouped ([ADR 0035](docs/adr/0035-formats-of-the-region.md)).
- The status line shows the target of a symlink and the size of a file in bytes; the panel's frame totals what it shows, as `12M in 45 files, 3 dirs`.
- The command line's prompt is a shell's, as `deploy@web:/var/www $`, and root shows red ([ADR 0031](docs/adr/0031-who-and-where-on-screen.md)).
- Letters in every dialog, as in Far and mc: Alt and the letter of a label acts on it, even from a text field ([ADR 0033](docs/adr/0033-letters-in-dialogs.md)).
- The help (F1) has sections: About, with the facts of `noc debug version` and where the files are kept, and Keys, grouped by part of the app.
- Ctrl+k while the key hints show lists every key with what it does, to filter and run.
- `K` shows the whole name under the cursor, and the z keys scroll names and the viewer's lines sideways, as vim's (`z h`, `z l`, `z e`). The lists always show their row under the cursor whole ([ADR 0041](docs/adr/0041-lists-always-show-the-whole-row.md)).
- Scroll bars on the frames wherever rows do not fit, which take clicks and drags ([ADR 0024](docs/adr/0024-scroll-bars-on-the-frames.md)).
- Windows grow as they open and shrink as they close ([ADR 0034](docs/adr/0034-animated-windows.md)).
- The window of checksums has a filter (`/`), and F3 shows them in the viewer ([ADR 0058](docs/adr/0058-the-window-of-checksums-filters-and-views-them.md)).
- `noc debug version` prints the facts for a bug report, one `key value` line each.
- Settings, all in Options → Configuration: `ui.formats`, `ui.natural_sort`, `ui.default_search_mode`, `animations.windows`, `animations.spinners`, `shell.run`, `search.program`, `search.fd`, `search.max_results`, `search.max_per_file`, `viewer.part_mib`, and `viewer.window_mib`.

### Changed

- Keys; the help lists them all:
  - `g l` opens the location menu and `t t` the tab menu of the active panel, which keeps the keys ([ADR 0049](docs/adr/0049-menus-of-a-panel-keep-the-active-panel.md)).
  - `i` opens the command line, as `!` does; the viewer moved to `g f`, and F3 stays.
  - Tab goes to the other panel, as in mc, where the terminal speaks the kitty keyboard protocol.
  - Shift+Down and Shift+Up mark, as in mc and Far; `J` and `K` no longer do.
  - In dialogs, Alt and a key no longer stand for Esc and the key.
- The lists, the zoxide window too, open typing in their filter; Esc goes to the rows ([ADR 0036](docs/adr/0036-lists-open-in-insert-mode.md)). In fzf mode, the best match is first.
- Quick search types no character that no name matches ([ADR 0042](docs/adr/0042-quick-search-types-only-what-matches.md)), and Backspace with nothing typed no longer closes it. Names match in either Unicode form and by full case folding, so `strasse` finds `Straße`.
- Paging stops with the end at the bottom, in the panels, the lists, the help, and the viewer ([ADR 0023](docs/adr/0023-paging-stops-at-the-end.md)).
- Text cut short ends in `»` rather than `~`, and paths lose their start rather than their middle ([ADR 0025](docs/adr/0025-marks-of-text-cut-short.md)).
- The line of the mode always says the mode and what has the keys, as `NORMAL · List` ([ADR 0032](docs/adr/0032-line-of-the-mode.md)).
- Everything that waits shows one spinner, in the title, and a list a skeleton of its rows ([ADR 0037](docs/adr/0037-spinners.md)).
- A directory that cannot be read opens a dialog with Retry, Up, and Go to ([ADR 0039](docs/adr/0039-errors-of-panels-in-dialogs.md)). A panel whose host is no longer connected keeps its entries, toned down.
- Questions before what cannot be undone are a warning, not red as errors ([ADR 0048](docs/adr/0048-errors-and-warnings-in-dialogs.md)).
- Combo boxes replace radio buttons and the `< … >` choices ([ADR 0057](docs/adr/0057-combo-boxes.md)); check boxes show `[✓]`.
- F5 and F6 open one dialog, so a move can keep attributes too ([ADR 0043](docs/adr/0043-one-dialog-for-copy-and-move.md)); F7 opens with an empty name.
- F5, F6, F8, and `f #` count files and directories apart, as `Copy 2 files and 1 directory to:`.
- Quick cd (`g d`) is now Go to directory.
- The window of checksums has To clipboard and All to clipboard in place of Copy and Copy all, and its Save… takes a path, which Tab completes ([ADR 0059](docs/adr/0059-one-dialog-saves-a-file.md)).
- Sizes have a unit, `512B`, `78.5K`, `503G`, bolder as the size grows.
- Panels sort names as the language does, numbers by value (`file2` before `file10`); turn `ui.natural_sort` off to sort as before.
- The Workspaces window counts the tabs of each panel apart and shows where they are.
- A job's speed and time left follow its recent pace, bytes and entries alike ([ADR 0050](docs/adr/0050-time-left-of-a-job.md)).
- The wheel moves the cursor where the rows cannot scroll, as in mc and Far.
- `noc -V` and `noc --version` print only the version, and `noc hosts` and `noc ls` are now `noc debug hosts` and `noc debug ls`.

### Removed

- Alt+F1, Alt+F2, Ctrl+w 1, Ctrl+w 2, `t h`, and `t l`: use `g l` and `t t`, with Ctrl+x before them for the other panel.
- `ui.fuzzy_search`: a `config.toml` that still has it does not load. Use `ui.default_search_mode` (`"fzf"`, `"plain"`, or `"regex"`).

### Fixed

- A copy no longer goes over its own source through a hard link, or under its name in another case where the file system ignores case, which emptied it. With Atomic copies on, a copy that fails names the file rather than its hidden temporary name.
- Copies to a host no longer keep a CPU core busy, and their progress follows what the host has taken ([ADR 0052](docs/adr/0052-bytes-written-count-once-they-arrive.md)).
- A cancelled job ends within two seconds when its host does not answer.
- Jobs take far less CPU to show their progress ([ADR 0055](docs/adr/0055-a-job-s-reports-go-in-batches.md)), and no longer fill memory while another program has the terminal.
- A copy gives a directory its times and permissions once all in it is copied, not at the end, so an aborted copy keeps them ([ADR 0053](docs/adr/0053-a-directory-is-finished-once-all-in-it-is-done.md)).
- A job's total follows files that grow or shrink, so its gauge ends at 100%.
- Noon Commander ends when its terminal goes away, rather than stay behind at full CPU, and no longer aborts on its way out.
- Commands on a host whose login shell is fish no longer fail on a `\` before a `'` or at their end.
- The viewer no longer lags on very long lines, and shows what cannot be shown as a faint `·`.
- The cursor of a field no longer flickers while something on screen moves.
- An expected checksum that is none no longer closes the dialog of `f #`, and an error about a dialog's fields shows over it rather than in its place.

## [0.2.0] - 2026-10-14

### Added

- Vim's keymap, in its modes, with mc's F-keys ([ADR 0022](docs/adr/0022-vim-modes.md)). The help (`g ?`) lists the keys of each mode and context.
  - Normal, Insert, and Visual modes. A line above the F-key bar shows the mode, the keys typed so far, and messages. Esc acts at once, and Ctrl+c closes or cancels everywhere.
  - Panels: motions with counts (`5j`, `3G`), scrolling as vim's 'scrolloff', Visual mode (`v`, `V`) to act on rows, a jump list per tab (Ctrl+o, Tab), window commands (Ctrl+w w, Ctrl+w x, Ctrl+w f), `/` and `?` as incremental search with `n` and `N`, and commands such as `y y` (copy), `x` (move), `d D` (delete), `r` (rename), and `i` (view).
  - Text fields: Normal and Visual modes with motions, operators, and counts (`d 2 w`, `c c`), registers (`"a` … `"z`, shared by every field), undo and redo, Ctrl+o, Ctrl+r, and Ctrl+v.
  - Lists, dialogs, and the pull-down menu: `j`, `k`, `g g`, `G` move, `q` closes; `/` filters a list and `d d` deletes its row. The viewer and the help scroll as vim and less do.
  - The F-keys stay mc's: F1 … F10, Shift+F6, Shift+F7, Shift+F9, Alt+F1, and Alt+F2.
- Key hints, as which-key shows them: after a key such as `g` or Ctrl+w, the keys that can follow it appear at the bottom; Ctrl+k shows every key of what is in front.
- A command line: `!` runs a shell command in the panel's directory, locally or on the panel's host; `:` runs commands of Noon Commander (`:!command` so far). Ctrl+j or a trailing `\` starts a new line, and Tab completes as vim's `:!` does.
- Command history per host in `history.toml`: Up and Down (Ctrl+p, Ctrl+n) on the command line, and `q :` for a window of it. A command that starts with a space is not kept.
- `g <` shows the output of commands, as vim does, with `[exit N]` after a command that failed.
- Workspaces: `t W` saves the tabs of both panels under a name, `t w` lists them to restore, rename, or delete. They are kept in `workspaces.toml`.
- Mouse: a click moves the cursor, a double click opens, a right click marks, and the wheel scrolls; menus, dialogs, tabs, and the F-key bar take clicks too.
- Fuzzy search, as fzf does it, in quick search, the location menu, the tab menu, and the zoxide window.
- Rename in place: Shift+F6 or `r`.
- Shift+F9 or `g M` opens the pull-down menu on the command that ran from it last.
- `n`, `N`, and Shift+F7 repeat the last quick search.
- A dialog with Retry and Cancel when a connection fails or is lost; the panels on a lost host keep their directory and read it again once it connects.
- The terminal's title shows the active panel's directory and is restored on exit.
- The kitty keyboard protocol, where the terminal has it (Shift+Enter starts a new line on the command line; Ctrl+i, Ctrl+m, and Ctrl+[ act as Tab, Enter, and Esc), and bracketed paste, so a pasted line break never runs a command.
- Settings, all in Options → Configuration: `ui.which_key`, `ui.which_key_delay_ms`, `ui.mouse`, `ui.wheel`, `ui.fuzzy_search`, `ui.terminal_title`, `shell.pause`, and `shell.history_size`.

### Changed

- The location menu (Ctrl+w 1, Ctrl+w 2, Alt+F1, Alt+F2) groups places under Favorites, Mounts, and SFTP, shows the places used last first (kept in `recent.toml`), and hides the rest behind a `N more…` row ([ADR 0021](docs/adr/0021-location-menu-replaces-the-virtual-root.md)). F4 and F8 there edit a host's settings and disconnect it.
- Disconnecting a host leaves its panels in place, without entries.
- The list of tabs is a tab menu (`t h`, `t l`), drawn over its panel like the location menu; `d d` or F8 closes a tab.
- Text fields open in Insert mode with the cursor after the text, rather than with the text selected.
- Tab completes paths as vim's 'wildmenu' does, going through the matches, and ignores case.
- F9 always opens on the active panel's menu, at its first command.
- Ctrl+l redraws the screen everywhere, not only in the panels and the viewer.
- Panel titles and the tab menu show the home directory as `~`.
- Keys are written one way everywhere: `Ctrl+r`, `Alt+W`, `G`, `Shift+F6`, `PgUp`.
- The panels give a line to the mode line.
- Release builds use full link-time optimization: the binary is about 6% smaller.

### Removed

- The mc keys other than the F-keys: Esc and a digit no longer stand for an F-key, and the location menu has no digit hotkeys.
- The virtual root and the list of hosts: volumes and hosts are chosen in the location menu.
- `ui.type_to_search`: `/` starts quick search. The key is now an error in `config.toml`; remove it.

### Fixed

- The Homebrew formula, which Homebrew rejected for its `url` in `on_arm` and `on_intel` blocks.

## [0.1.0] - 2026-10-03

First release.
