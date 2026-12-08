# 0138. Quitting says what it waits for

- Status: Accepted
- Date: 2026-12-08

## Context

Quitting gives the terminal back first, so that a slow shutdown does not look like a hang of the screen. Then it waits: up to five seconds for the jobs told to stop, which clean up through sessions that are still there, and then up to five seconds for the connections to close and the changes of the state files sent so far to be saved (`config.toml`, `hosts.toml`, `workspaces.toml`, `history.toml`, `recent.toml`). Meanwhile the shell has its screen back but not its prompt: the user sees an empty line for up to ten seconds, with no word of what goes on. A wait that runs out, and a change that could not be saved while quitting, whose dialog no one sees, only reach the log. A save of a file, as Save… of the checksums makes, was not waited for at all: it went with the connection under it and the runtime, which left the file unsaved, or cut short with `transfer.atomic_upload` off, and the saves to the same file that waited for it never started. Nor was a rename of Shift+F6: on a host without `posix-rename`, one cut off with its connection could leave the file it was to replace aside under another name, unsaid.

## Decision

- **Quitting waits for the files being saved too**, in the same five seconds as for the jobs and together with them, before the connections close. Then it makes the saves to the same file that waited for one, in their order, as the app would have, each file's once the save under way to it has ended, apart from the others, but asks nothing: a name taken by then, as by the save before, is a failure, `Already exists`.
- **Quitting waits for the renames under way too**, in the same five seconds, before the connections close. A rename that finds its name taken is a failure that names it, `"notes.txt" already exists`, under the path of the entry renamed, as no one can be asked about it.
- **A wait of quitting that takes more than a second says what it waits for**, a line on stderr each, as the terminal is the shell's again by then: `Waiting for the jobs to stop…`, `Waiting for the files to be saved…`, `Waiting for the renames to end…`, `Waiting for the connections to close…`, `Waiting for the changes to be saved…`. The jobs, the files, and the renames share their five seconds and are waited for together, and so do the connections and the changes, so any of the lines of each group may come.
- **A wait that ends within the second says nothing**, as quitting otherwise says nothing: most end at once, and a line each time would only fill the shell's scrollback.
- **A wait that runs out says so, and what it may leave**: `The jobs did not stop in time and may have left unfinished files`, `Some files were not saved in time and may be left unfinished`, `Some renames did not end in time and may have left a file under another name`, `The connections did not close in time`, `Some changes were not saved in time and may be lost`. The saves of files that waited and never started are named after it, each as a failure, `Cannot save the file` over its path.
- **A change that could not be saved says why.** Once the waits are over, the reports that the app did not take, those still queued when its event loop ended or sent after it, are read: a failed save of the settings, a host's settings, the workspaces, the command history, or a file, and a failed rename, gives the head of the dialog the app would show, `Cannot save the host settings`, the path of a file under it, and the reason under that, where the file a rename was to replace went if it could not go back, a line each, indented by two spaces, with its code, as the dialog has them. Only the reports there by then are read, so that work that still sends cannot hold quitting up.
- **What quitting says was not done fails the exit status**: Noon Commander exits with 1 once a wait ran out, or a change, a file, or a rename is told as not saved; else with 0, as before. A script that runs it, or a shell that shows the status of the last command, sees that something is left to look at.
- **A failed read, and the places used last, say nothing**: a read changes no file, and the places used last only go to the log while Noon Commander runs too.
- **The words are Fluent text**, as all user-facing text. A reason, which may hold what a file or a host said, is made safe for the terminal first, as in a dialog.
- **A failed write to stderr is no error**: a terminal that went away, as on SIGHUP, takes nothing, and quitting goes on.

## Consequences

- A slow quit, as with a host that does not answer or a slow network disk, tells why the prompt has not come back, and what it could not do is on the terminal, not only in the log.
- A change that failed before the event loop ended had its dialog; one sent and failed after it, or failed while its dialog had not shown yet, is told on the terminal.
- A save that waited for another to its file is made while quitting without its question: one after Overwrite goes over the file, and one whose name is taken is told, not asked about.
- A save to a host that says nothing holds only the saves that wait for its file, as while Noon Commander runs; once the five seconds run out, they are named as not saved.
- In debug builds, `--slow-spinners`, `--slow-connections`, and `--space` pass the reports through tasks of their own, so a failure may come too late to be told.
- The reports held while another program has the terminal, as the editor or a command of the command line, are not told if a signal ends Noon Commander then: they go with the wait for that program.
- The lines stay in the shell's scrollback after Noon Commander has ended.
