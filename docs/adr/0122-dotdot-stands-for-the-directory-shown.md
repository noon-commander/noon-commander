# 0122. `..` stands for the directory shown

- Status: Accepted
- Date: 2026-12-03

## Context

The first row of a panel, `..`, led up and did nothing else. Its row showed `UP--DIR` and no time, its status line `..` alone, and F5, F6, F8, `f #`, and `g x` on it did nothing, without a word, as it was the one row that was not an entry ([ADR 0021](0021-location-menu-replaces-the-virtual-root.md)). To copy, move, rename, or delete the directory one was in, one had to go up and find it first. Far's `..` stands for the directory shown: its time and attributes, and Shift+Enter, Ctrl+Ins, and the like act on it.

## Decision

- **`..` stands for the directory shown, as its parent lists it**: a listing comes with the directory itself (`Listed.this`), read with `symlink_metadata` beside the entries, and with `read_link` if it is a symlink, whose target is a directory then. Locally it is one more call to the system; on a host, one more SFTP request in the same round trip. A `/`, which has no `..`, has none; a path that ends in `.` or `..` has none either, as that is no name a parent lists; one that cannot be read leaves `..` as it was.
- **Its row** keeps `UP--DIR` as its size, as in mc, and has the time, the mode, and the owner of the directory; **its status line** has the directory's name and its details, as any directory's, a symlink's target too.
- **The commands of files act on it** where nothing is marked: F5, F6, F8, `f #`, and `g x` take the directory shown, in its parent (`Panel::chosen`, which gives the directory the entries are in with them). Marks come first, as before. Shift+F5 and Shift+F6, which take the entry under the cursor alone, marked or not, take it too (`Panel::under_cursor`): Shift+F5 copies it beside itself, and Shift+F6 renames it in the row of `..`, its field holding the directory's name over `..`. F3 and F4 do there what they do on any directory: F3 opens it as Enter does, which on `..` goes up, as in mc, and F4 does nothing.
- **F8 asks the question it asks for any directory**, `Delete directory "x" and everything in it?`, but with No the default: the cursor lands on `..` in every directory it enters, where F8 did nothing, so F8 and Enter out of habit would delete the whole directory. mc refuses to delete the directory one is in; here the question names it, and Yes takes a key of its own.
- **The field of F5 and F6 reads a path from where the sources are**, as does its completion: on `..` from the parent, so that a name alone renames the directory shown, rather than putting it inside itself.
- **Panels on a directory a job moves or deletes, or in it, go with it**: a move says where it put each source it was given (`noc_ops::Event::Placed`), under the name a question about a taken name gave it, once the source is gone: after a rename, or once the copy that moves it has removed all of it; once the job ends, the panels on that source go there, and those deeper inside it to the same place in it there. A source that stays, as the move skipped some of it or was aborted, is not placed, so that a panel on it is not taken to a copy that holds only part of it. The panels on a source that a delete took, or that a move did not place, read where they are again, and go up past what is gone, a directory at a time, without the dialog of a failed listing. This holds for any job, not only one started on `..`, for the sources that panels showed or were in as it started (`Job.followed`), and the panels on them or in them as it ends. Shift+F6, which renames at once and is no job, takes the panels on what it renamed, or in it, to its new name, any directory, not only from `..`.

## Consequences

- The directory one is in is copied, moved, renamed, deleted, hashed, and opened in place, and F6 or Shift+F6 on `..` with a new name renames it and stays in it.
- In a directory reached through a symlink, `..` is the link: F5 copies the link, F8 deletes it, as on the link's row in its parent.
- A panel on a source that no panel showed or was in as the job started does not follow it; it finds out at its next reading. One that went to a source a panel showed then, or into it, goes with it too, and one that left it stays where it went, even while it still waits for that listing, unless it went into the source; should that listing fail, it stays on the source that is gone.
- A selection of Visual mode on `..` alone acts on the directory shown, as Normal mode does, though the line of the mode counts no entry.
- This supersedes ADR 0021 in part: `..` is still no entry, but it is no longer a row that every command but Enter passes by.
