# 0138. Quitting says what it waits for

- Status: Accepted
- Date: 2026-12-08

## Context

Quitting gives the terminal back first, so that a slow shutdown does not look like a hang of the screen. Then it waits: up to five seconds for the jobs told to stop, which clean up through sessions that are still there, and then up to five seconds for the connections to close and the changes of the state files sent so far to be saved (`config.toml`, `hosts.toml`, `workspaces.toml`, `history.toml`, `recent.toml`). Meanwhile the shell has its screen back but not its prompt: the user sees an empty line for up to ten seconds, with no word of what goes on, and a wait that runs out only reaches the log.

## Decision

- **A wait of quitting that takes more than a second says what it waits for**, a line on stderr each, as the terminal is the shell's again by then: `Waiting for the jobs to stop…`, `Waiting for the connections to close…`, `Waiting for the changes to be saved…`. The connections and the changes share their five seconds and are waited for together, so either line or both may come.
- **A wait that ends within the second says nothing**, as quitting otherwise says nothing: most end at once, and a line each time would only fill the shell's scrollback.
- **The words are Fluent text**, as all user-facing text; they name no host and no path, so they need no sanitizing.
- **A failed write to stderr is no error**: a terminal that went away, as on SIGHUP, takes nothing, and quitting goes on.

## Consequences

- A slow quit, as with a host that does not answer or a slow network disk, tells why the prompt has not come back.
- A wait that runs out still says only that it waited: whether the jobs stopped, the connections closed, or the changes were saved is in the log, not on the terminal.
- The lines stay in the shell's scrollback after Noon Commander has ended.
