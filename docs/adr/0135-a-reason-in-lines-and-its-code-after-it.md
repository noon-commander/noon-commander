# 0135. A reason in lines, and its code after it

- Status: Accepted
- Date: 2026-12-07
- Amends: [ADR 0063](0063-errors-in-parts-and-the-order-of-buttons.md)

## Context

An error dialog showed why something failed as one text: the error and each of its sources joined by `: `. `history.toml` that could not be read said `cannot read /home/user/.local/state/noc/history.toml: Permission denied`, wrapped wherever the width fell, so that the path ran into the reason of the system. An error of TOML, which ships its own lines with the line of the file and a caret under it, had its line breaks turned into `?`, as any control character is, and read as one long line of `?`s.

Under the reason stood the code on a line of its own, always there: `Code: 13`, `SFTP code: 3`, and `Code: —` where neither the system nor the server gave one, which was most often, as for what ssh said. ADR 0063 also had reasons start with a capital, which the words of the libraries, in the style of Rust's errors, do not.

## Decision

- **Each error of a reason stands on a line of its own.** `describe::reason` puts an error and each of its sources on a line, `\n` between them, and a line that wraps goes on under it. What the system says still leaves out the `(os error 13)` it puts after it. Text that has lines of its own keeps them, with the blanks they start with, as the caret of TOML needs: `cells::sanitize_lines` makes each line safe for the terminal and keeps the breaks, for `Reason::sanitized`, the reason of a listing, and the reasons of Connection and of a search that failed.
- **The code follows the last line, in parentheses** (`Reason::with_code`): `Permission denied (errno 13)` for an `errno`, `Permission denied (SFTP 3)` for a status of SFTP, which does not tell the `errno` on the host. Where neither gave one, the reason stands alone: no line, no dash. The number is written as the system gives it, not grouped, as a uid is not, and is no longer bold. A reason that goes on as text alone, as those of Connection do, takes its code into its text so; a sentence that ends in a reason has it last, as the rename whose replaced file could not go back.
- **A reason keeps the words of whoever wrote it.** The words of a library start in lower case, as Rust's errors do; Noon Commander's own, from Fluent, start with a capital. This replaces the capital of ADR 0063.
- **What shows on one line joins the lines by `: `** (`Reason::one_line`), as the messages of the viewer and the log, or by blanks, as the location menu does the reason of a host.

## Consequences

- `cannot read /home/user/.local/state/noc/history.toml` stands over `Permission denied (errno 13)`, and an error of `config.toml` shows where in the file it is, as `noc` prints it in the terminal.
- An error dialog loses the line of its code; a reason of several errors takes a line for each.
- A reason that a sentence of Fluent takes in its middle, such as why the editor could not run, may break that sentence where the reason has more than one error. Such reasons are most often one error of the system.
- A line of TOML wider than the dialog wraps, and its caret then starts the next row, away from the place it points at; the line and the column above it still tell where.
