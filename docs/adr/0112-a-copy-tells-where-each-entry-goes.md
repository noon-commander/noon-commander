# 0112. A copy tells where each entry goes

- Status: Accepted
- Date: 2026-12-03

## Context

The window of a copy or a move showed the entry at hand, its source, and nothing of where it went. The target was in the dialog of F5 and F6 alone; once the job ran, nothing said it, nor that a taken name had been given another. mc shows the source and the target of each file, each under a label; Far shows `Copying the file`, the source, `to`, and the target.

## Decision

- **Each entry, and where it goes**: under the source of the entry at hand, `to` on a line of its own, then the path the copy puts it at, as in Far. The path gets the whole width, cut in its middle as the source is, so that its name stays.
- **Under the name it takes**: the job reports the target with each entry (`Progress::target`), and again as soon as an answer or an earlier one for all gives a taken name another (`plan`), so that a symlink or an empty file, which report no bytes after that, show it too. An atomic copy reports the target, not its temporary name.
- **Until the first entry**, as the job waits for its turn or counts, and as a move counts what it could not rename: the directory of its sources and its target, as the dialog had them, so that the jobs that wait can be told apart.
- Only copies and moves have the two lines; a delete and a checksum keep their six. F4 shows where its copy goes too: the file of the runtime directory, and the file on the host.
- The row of the list of jobs stays as it was: the entry at hand alone.

## Consequences

- The window of a copy or a move is two lines taller.
- Each answer that renames a target costs one more report.
