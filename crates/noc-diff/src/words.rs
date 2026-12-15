//! Words that changed in a pair of lines, with a work limit per pair and per comparison.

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
const MOST_WORK: usize = 1 << 24;

/// The bytes of the words that changed in each line of `lines` taken out or put in, `texts` as
/// they show, by the line in its place on the other side of its change, as side by side shows
/// them; `skip` bytes of each, its mark, left out. None in the other lines; nothing at all once
/// `cancel` stops it.
pub(crate) fn changed_words(
    lines: &[Line<'_>],
    texts: &[String],
    skip: usize,
    cancel: &CancellationToken,
) -> Option<Vec<Vec<Range<usize>>>> {
    let mut words = vec![Vec::new(); lines.len()];
    let mut work = MOST_WORK;
    let mut change: [Vec<usize>; 2] = Default::default();
    let mut pair = |change: &mut [Vec<usize>; 2]| {
        for (&old, &new) in change[0].iter().zip(&change[1]) {
            let shift = |ranges: Vec<Range<usize>>| -> Vec<Range<usize>> {
                ranges
                    .into_iter()
                    .map(|range| range.start + skip..range.end + skip)
                    .collect()
            };
            let (old_text, new_text) = (&texts[old][skip..], &texts[new][skip..]);
            if let Some([taken, put]) = changed(old_text, new_text, &mut work) {
                (words[old], words[new]) = (shift(taken), shift(put));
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
///
/// shortcut: words are compared as they show, so a tab before a word that changed may show as
/// blanks that changed too; compare the bytes of the files if that turns out to matter.
fn changed(old: &str, new: &str, work: &mut usize) -> Option<[Vec<Range<usize>>; 2]> {
    let (olds, news) = (words(old), words(new));
    let same = |i: usize, j: usize| old[olds[i].clone()] == new[news[j].clone()];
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

/// The words of `text` by their bytes, which cover it: runs of letters, digits, and `_`, runs
/// of blanks, and each other character alone; by graphemes, so that an accent stays with its
/// letter, which a run of its own would draw apart.
fn words(text: &str) -> Vec<Range<usize>> {
    runs(text, |c| {
        if c.is_alphanumeric() || c == '_' {
            1
        } else if c.is_whitespace() {
            2
        } else {
            0
        }
    })
}

/// The bytes of the runs of `text`, which cover it: graphemes whose first characters `class`
/// puts in the same class together, but those of class 0, each alone.
pub(crate) fn runs(text: &str, class: fn(char) -> u8) -> Vec<Range<usize>> {
    let class = |grapheme: &str| grapheme.chars().next().map_or(0, class);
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
            changed(old, new, &mut { MOST_WORK }).map(|sides| {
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
        changed(old, new, work).is_some()
    }
}
