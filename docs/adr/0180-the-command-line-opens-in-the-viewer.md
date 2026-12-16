# 0180. The command line opens in the viewer

- Status: Accepted
- Date: 2026-12-16
- Amends [ADR 0019](0019-shell-command-line.md), [ADR 0086](0086-groups-of-keys-live-in-the-preset.md) and [ADR 0143](0143-a-viewer-opens-over-the-one-on-screen.md)

## Context

Running a command meant closing the viewer and losing the place in the file. The file can be in a subdirectory found by a search, or on another machine: the log is local even when the active panel is on a host. A comparison can span two hosts.

## Decision

- In every viewer, `!` and `:` open the same command line as in the panels. The viewer's Command line group sits between Files and Other. `q` still closes the viewer.
- The active panel determines the directory and host for the shell, its prompt, completion and history. `:!command` runs in the same place as `!command`.
- Closing the line or returning from the shell gives the keys back to the viewer. Extra rows of a command cover the bottom of the viewer instead of resizing it, so they cannot reset its horizontal scroll.
- Ctrl+\\ from a command line opens the log over it, even when the command line belongs to a viewer. The log can open its own line. Closing the log restores the draft and any history window or completion list it covered.
- Connection prompts and command errors go above the log in the order they arrive. A dialog under the log cannot hold up a connection started from it.

## Consequences

The app handles both keys. `noc-viewer` needs no knowledge of the shell or the panels. A command can change the file on screen; `R` reads it again or repeats a comparison.
