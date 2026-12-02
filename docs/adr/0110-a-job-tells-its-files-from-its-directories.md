# 0110. A job tells its files from its directories

- Status: Accepted
- Date: 2026-12-02
- Amends: [ADR 0109](0109-a-delete-counts-bytes-but-goes-by-its-entries.md)

## Context

The window of a job counted entries alone: `1,234 found, 4.2G` as it counted, `150 of 1,234, 1.2G of 4.2G` as it worked. A thousand files and a thousand empty directories read the same, though the bytes are those of the files alone, and a delete goes through its directories only at the end, after what they hold.

## Decision

- **Files and directories apart**, in the style of the line of the time under it (`Time 0:10   ETA 0:40   2.0M/s`): `Files 1,000   Dirs 234   4.2G` as the job counts, `Files 150 of 1,000   Dirs 12 of 234   1.2G of 4.2G` as it works. Each part names what it counts, so no word takes a plural.
- **A file is any entry but a directory**: a symlink too, as jobs never follow them, and a special file. So is an entry the job could not look at and skipped, whose kind it does not know. A checksum hashes files alone; a directory it could not list and skipped is the only one it counts.
- **A kind there is none of is left out**: a copy of files says no `Dirs 0 of 0`, a checksum no directories at all. Files stay if there is none of either: `Files 0   0B`.
- **A move that renames** what it was given learns the kind of each only as it renames it, so it shows its entries, `3 of 5`, as before (`Progress::dirs` is `None`). Once it copies what it could not rename, its counts include the directories it renamed. Asking for the kind of each first would cost a request for each over SFTP before anything moves.
- The jobs report the directories among their entries (`Event::Scanning::dirs`, `Progress::dirs` as a `Tally`); the files are the rest. The gauge does not change: a delete's follows the entries, files and directories alike.

## Consequences

- The line of the counts is longer: on a narrow terminal it is cut short, as every line of the window.
- A part comes and goes as the first of its kind is found, so the line shifts while the job counts.
