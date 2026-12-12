//! What changed in the directory a panel shows, as it read it again (ADR 0171): the rows of the
//! files that came or changed light for a while, and the rows of those that went stay where they
//! were, on a light of their own, which the cursor, the mouse, and the commands pass by. Those
//! rows stand among the rows on screen, which the window scrolls over as lines.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use noc_vfs::DirEntry;
use ratatui::style::{Color, Style};

use crate::tui::theme;

/// With `animations.changes`, how long what changed shows whole before it fades.
pub(crate) const HOLD: Duration = Duration::from_secs(1);
/// How long it fades.
pub(crate) const FADE: Duration = Duration::from_secs(2);
/// How long it shows, as long without animations.
pub(crate) const LIT: Duration = HOLD.saturating_add(FADE);
/// How often what fades is drawn again.
pub(crate) const FADE_STEP: Duration = Duration::from_millis(40);

/// How the file of a row changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    Added,
    Changed,
}

/// A change, and since when it shows: from the first frame that drew its panel after it came,
/// as a tab that does not show sees nothing yet.
#[derive(Debug, Clone, Copy)]
struct Lit {
    change: Change,
    since: Option<Instant>,
}

/// The row of a file that went, in front of the row `at`, or after the last.
#[derive(Debug, Clone)]
pub(crate) struct Gone {
    pub(crate) entry: DirEntry,
    at: usize,
    since: Option<Instant>,
}

impl Gone {
    /// How much of its light it keeps at `at`, as [`left`] says.
    pub(crate) fn left(&self, at: Instant, fades: bool) -> u16 {
        left(self.since, at, fades)
    }
}

/// What is on a line among the rows on screen.
#[derive(Debug, Clone, Copy)]
pub(crate) enum OnLine<'a> {
    /// The row of this index, or past the last one.
    Row(usize),
    Gone(&'a Gone),
}

/// What changed in the directory shown since the listings before, while it shows.
#[derive(Debug, Default)]
pub(crate) struct Changes {
    /// The rows of the files that came or changed, by name.
    rows: HashMap<Vec<u8>, Lit>,
    /// The rows of the files that went, in order.
    gone: Vec<Gone>,
}

impl Changes {
    /// Takes the listing of the directory again: `before`, each entry shown before with its
    /// row, in order; `after`, each entry shown now by its name, with its row; `rows`, the rows
    /// now. An entry that went stays in front of the row of the next one before it that is still
    /// there, or after the last row; the rows of those that went before do as well, unless their
    /// names came back. The changes that still show keep their time.
    pub(crate) fn read_again(
        &mut self,
        before: &[(usize, &DirEntry)],
        after: &HashMap<&[u8], (usize, &DirEntry)>,
        rows: usize,
    ) {
        let was: HashMap<&[u8], &DirEntry> = before
            .iter()
            .map(|&(_, entry)| (entry.name.as_slice(), entry))
            .collect();
        let mut lit = HashMap::new();
        for (&name, &(_, entry)) in after {
            let change = match was.get(name) {
                None => Some(Change::Added),
                Some(old) if !looks_the_same(old, entry) => Some(Change::Changed),
                Some(_) => None,
            };
            let kept = self.rows.get(name).copied();
            if let Some(lit_row) = change
                .map(|change| Lit {
                    change,
                    since: None,
                })
                .or(kept)
            {
                lit.insert(name.to_vec(), lit_row);
            }
        }
        // The lines before, in order: the rows, and those of the files that went before.
        let mut earlier = std::mem::take(&mut self.gone).into_iter().peekable();
        let mut lines: Vec<Result<&DirEntry, Gone>> = Vec::new();
        for &(row, entry) in before {
            while let Some(gone) = earlier.next_if(|gone| gone.at <= row) {
                lines.push(Err(gone));
            }
            lines.push(Ok(entry));
        }
        lines.extend(earlier.map(Err));
        let mut waiting = Vec::new();
        let mut placed = Vec::new();
        for line in lines {
            let name = match &line {
                Ok(entry) => entry.name.as_slice(),
                Err(gone) => gone.entry.name.as_slice(),
            };
            match after.get(name) {
                Some(&(at, _)) => placed.extend(waiting.drain(..).map(|gone| Gone { at, ..gone })),
                None => waiting.push(match line {
                    Ok(entry) => Gone {
                        entry: entry.clone(),
                        at: rows,
                        since: None,
                    },
                    Err(gone) => gone,
                }),
            }
        }
        placed.extend(waiting.into_iter().map(|gone| Gone { at: rows, ..gone }));
        // Stable: those in front of one row keep their order.
        placed.sort_by_key(|gone| gone.at);
        self.rows = lit;
        self.gone = placed;
    }

    /// Whether nothing shows.
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.gone.is_empty()
    }

    /// Forgets the rows of the files that went, whose places the rows sorted or filtered again
    /// no longer tell.
    pub(crate) fn forget_gone(&mut self) {
        self.gone.clear();
    }

    /// Starts at `at` what no frame drew before, and forgets what is over by then: how many of
    /// the rows of what went were on lines above `top`.
    pub(crate) fn drawn(&mut self, at: Instant, top: usize) -> usize {
        let start = |since: &mut Option<Instant>| *since.get_or_insert(at) + LIT > at;
        self.rows.retain(|_, lit| start(&mut lit.since));
        let (mut line, mut above) = (0, 0);
        self.gone.retain_mut(|gone| {
            let keep = start(&mut gone.since);
            above += usize::from(!keep && gone.at + line < top);
            line += 1;
            keep
        });
        above
    }

    /// How the row of `name` changed, and how much of its light it keeps at `at`, as [`left`]
    /// says.
    pub(crate) fn lit(&self, name: &[u8], at: Instant, fades: bool) -> Option<(Change, u16)> {
        let lit = self.rows.get(name)?;
        Some((lit.change, left(lit.since, at, fades)))
    }

    /// When the next frame that drew the changes at `drawn` must come for them to show as they
    /// should: each frame of a fade, or the end of what shows; none for those no frame drew.
    pub(crate) fn due(&self, drawn: Instant, fades: bool) -> Option<Instant> {
        let rows = self.rows.values().map(|lit| lit.since);
        let gone = self.gone.iter().map(|gone| gone.since);
        rows.chain(gone)
            .flatten()
            .filter_map(|since| {
                let (hold, end) = (since + HOLD, since + LIT);
                if drawn >= end {
                    None
                } else if !fades {
                    Some(end)
                } else if drawn < hold {
                    Some(hold)
                } else {
                    Some((drawn + FADE_STEP).min(end))
                }
            })
            .min()
    }

    /// The lines of `rows` with the rows of the files that went among them.
    pub(crate) fn lines(&self, rows: usize) -> usize {
        rows + self.gone.len()
    }

    /// The line of `row`.
    pub(crate) fn line_of(&self, row: usize) -> usize {
        row + self.gone.partition_point(|gone| gone.at <= row)
    }

    /// What is on `line`. The row of a file that went is on the line of its row after those
    /// before it, so their lines rise with them: a binary search finds how many are above.
    pub(crate) fn at_line(&self, line: usize) -> OnLine<'_> {
        let (mut above, mut end) = (0, self.gone.len());
        while above < end {
            let middle = above + (end - above) / 2;
            if self.gone[middle].at + middle < line {
                above = middle + 1;
            } else {
                end = middle;
            }
        }
        match self.gone.get(above) {
            Some(gone) if gone.at + above == line => OnLine::Gone(gone),
            _ => OnLine::Row(line - above),
        }
    }

    /// The row of `rows` on `line`, or else the one after it, or before it if `up`, or the
    /// last: the one that a cursor moving that way comes to past the rows of what went.
    pub(crate) fn row_near(&self, line: usize, rows: usize, up: bool) -> usize {
        let row = match self.at_line(line) {
            OnLine::Row(row) => row,
            // Those in front of row `at` follow row `at - 1`.
            OnLine::Gone(gone) if up => gone.at.saturating_sub(1),
            OnLine::Gone(gone) => gone.at,
        };
        row.min(rows.saturating_sub(1))
    }
}

/// How much of its light a change that shows `since` keeps at `at`, in per mille: all of it
/// until it fades, with `fades`, after [`HOLD`]; none once [`LIT`] is over. One no frame drew
/// keeps all.
fn left(since: Option<Instant>, at: Instant, fades: bool) -> u16 {
    let Some(since) = since else {
        return 1000;
    };
    let shown = at.saturating_duration_since(since);
    if shown >= LIT {
        return 0;
    }
    if !fades || shown < HOLD {
        return 1000;
    }
    let rest = LIT.saturating_sub(shown).as_millis();
    u16::try_from(rest * 1000 / FADE.as_millis()).unwrap_or(1000)
}

/// What shows of `style`, which keeps `left` per mille of its light, over `under`, on a row
/// `width` cells wide: each of its colors laid at that much over the color of `under` in its
/// place, the text's over the text's and the background over the background, from the first
/// cell; or, where the theme names its colors, which the terminal decides and so do not blend,
/// or has none, the style itself, from the cell that the light has left the row up to, as it
/// leaves it from left to right.
pub(crate) fn fade(style: Style, under: Style, left: u16, width: u16) -> (Style, u16) {
    if left >= 1000 {
        return (style, 0);
    }
    let toward = |color: Option<Color>, under: Option<Color>| match (color, under) {
        (None, _) => Some(None),
        (Some(color), Some(under)) => theme::blend(color, under, (1000, left)).map(Some),
        (Some(_), None) => None,
    };
    match (toward(style.fg, under.fg), toward(style.bg, under.bg)) {
        (Some(fg), Some(bg)) if style.fg.is_some() || style.bg.is_some() => {
            (Style { fg, bg, ..style }, 0)
        }
        _ => {
            let gone = u32::from(width) * u32::from(1000 - left) / 1000;
            (style, u16::try_from(gone).unwrap_or(width))
        }
    }
}

/// Whether a panel shows `old` and `new` alike: their kind, size, time to the second,
/// permissions, owner and group, and where a symlink goes.
fn looks_the_same(old: &DirEntry, new: &DirEntry) -> bool {
    let second = |entry: &DirEntry| {
        let modified = entry.metadata.modified?;
        Timestamp::try_from(modified).ok().map(Timestamp::as_second)
    };
    let (was, is) = (&old.metadata, &new.metadata);
    (was.kind, was.size, was.permissions, was.uid, was.gid)
        == (is.kind, is.size, is.permissions, is.uid, is.gid)
        && second(old) == second(new)
        && (&old.target_kind, &old.link_target) == (&new.target_kind, &new.link_target)
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use noc_vfs::{FileKind, Metadata};

    use super::*;

    fn file(name: &str, size: u64) -> DirEntry {
        DirEntry {
            name: name.as_bytes().to_vec(),
            metadata: Metadata {
                kind: FileKind::File,
                size: Some(size),
                permissions: Some(0o644),
                modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
                uid: Some(501),
                gid: Some(20),
                inode: None,
            },
            target_kind: None,
            link_target: None,
        }
    }

    /// Changes with the rows of files that went in front of the rows `at`, by name.
    fn gone(at: &[(&str, usize)]) -> Changes {
        let gone = at.iter().map(|&(name, at)| Gone {
            entry: file(name, 0),
            at,
            since: None,
        });
        Changes {
            rows: HashMap::new(),
            gone: gone.collect(),
        }
    }

    /// What is on each line of `lines`: a row by its index, or `-` and the name of what went.
    fn shown(changes: &Changes, lines: usize) -> Vec<String> {
        (0..lines)
            .map(|line| match changes.at_line(line) {
                OnLine::Row(row) => row.to_string(),
                OnLine::Gone(gone) => format!("-{}", gone.entry.display_name()),
            })
            .collect()
    }

    #[test]
    fn the_rows_of_files_that_went_stand_in_front_of_theirs_as_lines() {
        let changes = gone(&[("a", 1), ("b", 1), ("c", 3), ("d", 4)]);
        let lines = changes.lines(4);
        assert_eq!(lines, 8);
        assert_eq!(
            shown(&changes, lines),
            ["0", "-a", "-b", "1", "2", "-c", "3", "-d"]
        );
        let rows: Vec<usize> = (0..4).map(|row| changes.line_of(row)).collect();
        assert_eq!(rows, [0, 3, 4, 6]);
        let near: Vec<usize> = (0..lines)
            .map(|line| changes.row_near(line, 4, false))
            .collect();
        assert_eq!(near, [0, 1, 1, 1, 2, 3, 3, 3], "the next row, or the last");
        let up: Vec<usize> = (0..lines)
            .map(|line| changes.row_near(line, 4, true))
            .collect();
        assert_eq!(up, [0, 0, 0, 1, 2, 2, 3, 3], "the row before");
        assert!(matches!(changes.at_line(8), OnLine::Row(4)), "past the end");
    }

    #[test]
    fn a_listing_again_keeps_what_went_in_front_of_the_next_row_still_there() {
        let before = [file("a", 1), file("b", 2), file("c", 3), file("d", 4)];
        let before: Vec<(usize, &DirEntry)> = before.iter().enumerate().collect();
        let now = [file("b", 2), file("bb", 5), file("d", 4)];
        let after = now
            .iter()
            .enumerate()
            .map(|(row, entry)| (entry.name.as_slice(), (row, entry)))
            .collect();
        let mut changes = Changes::default();
        changes.read_again(&before, &after, 3);
        assert_eq!(shown(&changes, 5), ["-a", "0", "1", "-c", "2"]);
        let at = Instant::now();
        assert_eq!(changes.lit(b"bb", at, false), Some((Change::Added, 1000)));
        assert_eq!(changes.lit(b"b", at, false), None);

        // Read again before they go: those still there move with the rows, one whose name came
        // back goes, and what goes now joins them.
        changes.drawn(at, 0);
        let before: Vec<(usize, &DirEntry)> = now.iter().enumerate().collect();
        let again = [file("c", 9), file("d", 4)];
        let after = again
            .iter()
            .enumerate()
            .map(|(row, entry)| (entry.name.as_slice(), (row, entry)))
            .collect();
        changes.read_again(&before, &after, 2);
        assert_eq!(shown(&changes, 5), ["-a", "-b", "-bb", "0", "1"]);
        assert_eq!(changes.lit(b"c", at, false), Some((Change::Added, 1000)));
        let OnLine::Gone(a) = changes.at_line(0) else {
            panic!("expected what went");
        };
        assert_eq!(a.since, Some(at), "keeps its time");
    }

    #[test]
    fn a_file_changed_in_what_a_panel_shows_of_it_lights() {
        let changed = |change: &dyn Fn(&mut DirEntry)| {
            let mut new = file("f", 1);
            change(&mut new);
            !looks_the_same(&file("f", 1), &new)
        };
        assert!(changed(&|entry| entry.metadata.size = Some(2)));
        assert!(changed(&|entry| entry.metadata.permissions = Some(0o755)));
        assert!(changed(&|entry| entry.metadata.uid = Some(0)));
        assert!(changed(&|entry| entry.link_target = Some(b"/x".to_vec())));
        let later = |seconds: f64| -> Option<SystemTime> {
            Some(UNIX_EPOCH + Duration::from_secs_f64(1_700_000_000.0 + seconds))
        };
        assert!(changed(&|entry| entry.metadata.modified = later(1.0)));
        assert!(
            !changed(&|entry| entry.metadata.modified = later(0.5)),
            "within its second"
        );
        assert!(
            !changed(&|entry| entry.metadata.inode = Some((1, 2))),
            "not shown"
        );
    }

    #[test]
    fn a_change_shows_whole_then_fades_or_goes_at_once() {
        let since = Instant::now();
        let left = |after: Duration, fades| left(Some(since), since + after, fades);
        assert_eq!(left(Duration::ZERO, true), 1000);
        assert_eq!(left(HOLD, true), 1000);
        assert_eq!(left(HOLD + FADE / 2, true), 500);
        assert_eq!(left(HOLD + FADE / 2, false), 1000);
        assert_eq!(left(LIT, true), 0);
        assert_eq!(left(LIT, false), 0);
        assert_eq!(super::left(None, since, true), 1000, "not drawn yet");
    }

    #[test]
    fn the_next_frame_comes_at_each_step_of_a_fade_or_as_it_goes() {
        let since = Instant::now();
        let mut changes = gone(&[("a", 0)]);
        assert_eq!(changes.due(since, true), None, "not drawn yet");
        changes.drawn(since, 0);
        assert_eq!(changes.due(since, false), Some(since + LIT));
        assert_eq!(changes.due(since, true), Some(since + HOLD));
        let fading = since + HOLD;
        assert_eq!(changes.due(fading, true), Some(fading + FADE_STEP));
        let last = since + LIT.saturating_sub(FADE_STEP / 2);
        assert_eq!(changes.due(last, true), Some(since + LIT));
        assert_eq!(changes.drawn(since + LIT, 1), 1, "above the top");
        assert!(changes.is_empty(), "over");
    }

    #[test]
    fn a_fade_blends_the_colors_it_can_and_else_leaves_the_row_from_the_left() {
        let panel = Style::new().bg(Color::Rgb(0, 0, 0));
        let lit = Style::new().bg(Color::Rgb(200, 100, 0));
        assert_eq!(fade(lit, panel, 1000, 40), (lit, 0));
        let (half, from) = fade(lit, panel, 500, 40);
        assert_eq!((half.bg, from), (Some(Color::Rgb(100, 50, 0)), 0));
        let gone = Style::new().fg(Color::Rgb(200, 0, 0)).crossed_out();
        let into = Style::new().fg(Color::Rgb(0, 0, 0));
        let (half, _) = fade(gone, into, 500, 40);
        assert_eq!(half, Style::new().fg(Color::Rgb(100, 0, 0)).crossed_out());
        // The text toward the cursor's text, the background toward its background.
        let cursor = Style::new()
            .fg(Color::Rgb(0, 0, 0))
            .bg(Color::Rgb(0, 0, 200));
        let lit = Style::new()
            .fg(Color::Rgb(200, 200, 200))
            .bg(Color::Rgb(0, 200, 0));
        let half = Style::new()
            .fg(Color::Rgb(100, 100, 100))
            .bg(Color::Rgb(0, 100, 100));
        assert_eq!(fade(lit, cursor, 500, 40), (half, 0));

        // Named colors, or none: the style as it is, from where the light has left the row.
        let named = Style::new().bg(Color::Green);
        assert_eq!(fade(named, panel, 250, 40), (named, 30));
        let named_panel = Style::new().bg(Color::Blue);
        let lit = Style::new().bg(Color::Rgb(200, 100, 0));
        assert_eq!(fade(lit, named_panel, 500, 40), (lit, 20));
        let plain = Style::new().underlined();
        assert_eq!(fade(plain, Style::new(), 500, 40), (plain, 20));
    }
}
