# 0171. Panels light what changed in their directories

- Status: Accepted
- Date: 2026-12-12

## Context

Since [ADR 0170](0170-panels-read-their-directories-again-as-they-change.md) a panel reads its directory again as other programs change it. The rows then change under the eyes without a word: a file that came stands somewhere among hundreds, one whose size or time changed looks as before, and one that went leaves a gap that closes at once, so that what was below moves up by one row. Desktop file managers show nothing either; tools that watch something, as `watch -d` or the process lists of `htop`, light what changed for a moment.

## Decision

- **Reading the directory shown again lights what changed** for 3 seconds, whatever read it: a change from outside, `R`, or a job of Noon Commander's own. Not another directory, nor the first listing of one, nor what the panel does not show, as hidden files without `o h`. With `ui.highlight_changes`, on by default.
- **A file changed** where the panel shows something else of it: its kind, size, time to the second, permissions, owner or group, or where a symlink goes; not its inode, which no column shows. A rename is a file that went and one that came. `..` is never lit: its time changes with every file that comes or goes.
- **A row that came or changed** takes a background of its own over the row, `Theme.added` or `Theme.changed`, green and gold, which keeps the colors of the names where the theme has colors to spare; mc-classic sets black on green and on yellow, as on its warnings, and terminal underlines, and underlines in italics. The cursor of either panel and a selection keep their colors over it, as they show where the cursor is; a mark shows again once the light goes.
- **The row of a file that went stays in its place**, whole in `Theme.gone`, crossed out in the color of a broken link, for as long, then goes: the rows below move up once it goes, not as it went. It stands in front of the row of the next entry that was below it and is still there, or after the last row; read again meanwhile, it keeps its place and its time, and goes if its name comes back, which is then a row that came. The cursor, the mouse, and the commands pass it by, as its file is not there. The window scrolls over lines, those rows among the rows (`changes::OnLine`), so that the cursor stays on screen with its margin; a command that leaves the cursor on such a line puts it on the row after, or before as it scrolls up, so that the window does not stop there. Those above the window go without moving the rows on screen. There is no limit to them: `rm -rf *` leaves a whole screen of them for 3 seconds. Sorting or filtering the rows again forgets them, whose places it does not tell.
- **The time of a change starts at the first frame that draws its panel** after it came, as that of a spinner, so that a tab that does not show lights what changed once it shows.
- **With `animations.changes`, on by default, the light fades**: it shows whole for a second, then fades over 2 seconds, a step every 40 ms, its colors laid over the panel's background less each step, as `theme::blend` lays a mark over a panel; the row of a file that went fades with it. Where the theme names its colors, which the terminal decides, as mc-classic, or has none, as terminal, nothing blends: the light leaves the row from left to right instead, and the row of a file that went is wiped away the same way. Without it, the light goes at once after 3 seconds.
- **The panel draws on every frame while it lights something** (`Panel::moves`), and `App::spin_due` asks for the frames it needs: one as the light goes, or each step of a fade.

## Consequences

- What another program does in a directory shows where it happened, and what a job of Noon Commander's own did shows too, as a copy that replaced files.
- The rows below one that went move twice: not when it goes, but 3 seconds later. A click aimed at them then may land a row off.
- A directory that keeps changing, read again about once a second, keeps lighting what changes in it.
- Lighting compares every entry of a listing with the one before, by name, at each listing of the same directory.
- While something fades, the panel is drawn 25 times a second, as while a spinner turns.
