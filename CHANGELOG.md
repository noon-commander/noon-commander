# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Releases have Linux binaries for x86-64 and 64-bit ARM, linked statically with musl, so that they run on any distribution ([ADR 0089](docs/adr/0089-static-linux-binaries-with-musl.md)).
- Packages for Arch Linux in the AUR: `noon-commander` builds a release from its sources, `noon-commander-bin` installs its binary, and `noon-commander-git` builds the latest commit ([ADR 0090](docs/adr/0090-aur-packages.md)).
- A click on the jobs in the top right corner opens the list of background jobs, as `f j` does.
- `/` in the search of a tree (`f /`, `f f`), wherever the focus is but the open list of the modes (in a field from Normal mode, or `Ctrl+o /` in Insert mode), filters what it found without searching again, as the help's search: a line shows with its file, and a file whose path matches with all its lines; the count over the buttons says how many of all it shows, `1 of 3 lines in 1 of 2 files`; the help (F1) lists the keys of the filter. While the filter shows, Tab and Shift+Tab go through it in the order the dialog is drawn, the field of the files, the filter, the rows, past rows that show none, and a click on it types in it at the character clicked on, one on a row going back to the rows ([ADR 0152](docs/adr/0152-the-search-of-a-tree-filters-what-it-found.md), [ADR 0153](docs/adr/0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md)).
- The line of the mode says `INSERT · Path field` in a path field of Go to directory, F5, F6, F7, and Save, and `INSERT · Completion list` while the list of completions has the keys, where both said `INSERT · Dialog`: Tab completes there, but goes to the next field everywhere else ([ADR 0151](docs/adr/0151-the-line-of-the-mode-names-path-fields.md)).
- Pause in the window of a job, and in the list of jobs for the selected one, holds it between two chunks or two entries, and Resume lets it go on; meanwhile the window says `Paused`, in an info callout ([ADR 0148](docs/adr/0148-callouts-look-as-marked-rows.md)), the list of jobs `paused`, in the colors of warnings, and its time, speed, and time left stand ([ADR 0104](docs/adr/0104-pause-holds-a-job-between-its-steps.md)).
- The list of jobs (`f j`) says `asking` for a job whose question waits for an answer, where it said how far the job was; `waiting` and `aborting` are faint there, as they ask nothing ([ADR 0105](docs/adr/0105-the-states-of-jobs-stand-out-by-what-they-ask.md)).
- The window of a job says how long it has been paused, `Paused for 1:20`, with its gauge faint; `Waiting for other jobs to finish…` and `Aborting…` are faint, and Pause goes while the job aborts. The jobs in the top right corner say how many of them wait for the user or a host, `2 jobs 37.5%, 1 asking`, in the colors of warnings ([ADR 0106](docs/adr/0106-the-window-and-the-corner-speak-as-the-list-of-jobs.md)).
- The window of a job tells its files from its directories, `F: 1,000   D: 234` as it counts, with the size of the files found under its gauge, where its bytes will start, `4.2G`, and the time it has counted, `Time: 0:12`, which goes on as it works; a job that waits its turn has its gauge alone, across the window, with no counts ([ADR 0118](docs/adr/0118-the-size-a-job-found-follows-its-gauge.md), [ADR 0120](docs/adr/0120-a-waiting-job-shows-its-gauge-alone-a-counting-one-its-time.md)); as it works, how many of each are done, `F: 150/1,000   D: 12/234`, a delete too, with its gauge still following the entries and no time left ([ADR 0109](docs/adr/0109-a-delete-counts-bytes-but-goes-by-its-entries.md), [ADR 0110](docs/adr/0110-a-job-tells-its-files-from-its-directories.md)).
- The window of a copy, a move, or a checksum of more than one file has a gauge of the file at hand over the gauge of the job ([ADR 0113](docs/adr/0113-the-file-at-hand-has-a-gauge-of-its-own.md)).
- The window of a job says its bytes done of all on a line under its gauge, `1.2G/4.2G`, a delete's too, and those of the file at hand, of its size, under the gauge of the file, each gauge keeping its bar and its percentage alone; `0B/0B` for empty files, and no line while a move renames, whose sizes are not known. A line across the frame sets the job as a whole, under it, apart from the entry at hand and the gauge of its file, over it ([ADR 0115](docs/adr/0115-the-bytes-of-a-job-follow-its-gauge.md)).
- The gauge of the file at hand has its speed and its time left under it, after its bytes, as the job's, `55.0M/100M   Speed: 3.0M/s   ETA: 0:15`: the speed over the last five seconds of the work on it, starting over with each file ([ADR 0116](docs/adr/0116-the-pace-of-a-job-follows-its-gauge.md)).
- The list of jobs (`f j`) says the speed of a job that moves data, between how far it is and its time left, `37.5%  2.0M/s     ETA 1:30` ([ADR 0116](docs/adr/0116-the-pace-of-a-job-follows-its-gauge.md)).
- The Reading window of the viewer says how fast it reads and how long it has left under its gauge, after what it has read, `4.0M/16.0M   Speed: 2.0M/s   ETA: 0:06`, and `Speed: -   ETA: -:--` until its first report ([ADR 0116](docs/adr/0116-the-pace-of-a-job-follows-its-gauge.md)).
- The window of a copy or a move says where it goes: under the entry at hand, `to`, then where it puts it, under the new name if one was given to a taken name; until the first entry, the directory it copies from and its target ([ADR 0112](docs/adr/0112-a-copy-tells-where-each-entry-goes.md)).
- The window of a job says how many entries it has skipped and how many failures it has skipped, asked about or not, after its files and its directories on one line under a line across the frame, its time at the right, its files and its directories even at zero, what it left once there is some, `F: 150/1,000   D: 12/234   S: 3   E: 2`; the number alone stands out in bold, that of the entries skipped in the color of warnings, that of the failures in the color of errors ([ADR 0111](docs/adr/0111-a-job-tells-what-it-skipped-and-its-failures.md), [ADR 0117](docs/adr/0117-the-counts-of-a-job-share-one-line.md), [ADR 0119](docs/adr/0119-what-a-job-left-shows-once-there-is-some.md)).
- Ctrl+g in a panel says where it is on the line of the mode, as vim's: its directory, the row under the cursor of the rows, and how far down (`"~/src" 5/42 11%`); after a count, the whole path, without `~`.
- `..` stands for the directory shown, as in Far: its row has the directory's time, mode, and owner, its status line the directory's name and details, and F5, F6, F8, `f #`, and `g x` on it, with nothing marked, copy, move or rename, delete, hash, and open that directory, Shift+F5 copies it beside itself, and Shift+F6 renames it in the row of `..`; a name alone in the field of F5 and F6 goes beside it, and the question of F8 has No as its default there ([ADR 0122](docs/adr/0122-dotdot-stands-for-the-directory-shown.md)).
- Panels on a directory that F6 moves go to where it went, once all of it has gone there, and those on one that Shift+F6 renames to its new name, and panels on one that F8 deletes go up, without a dialog; panels deeper inside it go along too ([ADR 0122](docs/adr/0122-dotdot-stands-for-the-directory-shown.md)).
- Help → About shows where the editor, zoxide, ripgrep, and fd are, under each, as found in `PATH`, and `noc debug version` prints it in new keys at its end: `editor-path`, `zoxide-path`, `ripgrep-path`, and `fd-path`.
- `/` searches the help (`g ?`, F1) in a filter across its top: the sidebar and the text show only the sections and the lines that match, About and the tips too, and all under a title that matches, with what matches highlighted. One line found is marked; Up and Down in the filter, and `n` and `N` outside it, go to the next and the one before through every section, and Enter goes to it in the whole text. It matches plain text or a regular expression, switched by Ctrl+s, and keeps how until Noon Commander quits ([ADR 0130](docs/adr/0130-the-help-searches-in-a-filter-over-it.md)).
- Quitting says on the terminal what it still waits for once a wait takes more than a second, a line each: `Waiting for the jobs to stop…`, `Waiting for the files to be saved…`, `Waiting for the renames to end…`, `Waiting for the connections to close…`, `Waiting for the changes to be saved…`; the prompt of the shell stayed away for up to ten seconds with no word. A wait that runs out says so, `Some changes were not saved in time and may be lost`, and a change that could not be saved while quitting, whose dialog no one saw, says why, as the dialog would ([ADR 0138](docs/adr/0138-quitting-says-what-it-waits-for.md)).
- At `log.level = "debug"`, or `log.filter = "info,noc_process=debug"`, the log says every program Noon Commander starts, ssh among them, with its arguments, its directory, and its pid, and how it ended: its exit code or signal, or that it was killed or left running when Noon Commander let it go ([ADR 0146](docs/adr/0146-every-program-starts-through-noc-process-which-logs-it.md)).

### Changed

- In the window of checksums of several files (`f #`), the filter is a stop of the focus of its own while it shows, over the rows: Tab in it goes to the rows rather than to the buttons, unless it hides them all, Shift+Tab on the rows goes back to it, and Tab from the last button comes round to it. A click on the filter of a list or of the window types in it, at the character clicked on, after Esc too ([ADR 0153](docs/adr/0153-the-filter-of-a-picker-in-a-dialog-is-a-stop-of-the-focus.md)).
- The filter of the window of checksums of several files shows only after `/` or while it has text, as that of the search of a tree; until then the rows start right under the title, and Tab goes past it ([ADR 0154](docs/adr/0154-the-filter-of-the-window-of-checksums-folds.md)).
- The filter over a list, the help's search, and the keywords of the zoxide window start with a funnel in place of `Filter:` and `Jump to:`, filled once something is typed, or with fzf's `>` without icons ([ADR 0155](docs/adr/0155-the-prompt-of-a-filter-is-a-funnel.md)).
- Tab, Shift+Tab, and Ctrl+d in a path field or on the command line open the list of completions at once: while the names are on their way, as on a slow host, a skeleton of the list stands under the field or over the line once 150 ms have passed, as many rows as the last list had, its shine crossing them. Its keys are the list's from the Tab on: typing filters the names to come, those of a Tab too, and Esc, Ctrl+e, and Enter close it, so that Enter right after a Tab no longer confirms the dialog or runs the command. After Ctrl+d in the list, an edit into another directory, Left, or Right, the list that showed stays until the names come, its rows taking no keys or clicks, then a skeleton of its size stands for them ([ADR 0150](docs/adr/0150-the-list-of-completions-waits-in-a-skeleton.md)).
- The question about a taken name, of a copy, a move, a rename, a save, or an edited copy going back, shows the times of both files to the second, `2025-10-17 14:05:07`, so that files changed within one minute tell apart, and a time a file does not tell as dashes, `---------- --:--:--`, where it was blank; the panels keep times to the minute ([ADR 0145](docs/adr/0145-the-question-about-a-taken-name-shows-seconds.md)).
- F5, F6, and Shift+F5 of one entry whose target the job finds to be the source or in it, through a symlink or a name spelled otherwise, offer Change…, which opens the dialog again with what was typed, as where the path shows it at once; the failure of the job offered only Skip and Abort, and the target had to be typed again.
- Noon Commander exits with 1, not 0, when quitting says on the terminal that something was not done: a wait that ran out, or a change, a file, or a rename not saved ([ADR 0138](docs/adr/0138-quitting-says-what-it-waits-for.md)).
- Help → About, `noc --help`, and the packages of Homebrew and the AUR describe Noon Commander in the words of the README, "A two-panel terminal file manager for macOS and Linux, written in Rust, where SFTP hosts work just like the local disk"; the packages say it short, "Two-panel terminal file manager where SFTP hosts work just like the local disk" ([ADR 0133](docs/adr/0133-one-description-of-the-app.md)).
- The F9 pull-down menu is reorganized into `File`, `View`, `Go`, `Search`, `Tools`, `Window`, and `Help`, without `Left` and `Right`: every command acts on the active panel (Ctrl+x F9 acts on the other), Go has the host commands and adds Jump back and Jump forward, Search adds Next match and Previous match, Window has Swap panels and adds Next tab and Previous tab, Tools and Help add Shell command…, Command history…, Command output, and Key hints…; a command ends in `…` when it asks for something before it acts. `Workspace`, with the tabs and the workspaces, is now `Window` ([ADR 0091](docs/adr/0091-pull-down-menu-without-left-and-right.md)).
- Ctrl+k opens the list of the key hints at once, to filter and run from, in place of Ctrl+k twice; after `g` or Ctrl+w it lists what can follow them. The hints at the bottom show on their own after such a key, and Ctrl+k in the list does nothing ([ADR 0092](docs/adr/0092-ctrl-k-lists-the-keys-at-once.md)).
- Quick search is typed on the line above the F-key bar, as vim's search, `/text` or `?text`, in place of the mode, and the status line of the panel keeps the name under the cursor ([ADR 0093](docs/adr/0093-quick-search-on-the-line-of-the-mode.md)).
- `K` shows the whole name under the cursor in two rows of the panels' status lines, the second starting with `»` as the viewer's wrapped lines, in place of a frame below the panels; without `K`, the status line cuts a long name at its end rather than its middle ([ADR 0094](docs/adr/0094-k-shows-the-whole-name-on-the-status-line.md)).
- The z keys scroll the status line with the names, as far as the end of its name ([ADR 0094](docs/adr/0094-k-shows-the-whole-name-on-the-status-line.md)).
- The z keys scroll each name in a panel no further than its end: names that fit do not move ([ADR 0095](docs/adr/0095-a-name-scrolls-no-further-than-its-end.md)).
- The status line of a panel shows the mode (`-rw-r--r--`) and the owner (`501:20`) of the entry under the cursor after its size, with a line before each; a narrow panel drops the owner first, then the mode, and `K` shows the name without them ([ADR 0096](docs/adr/0096-layouts-of-a-panel.md)).
- The status line shows the details of a symlink too, and the size of a directory; a name and a target too long for it are cut each on its own, sharing the room evenly ([ADR 0096](docs/adr/0096-layouts-of-a-panel.md)).
- The status line shows the owner and the group by name where known, else by number: every one locally, yours on a host, as `id` there names them; names too long lose their ends evenly before the owner is left out ([ADR 0098](docs/adr/0098-owners-by-name-where-known.md)).
- The mode and the owner set apart what is yours: the rest of them is dim, but the set of permissions that applies to you, and your uid and group; on a host, as `id` there says once it connects ([ADR 0097](docs/adr/0097-the-mode-and-the-owner-set-apart-what-is-ours.md)).
- The total of the marked entries in the panel's frame has the background of the marked rows in the themes that tint them.
- What a window says apart from the rest is a callout, which looks as a marked row: bars `▌` and `▐` on either side of it in the margins, in the color of its kind, that color faint under it in the Noon and Catppuccin themes, in 24-bit color, and in the light ones in 256 colors too, and an icon before its text, which keeps its colors: info, success, warning, or error. They are the limit and the errors of the search of a tree (`f /`, `f f`), and why it cannot search, what a list says in place of its rows, a host that does not answer and a pause in the window of a job, the verdict of the checksums, and in the Configuration dialog why a value cannot be used, in place of its red lines, and a setting that takes effect after a restart ([ADR 0148](docs/adr/0148-callouts-look-as-marked-rows.md)).
- Building from source needs Rust 1.100 or newer, in place of 1.88.
- The speed of a job is that of its last report, so it stays between reports rather than fall second by second; while the job stands still it is `-`, as the time left is `-:--`, and both are while a host of the job does not answer; once data moves again it goes on from about where it was, as the time it stood still is not in it ([ADR 0100](docs/adr/0100-the-speed-of-a-job-that-stands-still-is-unknown.md)).
- `t t` and `t T` go to the next and the previous tab, as `g t` and `g T` do; the tab menu moved to `t /`, and Ctrl+x `t /` opens the other panel's ([ADR 0101](docs/adr/0101-t-t-goes-round-the-tabs-and-t-slash-lists-them.md)).
- Abort of a job, by its button, Esc, `q`, or F10 in its window, or in the list of jobs, asks first, with No as the default; a job that waits its turn asks too, and once it starts, asks again as one that runs ([ADR 0102](docs/adr/0102-abort-asks-first.md), [ADR 0108](docs/adr/0108-a-job-that-waits-asks-too.md)).
- `user@host` stands in the right corner of the line of the mode, where vim has its ruler, and the keys typed so far in ten cells left of it, from their first cell, so that they stay in place as keys are typed; where `user@host` does not fit, the keys typed take the corner ([ADR 0031](docs/adr/0031-who-and-where-on-screen.md)).
- Disconnecting a host that jobs work on asks first, with No as the default: F8 or `d d` in the location menu, Disconnect host, and Cancel in Connection after a lost connection or about a host that does not answer; No gives Connection back ([ADR 0103](docs/adr/0103-disconnecting-a-host-with-jobs-asks-first.md)).
- A part of a whole is written one way everywhere, with a slash alone: the free space in the frame of a panel and the sizes of the location menu, `212G/994G` in place of `212G / 994G`, and the Reading window of the viewer, `At 32.0M/100M` and `4.0M/16.0M` in place of `At 32.0M of 100M` and `4.0M of 16.0M` ([ADR 0114](docs/adr/0114-a-part-of-a-whole-is-written-one-way.md)).
- The speed and the time left of a copy, a move, or a checksum stand under its gauge, after its bytes, `1.2G/4.2G   Speed: 2.0M/s   ETA: 0:40`, the speed in a place that stays whatever the width of the bytes, in place of the line of its time, whose time goes on the line of the counts, `Time: 0:10`, against its right side, its colon under that of the time left ([ADR 0116](docs/adr/0116-the-pace-of-a-job-follows-its-gauge.md), [ADR 0117](docs/adr/0117-the-counts-of-a-job-share-one-line.md)).
- The gauges of jobs, of the file at hand, and of the viewer's Reading window, the list of jobs, and the corner say how far they are with a tenth, `37.5%` ([ADR 0121](docs/adr/0121-a-gauge-shows-tenths-and-is-full-only-once-done.md)).
- On the command line, the first Tab in the list of completions puts in the entry under the panel's cursor, where it is one of several matches in the directory the word names, on `..` the directory shown; the list keeps its order, and Tab goes on to the next name from there ([ADR 0124](docs/adr/0124-the-command-line-completes-the-entry-under-the-cursor-first.md)).
- Typing filters the list of completions rather than closing it, a `/` listing the directory it names. Enter keeps what is in the field, the match or what was typed, and Esc puts back what was typed, as Ctrl+e does, both closing the list and staying in the field; with none chosen, Ctrl+y keeps the match Tab would put in. Tab keeps the only match left, and the page keys go as far as the list shows. Shift+Tab completes as Tab, in path fields too, where it no longer goes to the field before in Insert mode, and in the list goes on from the last match; Ctrl+d, or Ctrl+Space, lists the matches without putting one in ([ADR 0125](docs/adr/0125-the-list-of-completions-filters-as-it-is-typed.md)).
- The list of completions is in the colors of text fields, as the list of a combo box, and scrolls as it does, keeping rows above and below the match chosen. Both lists leave a blank on either side of their rows. The names in the list of completions are in the colors of their kinds, as in the panels, in every theme but `mc-classic`; with `ui.icons` they also have the icons of the panels in front of them. Over the command line the list is no narrower than 15 cells, as vim's 'pumwidth' ([ADR 0126](docs/adr/0126-one-pop-up-list-for-combo-boxes-and-completions.md)).
- Ctrl+d in the list of completions puts back what was typed and lists it again without the list blinking: it stays until the names come. Tab and Shift+Tab move the cursor of the open list of a combo box round, as in the list of completions ([ADR 0127](docs/adr/0127-tab-goes-round-a-combo-box-and-ctrl-d-lists-in-place.md)).
- The title of the help (`g ?`, F1) names the section shown, `Help · About` or `Help · Keys · Panels`.
- The groups under Keys in the sidebar of the help hang on lines from it, `├─ Panels`, the last on `└─`, as `tree` draws them, with icons or without; with icons they started left of the name of Keys.
- Keys in the sidebar of the help no longer folds: it is a title over its groups, which the cursor passes over, and Alt+k or a click on it shows the group chosen last. The cursor no longer rests on Keys while the text shows another group.
- Headings look alike in the help and the lists, the key hints of Ctrl+k and the location menu among them: bold, in the color of titles, with no line; in Ctrl+k and the help after faint `#` as Markdown's, as many as they are deep, and with a blank line over each but the first, `# Navigation`; in the help `# Panels` over `## Navigation`, in place of a line across, `── Panels ──` ([ADR 0132](docs/adr/0132-one-look-for-headings.md)).
- The list of completions matches as a field that searches: by the start of the names, or as fzf does, best first, with smart case, case ignored, or case. The keys after Ctrl+s in it switch them, or a click on the glyphs at the right of its bottom line, and the list matches what was typed again; it opens in `ui.default_search_mode`, `fzf` by default, plain for `regex`, then as it was last. A capital typed now makes case count, as in every field. The commands of `$PATH` are listed whole, once per Tab ([ADR 0128](docs/adr/0128-the-list-of-completions-matches-as-a-field-that-searches.md)).
- Of several matches, Tab puts in only the start they all share, as the names have it, and shows the list with none chosen, as vim's `wildmode=longest:full,full` and the shells do; the next Tab puts in the first match, and Ctrl+e, Esc, and going round put back what was typed, without that start ([ADR 0129](docs/adr/0129-tab-puts-in-the-start-the-matches-share.md)).
- The viewer (F3) and the help (F1) mark the end as less does, `(END)` in place of `End`, which read as the name of the key; the viewer says `(FOLLOW)` while it follows its file, and its dimmed line after the text `(EOF)`, or `(MORE)` in place of `more below` while the file goes on past what was read ([ADR 0131](docs/adr/0131-the-marks-of-the-end-are-capitals-in-parentheses.md)).
- A new `config.toml`, `hosts.toml`, `workspaces.toml`, or `recent.toml` gets the mode the umask allows, `0644` under the usual one, however it came to be: the Configuration dialog, F4 in the location menu, and Noon Commander itself made them `0600`, unlike `noc config init`. `history.toml` is still made `0600`, since commands may hold secrets, and a file there keeps its mode ([ADR 0139](docs/adr/0139-config-init-replaces-its-files-whole-and-new-files-go-by-the-umask.md)).
- Error dialogs show each error of the reason on a line of its own, `cannot read /home/user/.local/state/noc/history.toml` over `Permission denied`, and the code after the last in parentheses, `(errno 13)` or `(SFTP 3)`, in place of the line `Code: 13`, which is gone where there is no code. An error of TOML in `config.toml` or `hosts.toml` keeps its lines, with the caret under the place in the file, where it showed `?` ([ADR 0135](docs/adr/0135-a-reason-in-lines-and-its-code-after-it.md)).
- The search of a tree (`f /`, `f f`) is titled `Find`, and says where it searches on the line over the rows, whose paths start there, after the icon of a directory, as the panel's title has it: `╟─  ~/src/noc ───╢`. Its title said `Find in ~/src/noc`.
- The search of a tree has no status under its rows: how many the rows show is on the line over the buttons, at its left end, after a magnifier, or `#` without icons, `╟─ # 3 lines in 2 files ──`, and grows as they come, after `Searching…` until the first; once it found nothing, zero in the words of what it searches for, `0 files and 0 dirs` by name, the files apart from the directories, where it said `0 files`; that it stopped at the limit, now `Stopped at the limit of 10,000 results.` where it said `Stopped after 10,000 results: Configuration → Search.`, and the errors, are the last lines of the room of the rows, so that the rows get two lines more. By name, and listing the files with no text, the skeleton of its rows has the bar on the left alone, as such rows have nothing on the right ([ADR 0147](docs/adr/0147-the-search-of-a-tree-counts-on-the-line-over-its-buttons.md)).
- Dots turn in front of a title only while the window waits for what it shows. The search of a tree (`f /`, `f f`) turns them in front of its count while it searches, in place of its icon, `╟─ ⠹ 12 lines in 3 files ──`, and none in its title; the zoxide window (`g z`) none while it asks for its keywords. Their rows of the last answer take no Enter, Go to, View, or Edit while the next is asked for, and a skeleton as tall stands for them once it takes a while ([ADR 0149](docs/adr/0149-dots-in-a-title-wait-for-what-the-window-shows.md)).

### Removed

- F9 → Workspace, now Window, no longer lists the saved workspaces: Workspace list… (`t w`) opens their window, which restores them by name ([ADR 0091](docs/adr/0091-pull-down-menu-without-left-and-right.md)).
- `g n` and `g c`, ranger's keys for a new tab and to close one: use `t n` and `t c` ([ADR 0101](docs/adr/0101-t-t-goes-round-the-tabs-and-t-slash-lists-them.md)).

### Fixed

- A click on the row under the cursor of the search of a tree (`f /`, `f f`), the first one as it opened too, keeps the cursor on that row while the search finds more before it, so that a double click goes to the row clicked on rather than to the one found first.
- The help (F1) lists the keys that only the key hints (Ctrl+k) showed: those of the filter of the window of checksums while it takes text, F3, Tab, and Shift+Tab, which say there that they leave the filter; F3 and F4 in the fields of the search of a tree in Normal mode; and `j` and `k` on the command line in Visual mode.
- With icons, the files that `f /` and `f f` find have the icon of their name, as in the panels; each had the icon of files.
- The hint of `animations.spinners` in the Configuration dialog, and its comment in `noc config init`, say that it stops the shine over what is still to come too, not the dots alone.
- Enter, F3, F4, and a double click in `f /` and `f f` no longer go to or open what the search found before it failed, as when a host goes, while why it cannot search shows in place of the rows: the rows go with it.
- Reading a directory again, with `R`, after a command, or once its host is back, keeps the rows on screen where they were; the rows could move up a row or more, under the cursor still on its entry.
- The question about a taken name shows a size a file does not tell, as from a server that does not, as `-`, where `bytes` stood alone ([ADR 0145](docs/adr/0145-the-question-about-a-taken-name-shows-seconds.md)).
- F5 and F6 with Overwrite on a host, or between two, with `transfer.atomic_upload` off, no longer leave both names empty where the file they replace is the source under another name, which SFTP does not show: a hard link of it, or the file itself through another alias of the host. Nor do they between a host and the local file system where that reaches the host's files, as on this machine through `localhost`, a home on NFS that both share, or an sshfs mount. A file that may be its source goes through a hidden temporary name, as with `atomic_upload` on: between hosts always, and between a host and the local file system where the two agree in size and time. Other uploads and downloads, and new files, are still written directly ([ADR 0140](docs/adr/0140-a-copy-between-hosts-replaces-through-a-temporary-name.md)).
- F6 of a file or a symlink to its own path through another alias of its host, or between a host and the local file system that reaches its files, no longer loses it, with `transfer.atomic_upload` on too: the copy took the source's place, then the move removed its source, which was that copy. It fails, `It is the source itself`, as F5 does now, and F6 of a directory into itself so fails at once, keeping all in it, its empty directories too. Where neither side may make a directory, as from a folder that only hands out files into one that only takes them, F6 into a directory already there leaves the directories in the source ([ADR 0140](docs/adr/0140-a-copy-between-hosts-replaces-through-a-temporary-name.md)).
- F5 and F6 with Overwrite, without Preserve, no longer give the file they replace through a temporary name the default permission bits, which made a file of mode `0600` readable by others: it takes those of the file it replaces, without setuid, setgid, and sticky, before any byte goes in, as a file written directly and a save do, where the server lets it ([ADR 0140](docs/adr/0140-a-copy-between-hosts-replaces-through-a-temporary-name.md)).
- F6 of a directory into a symlink that leads to it, or into a directory in it, no longer copies the directory into itself and removes its files as it goes, where the rename fails as crossing file systems: it fails at once, `It is in …`, as for such a target typed as it is, and so does F5, which made a copy within its source. F5 and F6 no longer go into a directory in the target, at any depth, that is in the source through a symlink, on it or above it, which put the copy within its source, and replaced its files with Overwrite before they were copied; on a host, F5 no longer goes into a symlink, or through one on the way, that leads to the source itself, which asked about each file as a taken name and emptied it with Overwrite and `transfer.atomic_upload` off: it fails, `It is the source itself`.
- F5 and F6 also refuse to put a directory into itself where its paths do not show it: locally by device and inode, as across a bind mount, or on a Linux file system that ignores case, as vfat, exFAT, or ext4 with casefold; on a host whose file system ignores case, by names that differ only in case or Unicode form where the directory they are in does not list both, as an OpenSSH server keeps paths as typed ([ADR 0141](docs/adr/0141-a-name-spelled-otherwise-is-told-by-inodes-or-listings.md)).
- Shift+F6 and F6 of a file on a host whose file system ignores case, to the name of another file in another case, as `name` to `OTHER` where `other` is there, no longer replace that file without asking where the two agree in size, time, permissions, and owner, as two empty files: they ask about the taken name, and F5 there no longer fails, `It is the source itself`, but asks too. The entry under its own name in another case is still renamed to that spelling ([ADR 0141](docs/adr/0141-a-name-spelled-otherwise-is-told-by-inodes-or-listings.md)).
- `noc config init --force` no longer leaves `config.toml` or `hosts.toml` empty or cut short when the write fails, as on a full disk: it replaces each file atomically, keeping its permission bits, so it now replaces a read-only file too. It holds the lock that changes of the settings hold, so one that the Configuration dialog saves at that moment no longer writes over the defaults ([ADR 0139](docs/adr/0139-config-init-replaces-its-files-whole-and-new-files-go-by-the-umask.md)).
- Save… of the checksums with Overwrite no longer leaves the file there cut short or empty when the write fails, as on a full disk: it writes under a hidden temporary name beside the file and renames it once complete, with the permission bits of the file it replaces, unless `transfer.atomic_upload` is off; a directory of that name is an error at once. So Overwrite replaces a symlink there rather than what it leads to, and needs the right to write in the directory rather than in the file; with `atomic_upload` off it works as before. Two saves to one file no longer take each other's bytes, nor lose the end of one: they go one after another. What a save on a host could not remove, as when the connection was lost, the next save there, as its Retry, removes ([ADR 0137](docs/adr/0137-a-save-writes-under-a-temporary-name.md)).
- F8, F5, and F6 no longer reach outside the tree they work on when another program puts a symlink in place of a directory in it while they run: F8 and F6 removed what the symlink leads to, F5 and F6 copied it. They read and remove each entry in its directory, held open from the entry they were given down, and ask about a directory that is now a symlink, which Skip keeps. F6 removes a local file only while its name leads to the file it copied, as it was then, and asks otherwise, `It is not what the job found there`, as for a file an editor saved anew or wrote to meanwhile, rather than remove what it did not copy. F5 and F6 no longer copy a file that a symlink took the place of after they counted it, but ask about it. F5 and F6 give a copy its permissions and time through the file they write, and a directory they made through the directory they open there, so a symlink put in its place takes them to nothing else. Over SFTP, which reads and removes by path only, a directory is looked at once as the job goes into it ([ADR 0136](docs/adr/0136-jobs-work-through-what-they-opened.md)).
- F5 and F6 of a file, and `f #`, no longer hang on a FIFO that another program put in the place of a file after they counted it, waiting for a writer, nor read without end a symlink to `/dev/zero` put there: locally they open only a regular file, a FIFO without waiting, and ask about anything else, `It is not what the job found there` ([ADR 0136](docs/adr/0136-jobs-work-through-what-they-opened.md)).
- F5 and F6 with Overwrite onto a FIFO, with `transfer.atomic_upload` off, no longer hang waiting for a reader, here or on a host with its SFTP server: a FIFO, a socket, or a device in the way is removed first, as a symlink is, and the file takes its place, as with `atomic_upload` on.
- F4 on a symlink to a file on a host edits that file, under the symlink's name, and sends it back there, so the symlink stays: it copied the symlink itself, which here led nowhere, `Cannot edit`, or to a file of this machine of the same path, as `/etc/hosts`, which it edited in place of the host's, and then sent the symlink back, or a file in its place. A file on a host that F4 cannot look at, as a symlink that leads nowhere, is no longer copied: an error says why, with Retry; so does a directory, or a symlink to one, which the search of a tree on a host offers to edit: `Is a directory` ([ADR 0144](docs/adr/0144-f4-on-a-host-edits-the-file-a-symlink-leads-to.md)).
- A viewer no longer closes when another opens over it: the line of a question about a taken name, the log (Ctrl+\\), and the checksums viewed as text open over it, and once they close it is there again as it was, with its place, its wrapping, and whether it follows the file ([ADR 0143](docs/adr/0143-a-viewer-opens-over-the-one-on-screen.md)).
- F4 on a host no longer replaces, without a word, a file that changed there while its copy was in the editor: the copy goes back without a question only over the file as it came, by its size and time, and otherwise a question says `It changed while it was edited.`, with lines that view the edited copy and the file on the host, and Overwrite, Rename…, which puts the copy beside the file, and Cancel, the default, which keeps the copy where the question says ([ADR 0142](docs/adr/0142-an-edited-copy-asks-before-it-replaces-a-file-changed-meanwhile.md)).
- F4 on a FIFO no longer does nothing while a thread waits for a writer, and on a host no longer holds up its SFTP server, and the panels with it, until one comes: F4 reads the start only of a regular file, and goes to the editor at once with any other, or for a host's file to the copy, which fails on it.
- `sudo noc` no longer leaves root's files among those of the user who ran it, which that user could then not read, as `history.toml`: root goes by its own home directory, from the user database as ssh does, and by `XDG_*` and `TMPDIR` only where they name directories of its own. The location menu lists root's hosts, those that ssh connects to as root ([ADR 0134](docs/adr/0134-root-goes-by-its-own-directories.md)).
- Tab completes names that start with a dot with no dot typed where the panels show them (`ui.show_hidden`, `o h`), in the fields of dialogs and on the command line ([ADR 0124](docs/adr/0124-the-command-line-completes-the-entry-under-the-cursor-first.md)).
- Dates and times pad their numeric fields for columns, from a language tag and from the system on macOS: `en` writes `12/04/26 01:58 AM` rather than `12/4/26 1:58 AM`, so the `Modify time` column lines up.
- A gauge no longer says `100%`, nor has its bar full, while the last bytes of a large file still move: it rounded from 99.5% up, and now says `99.9%` at most, its bar a cell short, until all of it is done ([ADR 0121](docs/adr/0121-a-gauge-shows-tenths-and-is-full-only-once-done.md)).
- Two Noon Commanders that change the settings, a host's settings, the workspaces, or the command history at once no longer lose one of the changes: each reads and writes the file while it holds a lock.
- Two changes of a host's settings (F4 in the location menu) made one right after the other no longer end with the first one saved: they are saved in turn, and quitting waits up to five seconds for those not yet saved.
- Quitting right after a change of the settings, a workspace, the command history, or the places used last, as on a slow or network disk, no longer loses the change: quitting waits for those not yet written too, in the same five seconds.
- Quitting right after Save… of the checksums no longer leaves the file unsaved, or cut short with `transfer.atomic_upload` off: quitting waits for the save, in the same five seconds as for the jobs, then makes the saves to that file that waited for it, and says on the terminal which could not be made and why, as a name taken by then, which it does not ask about ([ADR 0138](docs/adr/0138-quitting-says-what-it-waits-for.md)).
- Quitting right after Shift+F6 on a host without `posix-rename` no longer cuts the rename off with the connection, which could leave the file it was to replace aside under another name: quitting waits for the renames under way, in the same five seconds as for the jobs, and says on the terminal which failed and why, and where such a file went ([ADR 0138](docs/adr/0138-quitting-says-what-it-waits-for.md)).
- A job on a host whose connection died without a word, as after a link that was bad for a while, no longer waits for hours: once the host's SFTP server has sent nothing for `ssh.sftp_timeout_secs` (60) while requests wait, Connection asks, `web has not answered for 60 seconds`, with Reconnect, which connects again and lets the job go on, Wait, for a server that is only busy, and Cancel; 0 waits forever ([ADR 0099](docs/adr/0099-connection-asks-about-a-host-that-says-nothing.md)).
- The window of a job on a host whose SFTP server has sent nothing for 5 seconds while requests wait says so, `web has not answered for 0:25`, with the time running, and the list of jobs `no answer`; both stand out in the color of warnings, as `Waiting for web to connect…` and `offline` now do ([ADR 0099](docs/adr/0099-connection-asks-about-a-host-that-says-nothing.md)).
- A connection that died while idle is found within a minute and a half: after 30 seconds without traffic, it asks the server something small, which the same timeout then holds for ([ADR 0099](docs/adr/0099-connection-asks-about-a-host-that-says-nothing.md)).
- A panel that goes to another directory while a job, F7, or Shift+F6 ends in the one it leaves gets there: the end of that work no longer reads the directory it left again in its place.
- The indicator of the input source that macOS shows on a switch of the keyboard layout, and the window of an input method, no longer show wherever the last frame happened to end: while no field has the cursor, the hidden cursor rests right after the mode, or the message in its place, on the line above the F-key bar.
- On a host, Go to directory (`g d`) with `~/..`, `~/app`, or `web:app` shows the directory by its whole path; the panel said `..` or `app`, and Up from `..` led back to where the host opens. `~`, `~/`, and `web:` alone go to the home directory of the host, not to its `start_dir` or its last directory, and no longer send the other panel to its `other_dir`.
- F5 and F6 to `web:~/…` copy into the home directory of `web`; they made a directory named `~` there. Targets from the home directory of a host, in F5, F6, F7, and Save, are read again in the panels on them once done, and F5 and F6 refuse to put a directory into itself there too.
- Paths typed in F5, F6, F7, Save, and Rename… of a taken name resolve `.` and `..` by name, as Go to does, here and on hosts: the panels on where they lead read it again once done, and F5 and F6 refuse to put a directory into itself through `..` too.
- An SFTP channel over a master that is gone, which ssh then replaces with a direct connection, no longer delegates Kerberos credentials where the ssh config asks for it: it now gets every option that turns forwarding off, as the master does ([ADR 0062](docs/adr/0062-forwarding-is-never-allowed.md)).
- A host can no longer drive the terminal through what the subcommands print: ssh prompts, names in `noc debug ls`, and errors show control characters as `?`, as the TUI does, and so do the echo of a command of the command line and the origin of the formats in Help → About and `noc debug version`.
- F5, F6, and Shift+F6 no longer replace a file that another program, or another job, put under the free name they go to while they worked: they rename in a way that fails if the name is taken, locally and over SFTP, where the file system allows; then they ask about the taken name, and a copy under a temporary name keeps what it wrote, without copying it again ([ADR 0123](docs/adr/0123-a-rename-to-a-free-name-replaces-nothing.md)).
- F5, F6, and Shift+F6 that replace a file no longer lose it when the rename fails. F6 with Overwrite across file systems on a host copies, as it does elsewhere, and leaves the file in place until the copy takes it. On a host without `posix-rename`, the file goes aside as `name.noc-PID-N` beside its name and back if the rename fails; one that cannot go back, as when the connection is lost, goes back once the failure is answered, or stays in sight there, which the error of Shift+F6 says. A symlink that replaces something is made under a temporary name and renamed over it with `transfer.atomic_upload`, and what a symlink or a file written directly replaces stays until the source is read.
- F6 of a directory to the name of a file within one file system, with Overwrite, replaces the file: it failed with `Not a directory` here and `No such file or directory` on a host. Across file systems it still fails, at the rename, as a copy cannot put a directory in a file's place. An answer for the rest by size or time keeps such a file, as a directory has neither to weigh, and F6 of a directory to the name of a symlink to a directory goes into it, as F5 does; on a host it asks about the symlink and replaces it, as a host cannot tell whether it leads to the directory itself. F6 on a host no longer moves a directory into itself through a symlinked directory on the path, which lost its files once Overwrite was answered.
- The viewer no longer slows down as it reads on through a large file, or back up from where `G` took it, most on a host, whose parts are 256 KiB: each part it read, and each frame, went through all the parts read before.
- The viewer no longer reads a file again from its start when scrolled back up to it, where the file was empty when it opened and grew since, as a log followed with `F`.
- The search of a tree with ripgrep or fd no longer loses what it finds, without a word, in a tree with many files it cannot read: past 64 KiB of errors, ripgrep or fd here ended at its next one, and on a host the search could stop for good. The last error it tells of is no longer a line cut short.
- ssh that writes to stderr without line ends, as a host's SFTP server may make it, no longer makes Noon Commander take more and more memory: of each line it keeps the first 1,024 bytes, as why a connection ended already showed, and the log now cuts such lines there too.
- The key hints after Ctrl+s no longer show a way or a case that a field has alone, which changes nothing: `g` in the Files field of the search of a tree, which takes shell patterns only, and by name `m` too, where fd always tells case apart.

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
