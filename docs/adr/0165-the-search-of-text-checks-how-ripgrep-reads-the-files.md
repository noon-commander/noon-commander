# 0165. The search of text checks how ripgrep reads the files

- Status: Accepted
- Date: 2026-12-11
- Amends: [ADR 0027](0027-search-of-a-whole-tree.md), [ADR 0162](0162-the-search-of-a-tree-checks-the-arguments-of-its-walk-in-a-box-of-marks.md)

## Context

The Options of the search of a tree checked only how fd and ripgrep walk the tree (ADR 0162). ripgrep skipped binary files and compressed ones, took a line feed alone for the end of a line, and matched with Unicode, and nothing in the dialog changed that.

ripgrep's `--text` and `--null-data` search binary files, and then print what they hold: escape sequences, NULs, bytes that are not UTF-8. The rows showed a line made safe as names are (`noc_text::sanitize`), each control character a `?` that could not be told from one in the file, a tab too. The viewer showed such text safely already, tabs at their stops and what a terminal would act on as U+FFFD.

## Decision

- **The Text tab's Options have five arguments more**, after those of the walk: `--search-zip` (compressed files too, unpacked), `--crlf` (`^` and `$` take CRLF for the end of a line), `--no-unicode` (classes and case in ASCII, `.` any byte), `--null-data` (a NUL ends a line, binary files as text), and `--text` (binary files as text). Their letters: `z`, as ripgrep's `-z`, then `c`, `u`, `d`, and `t`. They go to ripgrep in that order, only to search lines, as they change nothing of the files it lists (`ripgrep::Reading`, beside `Walk`). The box keeps them as it keeps the others; by name fd has none of them.
- **ripgrep settles what overrides what**: `--null-data` takes `--text` with it and overrides `--crlf`, as it comes after it, and the marks stay as they are.
- **A line found shows as the viewer shows it**: tabs at the stops of the whole line, counted across the blanks it starts with, which the rows leave out, and the parts that match or not, and invalid bytes and what a terminal would act on as U+FFFD (`noc_text::file_text`, which the viewer's lines now use too). Paths stay as names show.
- **With `--null-data` a line ends at its NUL**, which the rows leave out, as a line feed otherwise (`Hits::for_query`); the line feeds within are its text.
- **An error of ripgrep is a message, not a line**: it starts with `rg:`, and its lines after it say what is wrong, what the program that unpacked a file said, between lines of dashes, or where a pattern is wrong; each counts once, and says what went wrong in its line that starts with `error:`, as a usage error has before the usage, or else in its last line of text (`ripgrep::ended`).
- **With `--null-data` View and Edit open the file at its start**: ripgrep numbers what lies between NULs, which no line of the file is. The rows keep that number.

## Consequences

- Binary files, compressed ones, and files with CRLF or in other encodings can be searched from the dialog, the lines of a binary file shown without harm to the terminal.
- `--search-zip` runs the programs that unpack each kind, `gzip`, `xz`, and others, as `PATH` finds them where ripgrep runs, on a host too; without them, ripgrep reads those files as they are and says nothing. Lines of a compressed file are numbered in its text unpacked, which View and Edit do not show. A file that its program cannot unpack, a broken archive, is an error: `xz: ./a.tar.xz: File format not recognized`.
- With `--text`, a binary file without line feeds is one line to ripgrep, and so may be a file `--search-zip` unpacks, which may take much memory; a line whose message from ripgrep passes 16 MiB is not read, which a binary line of a few MiB may do, as JSON writes its bytes longer, and its file shows without it.
- With `--no-unicode`, a match may end or start within a character, `caf.` matching the first byte of `é`; the parts on either side then show U+FFFD where the viewer shows the character.
- ripgrep before 12 has no `--no-unicode`; its usage error says so in place of the rows, `error: Found argument '--no-unicode' which wasn't expected, or isn't valid in this context`.
- U+FFFD in the rows is in their colors, not in the viewer's quiet style of what cannot be shown.
