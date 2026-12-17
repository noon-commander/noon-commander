//! A file's bytes as lines for the screen, and the cells of a line that show.

use std::ops::Range;

use noc_text::graphemes;
pub(crate) use noc_text::width;

/// The lines of `bytes`, as UTF-8: `\r\n` ends a line too, tabs go to the next stop, and
/// invalid bytes and what a terminal would act on become U+FFFD, which the screen shows as
/// [`Styles::hidden`](crate::Styles::hidden) ([`noc_text::file_text`]).
pub(crate) fn lines_of(bytes: &[u8]) -> Vec<String> {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let pieces = pieces(bytes, threads_for(bytes.len()));
    in_parallel(&pieces, |piece| lines_in(piece))
        .into_iter()
        .flatten()
        .collect()
}

/// The rows of all `lines`, as [`row_count`] counts them, on as many threads as they are worth.
pub(crate) fn rows_of_lines(lines: &[String], first: usize, rest: usize) -> usize {
    let bytes = lines.iter().map(String::len).sum();
    let threads = threads_for(bytes);
    let pieces: Vec<&[String]> = lines.chunks(lines.len().div_ceil(threads).max(1)).collect();
    let count = |piece: &&[String]| -> usize {
        piece.iter().map(|line| row_count(line, first, rest)).sum()
    };
    in_parallel(&pieces, count).into_iter().sum()
}

/// The fewest bytes worth a thread of their own.
const PIECE: usize = 1 << 20;

/// The threads to share the work on `bytes` bytes between: one for each [`PIECE`], at most one
/// for each processor.
pub(crate) fn threads_for(bytes: usize) -> usize {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    threads.min(bytes / PIECE).max(1)
}

/// `work` done on each of `pieces`, each on a thread of its own if there are more than one.
pub(crate) fn in_parallel<P: Sync, T: Send>(pieces: &[P], work: impl Fn(&P) -> T + Sync) -> Vec<T> {
    if pieces.len() < 2 {
        return pieces.iter().map(&work).collect();
    }
    std::thread::scope(|scope| {
        let threads: Vec<_> = pieces
            .iter()
            .map(|piece| scope.spawn(|| work(piece)))
            .collect();
        threads
            .into_iter()
            .map(|thread| {
                thread
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    })
}

/// `bytes` in about `count` pieces of whole lines, without the line feeds between them.
pub(crate) fn pieces(bytes: &[u8], count: usize) -> Vec<&[u8]> {
    let mut pieces = Vec::with_capacity(count);
    let mut rest = bytes;
    for left in (1..count).rev() {
        let at = rest.len() / (left + 1);
        let Some(feed) = rest[at..].iter().position(|&byte| byte == b'\n') else {
            break;
        };
        pieces.push(&rest[..at + feed]);
        rest = &rest[at + feed + 1..];
    }
    pieces.push(rest);
    pieces
}

fn lines_in(bytes: &[u8]) -> Vec<String> {
    bytes.split(|&byte| byte == b'\n').map(line_of).collect()
}

/// One line of [`lines_of`], in one pass: a line feed is never part of a bad UTF-8 sequence, so
/// the bytes split into lines before they are decoded.
fn line_of(bytes: &[u8]) -> String {
    noc_text::file_text(bytes.strip_suffix(b"\r").unwrap_or(bytes), &mut 0)
}

/// Where the rows of `line` start, in bytes, wrapped in a first row of at most `first` cells and
/// further rows of at most `rest`, broken anywhere, as mc wraps: at least one row, and at least
/// one character in each.
pub(crate) fn row_starts(line: &str, first: usize, rest: usize) -> Vec<usize> {
    if line.is_ascii() {
        return std::iter::once(0)
            .chain((first.max(1)..line.len()).step_by(rest.max(1)))
            .collect();
    }
    std::iter::once(0)
        .chain(breaks(line, first, rest))
        .collect()
}

/// As [`row_starts`], but break after a space where possible within each column.
pub(crate) fn column_starts(text: &str, first: usize, rest: usize) -> Vec<usize> {
    let mut starts = vec![0];
    if first > 0
        && let Some(head) = noc_text::chopped(text, first, Some(' ')).next()
        && head.len() < text.len()
    {
        let mut start = head.len();
        for part in noc_text::chopped(&text[start..], rest, Some(' ')) {
            starts.push(start);
            start += part.len();
        }
    }
    starts
}

/// Keep the scroll bar's count and the rows drawn on the same grapheme boundaries.
fn breaks(line: &str, first: usize, rest: usize) -> impl Iterator<Item = usize> {
    let (mut start, mut used, mut room) = (0, 0, first.max(1));
    graphemes(line).filter_map(move |(index, _, cells)| {
        if used + cells > room && index > start {
            (start, used, room) = (index, cells, rest.max(1));
            Some(index)
        } else {
            used += cells;
            None
        }
    })
}

/// The bytes of row `row` of `line`, whose rows start at `starts`; none past the last.
pub(crate) fn row_range(line: &str, starts: &[usize], row: usize) -> Range<usize> {
    let Some(&start) = starts.get(row) else {
        return line.len()..line.len();
    };
    let end = starts.get(row + 1).copied().unwrap_or(line.len());
    start..end
}

/// How many rows [`row_starts`] breaks `line` into, without keeping where.
pub(crate) fn row_count(line: &str, first: usize, rest: usize) -> usize {
    let (first, rest) = (first.max(1), rest.max(1));
    // No cell takes less than a byte, and lines of [`lines_of`] in ASCII take one a byte.
    if line.len() <= first {
        return 1;
    }
    if line.is_ascii() {
        return 1 + (line.len() - first).div_ceil(rest);
    }
    1 + breaks(line, first, rest).count()
}

/// Graphemes between the marks of [`Columns`].
const STRIDE: usize = 1024;

/// The cells of a line, counted once, with a mark every [`STRIDE`] graphemes: so that a line of
/// megabytes is not counted from its start again for each frame it shows in.
#[derive(Debug)]
pub(crate) struct Columns {
    /// The byte each mark is at and the cells before it, the first at the start of the line.
    marks: Vec<(usize, usize)>,
    width: usize,
}

impl Columns {
    pub(crate) fn of(line: &str) -> Self {
        let mut marks = Vec::with_capacity(line.len() / STRIDE + 1);
        let mut cells = 0;
        for (count, (byte, _, size)) in graphemes(line).enumerate() {
            if count % STRIDE == 0 {
                marks.push((byte, cells));
            }
            cells += size;
        }
        if marks.is_empty() {
            marks.push((0, 0));
        }
        Self {
            marks,
            width: cells,
        }
    }

    /// The cells of the line, as [`width`] counts them.
    pub(crate) fn width(&self) -> usize {
        self.width
    }

    /// The last mark no further than cell `cell`: its byte, and the cells before it. [`cut`]
    /// from there, `cell` less those cells in, gives what it gives from the start.
    pub(crate) fn before(&self, cell: usize) -> (usize, usize) {
        let after = self.marks.partition_point(|&(_, cells)| cells <= cell);
        self.marks
            .get(after.saturating_sub(1))
            .copied()
            .unwrap_or((0, 0))
    }
}

/// The cells `skip` … `skip + width` of `line`: as many spaces as the cells of a wide grapheme
/// cut in two that show, then the bytes of the graphemes that show whole.
pub(crate) fn cut(line: &str, skip: usize, width: usize) -> (usize, Range<usize>) {
    let (mut column, mut used, mut spaces) = (0, 0, 0);
    let (mut start, mut end) = (None, line.len());
    for (index, _, cells) in graphemes(line) {
        let first = column;
        column += cells;
        if column <= skip {
            continue;
        }
        let shown = if first < skip { column - skip } else { cells };
        if used + shown > width {
            end = index;
            break;
        }
        if shown < cells {
            spaces = shown;
        } else {
            start.get_or_insert(index);
        }
        used += shown;
    }
    let start = start.unwrap_or(end);
    (spaces, start..end.max(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(line: &str, width: usize) -> Vec<&str> {
        rows_in(line, width, width)
    }

    fn rows_in(line: &str, first: usize, rest: usize) -> Vec<&str> {
        let starts = row_starts(line, first, rest);
        (0..starts.len())
            .map(|row| &line[row_range(line, &starts, row)])
            .collect()
    }

    /// What [`cut`] shows of `line`.
    fn cut_text(line: &str, skip: usize, width: usize) -> String {
        let (spaces, range) = cut(line, skip, width);
        " ".repeat(spaces) + &line[range]
    }

    #[test]
    fn makes_lines_safe_and_expands_tabs() {
        let lines = lines_of(b"a\tb\r\nwide\xe6\x96\x87\tx\n\x1b[2Jbad \xff\n\n");
        assert_eq!(
            lines,
            ["a       b", "wide文  x", "\u{fffd}[2Jbad \u{fffd}", ""],
            "one line per newline, the last ending none"
        );
        assert_eq!(lines_of(b""), [""]);
    }

    #[test]
    fn wraps_and_cuts_by_cells() {
        assert_eq!(rows("abcdefg", 3), ["abc", "def", "g"]);
        for (line, first, rest) in [
            ("abcdefg", 3, 3),
            ("", 3, 3),
            ("文文文", 5, 5),
            ("文", 1, 1),
            ("a\u{301}bc", 1, 1),
            ("a❤️bc", 2, 2),
            ("👩‍💻x", 1, 1),
            ("aｶﾞbc", 2, 3),
            ("abcdefg", 3, 2),
            ("abcdefgh", 4, 3),
            ("文文文文", 4, 3),
            ("文文", 2, 1),
            ("", 3, 2),
        ] {
            assert_eq!(
                row_count(line, first, rest),
                rows_in(line, first, rest).len(),
                "{line:?} in {first} then {rest}"
            );
        }
        assert_eq!(rows("", 3), [""]);
        assert_eq!(rows("a❤️bc", 2), ["a", "❤️", "bc"]);
        assert_eq!(rows("👩‍💻x", 1), ["👩‍💻", "x"]);
        assert_eq!(rows("文文文", 5), ["文文", "文"]);
        assert_eq!(
            rows("文", 1),
            ["文"],
            "a character wider than a row gets one"
        );
        assert_eq!(cut_text("abcdef", 2, 3), "cde");
        assert_eq!(
            cut_text("文文文", 1, 4),
            " 文",
            "a cut half is a space, and what does not fit is left out"
        );
        assert_eq!(cut("文文文", 1, 4), (1, 3..6));
        assert_eq!(cut_text("ab", 5, 3), "");
        assert_eq!(cut("文b", 1, 1), (1, 3..3), "a half and no more");
    }

    #[test]
    fn rows_after_the_first_take_their_own_width() {
        assert_eq!(rows_in("abcdefgh", 4, 3), ["abcd", "efg", "h"]);
        assert_eq!(rows_in("abcd", 4, 3), ["abcd"], "a full first row only");
        assert_eq!(
            rows_in("文文文", 4, 3),
            ["文文", "文"],
            "a wide character goes on to the next row whole"
        );
        assert_eq!(
            rows_in("文文", 2, 1),
            ["文", "文"],
            "a character wider than a row gets one"
        );
    }

    #[test]
    fn counts_cells_as_cut_does() {
        assert_eq!(width("a文\u{301}b"), 4);
        assert_eq!(width("a❤️b"), 4);
        assert_eq!(cut_text("a❤️b", 0, 2), "a");
        assert_eq!(cut_text("a❤️b", 2, 2), " b");
        assert_eq!(width(""), 0);
        assert_eq!(Columns::of("").width(), 0);
        assert_eq!(Columns::of("\u{301}").width(), 0, "nothing shows");
    }

    #[test]
    fn a_long_line_cuts_from_its_marks_as_from_its_start() {
        let mut line = String::new();
        for n in 0..3 * STRIDE {
            // A wide character at each mark, which a cut can halve.
            line.push(match n % 8 {
                0 => '文',
                3 => '\u{301}',
                _ => 'a',
            });
        }
        let columns = Columns::of(&line);
        assert_eq!(columns.width(), width(&line));
        assert_eq!(columns.marks.len(), 3);
        for skip in 0..columns.width() + 3 {
            let (byte, before) = columns.before(skip);
            assert!(before <= skip && line.is_char_boundary(byte));
            assert_eq!(
                cut_text(&line[byte..], skip - before, 20),
                cut_text(&line, skip, 20),
                "from cell {skip}"
            );
        }
    }

    #[test]
    fn shares_long_text_between_threads_as_one_would_read_it() {
        let mut bytes = Vec::new();
        let mut n = 0_u32;
        while bytes.len() < 3 * PIECE {
            n += 1;
            bytes.extend_from_slice(match n % 4 {
                0 => b"\t\xe6\x96\x87x\xff\r\n",
                1 => b"\n",
                2 => b"a\x1bb\xe6\x96",
                _ => b"\x87 line\n",
            });
        }
        let one = lines_in(&bytes[..bytes.len() - 1]);
        assert_eq!(lines_of(&bytes), one);
        assert_eq!(
            pieces(b"ab\ncd\nef", 3),
            [b"ab", b"cd", b"ef"],
            "split at the line feed after a third"
        );
        assert_eq!(pieces(b"abc", 3), [b"abc"], "no line feed to split at");
        for (first, rest) in [(10, 8), (3, 1)] {
            let rows: usize = one.iter().map(|line| row_count(line, first, rest)).sum();
            assert_eq!(rows_of_lines(&one, first, rest), rows);
        }
    }
}
