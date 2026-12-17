//! Unified lines and hunks, and original names in place of temporary copies.

use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;

use tokio_util::sync::CancellationToken;

/// The two arguments of `diff` or their directory prefixes, and what to show instead.
#[derive(Debug)]
pub struct CopyNames {
    pub printed: [PathBuf; 2],
    pub shown: [String; 2],
}

impl CopyNames {
    /// One hunk comparing the stored paths of two symlinks. The caller escapes the four
    /// fields to one line each and supplies the heading in the language of the viewer.
    pub fn link_diff(
        [left, right]: &[String; 2],
        [old, new]: &[String; 2],
        heading: &str,
    ) -> Vec<u8> {
        format!("--- {left}\n+++ {right}\n@@ -1 +1 @@ {heading}\n-{old}\n+{new}\n").into_bytes()
    }

    /// Name the originals once, before the first layout. A file may itself contain a diff,
    /// including the very same paths as the headers.
    pub fn original(&self, unified: &[u8], cancel: &CancellationToken) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(unified.len());
        for (kind, line) in classified(unified) {
            if cancel.is_cancelled() {
                return None;
            }
            match kind {
                Kind::Header => {
                    // A short file name (even "2") can also occur in the other header's date.
                    let side = usize::from(line.starts_with(b"+++ "));
                    let prefix = self.printed[side].as_os_str().as_bytes();
                    let start = 4 + usize::from(line.get(4) == Some(&b'"'));
                    if !prefix.is_empty() && line[start..].starts_with(prefix) {
                        out.extend_from_slice(&line[..start]);
                        out.extend_from_slice(self.shown[side].as_bytes());
                        out.extend_from_slice(&line[start + prefix.len()..]);
                    } else {
                        out.extend_from_slice(line);
                    }
                }
                Kind::Other => self.write(&mut out, line),
                _ => out.extend_from_slice(line),
            }
        }
        Some(out)
    }

    /// Replace the same prefixes in a message from stderr, even if `diff` printed no output.
    pub fn diagnostic(&self, text: &mut String) {
        let mut out = Vec::new();
        self.write(&mut out, text.as_bytes());
        *text = String::from_utf8_lossy(&out).into_owned();
    }

    /// Match each prefix at most once, at the beginning of a path. A message may name both
    /// sides, in either order and in any language. `/` can be a prefix of the longer one.
    fn write(&self, out: &mut Vec<u8>, line: &[u8]) {
        let mut prefixes = self.printed.each_ref().map(|p| p.as_os_str().as_bytes());
        let mut start = 0;
        for at in 0..line.len() {
            if at < start
                || at > 0
                    && !matches!(line[at - 1], b' ' | b'\t' | b'"' | b'\'')
                    && !line[..at].ends_with("‘".as_bytes())
            {
                continue;
            }
            let Some(side) = (0..2)
                .filter(|&i| !prefixes[i].is_empty() && line[at..].starts_with(prefixes[i]))
                .max_by_key(|&i| prefixes[i].len())
            else {
                continue;
            };
            out.extend_from_slice(&line[start..at]);
            out.extend_from_slice(self.shown[side].as_bytes());
            start = at + prefixes[side].len();
            prefixes[side] = &[];
        }
        out.extend_from_slice(&line[start..]);
    }
}

/// What a line of what `diff` printed is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Outside the hunks: what `diff` says of files, such as `Only in a: x`, in its language.
    Other,
    Header,
    Hunk,
    /// In a hunk, in both files, with its number in the old one and in the new.
    Context(u64, u64),
    /// Taken out, with its number in the old file.
    Removed(u64),
    /// Put in, with its number in the new file.
    Added(u64),
    /// `\ No newline at end of file`, of the line before.
    NoNewline,
}

impl Kind {
    fn in_hunk(self) -> bool {
        matches!(
            self,
            Self::Context(..) | Self::Removed(_) | Self::Added(_) | Self::NoNewline
        )
    }
}

/// A line of what `diff` printed, without its line feed, and what it is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Line<'a> {
    pub(crate) raw: &'a [u8],
    pub(crate) kind: Kind,
}

/// Where a hunk is in each file: the number of its next line in the old one and in the new, and
/// how many lines of each are left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Hunk {
    old: u64,
    new: u64,
    old_left: u64,
    new_left: u64,
}

/// Keep the signs and omitted counts as printed. A function name after `@@` need not be UTF-8.
pub(crate) fn hunk_parts(line: &[u8]) -> Option<([&str; 2], &[u8])> {
    let rest = line.strip_prefix(b"@@ ")?;
    let end = rest.windows(3).position(|bytes| bytes == b" @@")?;
    let (old, new) = std::str::from_utf8(&rest[..end]).ok()?.split_once(' ')?;
    Some(([old, new], &rest[end + 3..]))
}

/// The hunk that `line` starts where it is `@@ -a,b +c,d @@`: `b` lines from line `a` of the old
/// file, and `d` from line `c` of the new; a count left out is 1.
fn hunk_start(line: &[u8]) -> Option<Hunk> {
    let ([old, new], _) = hunk_parts(line)?;
    let range = |text: &str| -> Option<(u64, u64)> {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let (old, old_left) = range(old.strip_prefix('-')?)?;
    let (new, new_left) = range(new.strip_prefix('+')?)?;
    Some(Hunk {
        old,
        new,
        old_left,
        new_left,
    })
}

impl Hunk {
    /// The number of the next line of the old file, which it takes.
    fn take_old(&mut self) -> u64 {
        let number = self.old;
        (self.old, self.old_left) = (number.saturating_add(1), self.old_left - 1);
        number
    }

    /// The number of the next line of the new file, which it takes.
    fn take_new(&mut self) -> u64 {
        let number = self.new;
        (self.new, self.new_left) = (number.saturating_add(1), self.new_left - 1);
        number
    }
}

/// Each line as printed, including its line feed. A hunk ends after as many lines as its `@@`
/// counts, so that a line taken out that starts with `--` is no header.
fn classified(unified: &[u8]) -> impl Iterator<Item = (Kind, &[u8])> {
    let mut hunk = Hunk::default();
    let mut in_hunk = false;
    let lines = unified.split_inclusive(|&byte| byte == b'\n');
    lines.map(move |line| {
        let raw = line.strip_suffix(b"\n").unwrap_or(line);
        let kind = match raw.first() {
            Some(b' ') | None if hunk.old_left > 0 && hunk.new_left > 0 => {
                Kind::Context(hunk.take_old(), hunk.take_new())
            }
            Some(b'-') if hunk.old_left > 0 => Kind::Removed(hunk.take_old()),
            Some(b'+') if hunk.new_left > 0 => Kind::Added(hunk.take_new()),
            Some(b'\\') if in_hunk => Kind::NoNewline,
            _ => {
                let start = hunk_start(raw);
                hunk = start.unwrap_or_default();
                if start.is_some() {
                    Kind::Hunk
                } else if raw.starts_with(b"--- ") || raw.starts_with(b"+++ ") {
                    Kind::Header
                } else {
                    Kind::Other
                }
            }
        };
        in_hunk = kind.in_hunk();
        (kind, line)
    })
}

/// The lines of `unified`, the largest number in a hunk, and the index of each printed line
/// in the parsed text. A hidden command shares the index of the header that follows it.
/// A carriage return at the end of a line goes, as the viewer drops it, but from a line taken
/// out or put in, where it may be what changed. The command line `diff -r` repeats before the
/// `---` of each pair goes, as `---` and `+++` name the pair too.
pub(crate) fn read(unified: &[u8]) -> (Vec<Line<'_>>, u64, Vec<usize>) {
    let mut lines: Vec<Line<'_>> = Vec::new();
    let mut largest = 0;
    let mut starts = Vec::new();
    for (kind, line) in classified(unified) {
        let raw = line.strip_suffix(b"\n").unwrap_or(line);
        largest = match kind {
            Kind::Context(old, new) => largest.max(old).max(new),
            Kind::Removed(number) | Kind::Added(number) => largest.max(number),
            _ => largest,
        };
        let raw = match kind {
            Kind::Removed(_) | Kind::Added(_) => raw,
            _ => raw.strip_suffix(b"\r").unwrap_or(raw),
        };
        if kind == Kind::Header
            && raw.starts_with(b"--- ")
            && lines
                .last()
                .is_some_and(|last| last.kind == Kind::Other && last.raw.starts_with(b"diff "))
        {
            lines.pop();
        }
        starts.push(lines.len());
        lines.push(Line { raw, kind });
    }
    (lines, largest, starts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_numeric_file_name_does_not_replace_the_start_of_the_other_timestamp() {
        let names = CopyNames {
            printed: ["2".into(), "sub/2".into()],
            shown: ["old/2".into(), "old/sub/2".into()],
        };
        let printed = b"--- 2\t2026-01-02\n+++ sub/2\t2026-01-03\n@@ -1 +1 @@\n-2\n+sub/2\n";
        assert_eq!(
            names.original(printed, &CancellationToken::new()).unwrap(),
            b"--- old/2\t2026-01-02\n+++ old/sub/2\t2026-01-03\n@@ -1 +1 @@\n-2\n+sub/2\n"
        );
    }

    #[test]
    fn copies_show_their_original_names_but_the_same_paths_in_a_file_stay_as_written() {
        let names = CopyNames {
            printed: ["diff-1-2-web/".into(), "diff-1-3-db/".into()],
            shown: ["web:".into(), "db:".into()],
        };
        let printed = b"--- \"diff-1-2-web/src/a b\"\tdate\n+++ diff-1-3-db/src/b\tdate\n\
            @@ -1,2 +1,2 @@\n --- diff-1-2-web/src/a\n--- diff-1-2-web/src/a\r\n\
            +++ diff-1-3-db/src/b\nOnly in diff-1-3-db/src: x\n\
            Binary files diff-1-2-web/src/x and diff-1-3-db/src/x differ\n\
            Only in diff-1-2-web/src/diff-1-2-web/y: \xff";
        let expected = b"--- \"web:src/a b\"\tdate\n+++ db:src/b\tdate\n\
            @@ -1,2 +1,2 @@\n --- diff-1-2-web/src/a\n--- diff-1-2-web/src/a\r\n\
            +++ diff-1-3-db/src/b\nOnly in db:src: x\n\
            Binary files web:src/x and db:src/x differ\nOnly in web:src/diff-1-2-web/y: \xff";
        let cancel = CancellationToken::new();
        assert_eq!(names.original(printed, &cancel).unwrap(), expected);
        cancel.cancel();
        assert_eq!(names.original(printed, &cancel), None);
    }

    #[test]
    fn a_local_directory_and_a_copy_show_by_name_in_messages_in_any_language() {
        let names = CopyNames {
            printed: ["/".into(), "/run/noc/diff-1-2-web/".into()],
            shown: [String::new(), "web:".into()],
        };
        let mut message = "Только в /run/noc/diff-1-2-web/src: a".to_owned();
        names.diagnostic(&mut message);
        assert_eq!(message, "Только в web:src: a");
        let mut message = "diff: '/a b' and '/run/noc/diff-1-2-web/a b'".to_owned();
        names.diagnostic(&mut message);
        assert_eq!(message, "diff: 'a b' and 'web:a b'");
    }

    #[test]
    fn a_hunk_ends_where_its_counts_say_so_that_a_line_like_a_header_stays_in_it() {
        let unified = "\
--- a\n+++ b\n@@ -1,2 +1 @@\n---x\n-\\y\n\\ No newline at end of file\n+++z\n";
        let (lines, largest, _) = read(unified.as_bytes());
        let kinds: Vec<_> = lines.iter().map(|line| line.kind).collect();
        assert_eq!(
            kinds,
            [
                Kind::Header,
                Kind::Header,
                Kind::Hunk,
                Kind::Removed(1),
                Kind::Removed(2),
                Kind::NoNewline,
                Kind::Added(1),
            ]
        );
        assert_eq!(largest, 2);
        let after = read(b"@@ -0,0 +1 @@\n+a\n+b\n\\ x\n").0;
        assert_eq!(after[2].kind, Kind::Other, "past its counts");
        assert_eq!(after[3].kind, Kind::Other);
        assert_eq!(
            read(b"@@ -1 +1 @@ f()\n a\r\n").0[1].kind,
            Kind::Context(1, 1)
        );
        assert_eq!(read(b"@@ -x +1 @@\n-a\n").0[0].kind, Kind::Other);
        let (huge, largest, _) = read(b"@@ -18446744073709551615,2 +1,0 @@\n-x\n-y\n");
        assert_eq!((huge[2].kind, largest), (Kind::Removed(u64::MAX), u64::MAX));
    }
}
