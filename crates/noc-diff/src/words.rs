//! Words that changed in a pair of lines, with a work limit per pair and per comparison.

use std::collections::BTreeMap;
use std::ops::Range;

use tokio_util::sync::CancellationToken;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::unified::{Kind, Line};

/// Most pairs of words that the words of two lines are compared by, between what they start and
/// end with alike: 16,384, as 128 words of each. Past it, the two show no words apart, as lines
/// of a minified file, which would take long.
const MOST_PAIRS: usize = 1 << 14;

/// Most pairs of words that all the lines of a comparison are compared by: past it, the rest
/// show no words apart, so that a large comparison shows soon.
pub(crate) const MOST_WORK: usize = 1 << 24;

/// Byte ranges of expanded tabs, only for changed lines that contain them.
pub(crate) type Tabs = BTreeMap<usize, Vec<Range<usize>>>;

/// The bytes of the words that changed in each line of `lines` taken out or put in, `texts` as
/// they show, by the line in its place on the other side of its change, as side by side shows
/// them. None in the other lines; nothing at all once `cancel` stops it.
pub(crate) fn changed_words(
    lines: &[Line<'_>],
    texts: &[String],
    tabs: &Tabs,
    work: &mut usize,
    cancel: &CancellationToken,
) -> Option<Vec<Vec<Range<usize>>>> {
    let mut words = vec![Vec::new(); lines.len()];
    let mut change: [Vec<usize>; 2] = Default::default();
    let mut pair = |change: &mut [Vec<usize>; 2]| {
        for (&old, &new) in change[0].iter().zip(&change[1]) {
            let stops = [old, new].map(|i| tabs.get(&i).map_or(&[][..], Vec::as_slice));
            if let Some([taken, put]) = changed(&texts[old], &texts[new], stops, work) {
                (words[old], words[new]) = (taken, put);
            }
        }
        change.iter_mut().for_each(Vec::clear);
    };
    for (index, line) in lines.iter().enumerate() {
        if cancel.is_cancelled() {
            return None;
        }
        match line.kind {
            Kind::Removed(_) => {
                if !change[1].is_empty() {
                    pair(&mut change);
                }
                change[0].push(index);
            }
            Kind::Added(_) => change[1].push(index),
            Kind::NoNewline => {}
            _ => pair(&mut change),
        }
    }
    pair(&mut change);
    Some(words)
}

/// The bytes of the words of `old`, a line taken out, and of `new`, the one put in in its place,
/// that are not among the most words both have in the same order. None where they changed in
/// more than 60% of the bytes of both, lines too unlike to pair, or where the pairs of words to
/// compare are more than [`MOST_PAIRS`] or what is left of `work`, which they take.
fn changed(
    old: &str,
    new: &str,
    [old_tabs, new_tabs]: [&[Range<usize>]; 2],
    work: &mut usize,
) -> Option<[Vec<Range<usize>>; 2]> {
    let (olds, news) = (words(old), words(new));
    let same = |i: usize, j: usize| {
        if old_tabs.is_empty() && new_tabs.is_empty() {
            old[olds[i].clone()] == new[news[j].clone()]
        } else {
            between_tabs(old, &olds[i], old_tabs).eq(between_tabs(new, &news[j], new_tabs))
        }
    };
    let shorter = olds.len().min(news.len());
    let start = (0..shorter).take_while(|&i| same(i, i)).count();
    let end = (0..shorter - start)
        .take_while(|&back| same(olds.len() - 1 - back, news.len() - 1 - back))
        .count();
    let [taken, put] = [olds.len(), news.len()].map(|words| words - start - end);
    let pairs = taken.saturating_mul(put);
    if pairs > MOST_PAIRS.min(*work) {
        return None;
    }
    *work -= pairs;
    // The longest run of words in both orders, of the words from `i` and from `j` between them.
    let row = put + 1;
    let mut longest = vec![0_u32; (taken + 1) * row];
    for i in (0..taken).rev() {
        for j in (0..put).rev() {
            longest[i * row + j] = if same(start + i, start + j) {
                longest[(i + 1) * row + j + 1] + 1
            } else {
                longest[(i + 1) * row + j].max(longest[i * row + j + 1])
            };
        }
    }
    let mut kept = [vec![true; olds.len()], vec![true; news.len()]];
    kept[0][start..start + taken].fill(false);
    kept[1][start..start + put].fill(false);
    let (mut i, mut j) = (0, 0);
    while i < taken && j < put {
        if same(start + i, start + j) {
            (kept[0][start + i], kept[1][start + j]) = (true, true);
            (i, j) = (i + 1, j + 1);
        } else if longest[(i + 1) * row + j] >= longest[i * row + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let changed = [(&olds, &kept[0]), (&news, &kept[1])].map(|(words, kept)| {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for (word, _) in words.iter().zip(kept).filter(|(_, kept)| !**kept) {
            match ranges.last_mut() {
                Some(last) if last.end == word.start => last.end = word.end,
                _ => ranges.push(word.clone()),
            }
        }
        ranges
    });
    let bytes: usize = changed.iter().flatten().map(ExactSizeIterator::len).sum();
    (bytes * 10 <= (old.len() + new.len()) * 6).then_some(changed)
}

/// The pieces of a word separated by tabs, including empty ones. Comparing the pieces keeps
/// literal spaces significant while ignoring how many cells each tab took.
fn between_tabs<'a>(
    text: &'a str,
    word: &Range<usize>,
    tabs: &'a [Range<usize>],
) -> impl Iterator<Item = &'a str> {
    let mut at = word.start;
    let end = word.end;
    let first = tabs.partition_point(|tab| tab.start < at);
    tabs[first..]
        .iter()
        .take_while(move |tab| tab.start < end)
        .cloned()
        .chain(std::iter::once(end..end))
        .map(move |tab| {
            let piece = &text[at..tab.start];
            at = tab.end;
            piece
        })
}

/// The words of `text` by their bytes, which cover it: runs of letters, digits, and `_`, runs
/// of blanks, and each other character alone; by graphemes, so that an accent stays with its
/// letter, which a run of its own would draw apart.
fn words(text: &str) -> Vec<Range<usize>> {
    runs(text, |g| {
        // A Unicode Prepend character can join the first space of a tab. Keep the tab in one run.
        if g.starts_with(char::is_whitespace) || g.len() > 1 && g.contains(' ') {
            1
        } else if g.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            2
        } else {
            0
        }
    })
}

/// Byte ranges of successive graphemes in the same class, with each of class 0 on its own.
pub(crate) fn runs(text: &str, class: fn(&str) -> u8) -> Vec<Range<usize>> {
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut last = 0;
    for (at, grapheme) in text.grapheme_indices(true) {
        let next = class(grapheme);
        match words.last_mut() {
            Some(word) if next != 0 && next == last => word.end = at + grapheme.len(),
            _ => words.push(at..at + grapheme.len()),
        }
        last = next;
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_that_changed_are_those_not_in_both_in_the_same_order() {
        let changed = |old, new| {
            changed(old, new, [&[], &[]], &mut { MOST_WORK }).map(|sides| {
                sides.map(|ranges| {
                    ranges
                        .iter()
                        .map(|range| (range.start, range.end))
                        .collect::<Vec<_>>()
                })
            })
        };
        assert_eq!(
            changed("let x = 1;", "let y = 1;"),
            Some([vec![(4, 5)], vec![(4, 5)]])
        );
        assert_eq!(
            changed("f(a, b)", "f(c, b, d)"),
            Some([vec![(2, 3)], vec![(2, 3), (6, 9)]])
        );
        assert_eq!(changed("same", "same"), Some([vec![], vec![]]));
        assert_eq!(changed("x = 1", "return y;"), None, "too unlike");
        let long = "a ".repeat(600);
        assert_eq!(changed(&format!("x{long}"), &format!("y{long}z")), None);
        assert_eq!(words("ab_1  +=\u{4e2d}文"), [0..4, 4..6, 6..7, 7..8, 8..14]);
        assert_eq!(words("e\u{301}+\u{301}"), [0..3, 3..6], "accents stay");
        let mut work = 1;
        assert!(changed_at("x 1 y", "x 2 y", &mut work));
        assert_eq!(work, 0, "taken");
        assert!(!changed_at("x 1 y", "x 2 y", &mut work), "none left");
    }

    /// Whether `changed` tells the words apart with `work` left.
    fn changed_at(old: &str, new: &str, work: &mut usize) -> bool {
        changed(old, new, [&[], &[]], work).is_some()
    }
}
