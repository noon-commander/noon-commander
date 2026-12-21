# 0187. File commands under `f`

- Status: Accepted
- Date: 2026-12-21
- Amends: [ADR 0175](0175-f-d-shows-what-differs-in-the-viewer.md)

## Context

The hints after `f` in a panel listed searches, links, checksums, Diff and background jobs. To find common file commands such as Copy or Rename, a user had to look elsewhere. Diff also occupied `f d`, the natural partner of `f D` for moving an entry to the trash.

## Decision

- In Normal mode, `f g` views the file, reversing `g f` because `f v` already makes a relative symlink. `f e` edits and `f o` opens externally.
- `f t` (target) follows the symlink under the cursor in Normal mode. Go → Follow symlink keeps `g s` as its first key ([ADR 0172](0172-links-are-made-in-the-dialog-of-copies.md)).
- `f y` copies, `f p` duplicates the entry under the cursor, `f x` moves, `f r` renames in place, `f A` makes a directory and `f D` asks before deleting permanently.
- In Visual mode, add only the commands that act on the selected rows: `f y`, `f x`, `f o` and `f D`.
- Use `f c` for Compare in place of `f d`. Leave `f d` free for the trash and `f a` for creating a file.

## Consequences

The aliases share the existing actions. The File menu still shows each action's first key, including `g f` for View. Diff now shows `f c`. The viewer keeps `f j` for the progress of a directory comparison.
