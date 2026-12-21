//! The parts of a file the viewer read, and the ones whose lines it holds.

use std::collections::VecDeque;
use std::ops::{Index, Range};

use crate::read::Want;

/// A part of the file read at least once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Known {
    pub(crate) offset: u64,
    pub(crate) len: u64,
    /// The lines the viewer makes of it.
    pub(crate) lines: usize,
    /// Whether its last line has no line feed after it.
    pub(crate) open: bool,
}

impl Known {
    fn end(&self) -> u64 {
        self.offset + self.len
    }
}

/// Every part of the file read, and the ones held: the parts read in order from its start on,
/// one after another, and after a jump the parts read from there on, one after another too,
/// apart from the first ones. For a file, what lies between was never counted. A comparison
/// already knows its total and can number the parts apart from the end.
#[derive(Debug, Default)]
pub(crate) struct Parts {
    /// The parts read in order.
    order: Vec<Known>,
    /// The lines of the file up to the end of each part read in order, to find a line by halving
    /// rather than by counting.
    through: Vec<usize>,
    /// The parts apart, to which a read back from them puts a part in front.
    apart: VecDeque<Known>,
    /// The first line after the gap, once known. It stays put when a stream grows.
    apart_line: Option<usize>,
    /// The line count supplied by the source, if it has one.
    pub(crate) total: Option<usize>,
    /// Whether the last known part ends the file.
    end: bool,
    /// The parts whose lines the viewer holds, one after another, never from both sides of the
    /// jump.
    held: Range<usize>,
    /// The size of the file, when it reports one.
    size: Option<u64>,
}

impl Index<usize> for Parts {
    type Output = Known;

    fn index(&self, index: usize) -> &Known {
        match index.checked_sub(self.order.len()) {
            Some(apart) => &self.apart[apart],
            None => &self.order[index],
        }
    }
}

impl Parts {
    /// How many parts are known.
    pub(crate) fn len(&self) -> usize {
        self.order.len() + self.apart.len()
    }

    fn get(&self, index: usize) -> Option<&Known> {
        (index < self.len()).then(|| &self[index])
    }

    fn last(&self) -> Option<&Known> {
        self.apart.back().or(self.order.last())
    }

    /// The index of the first part apart from the ones read in order, if a jump left any.
    fn first_apart(&self) -> Option<usize> {
        (!self.apart.is_empty()).then_some(self.order.len())
    }

    pub(crate) fn held(&self) -> Range<usize> {
        self.held.clone()
    }

    pub(crate) fn set_held(&mut self, held: Range<usize>) {
        self.held = held;
    }

    pub(crate) fn size(&self) -> Option<u64> {
        self.size
    }

    pub(crate) fn set_size(&mut self, size: Option<u64>) {
        self.size = size;
    }

    /// Where the next part read in order from the start begins.
    pub(crate) fn frontier(&self) -> u64 {
        self.order.last().map_or(0, Known::end)
    }

    /// Where the last known part ends.
    pub(crate) fn last_end(&self) -> u64 {
        self.last().map_or(0, Known::end)
    }

    /// Where the parts apart from the ones read in order start, if a jump left any.
    pub(crate) fn apart_start(&self) -> Option<u64> {
        self.apart.front().map(|part| part.offset)
    }

    /// Whether the last known part ends the file.
    pub(crate) fn ended(&self) -> bool {
        self.end
    }

    /// Whether the file was read in order to its end, with no part left to read.
    pub(crate) fn all_known(&self) -> bool {
        self.end && self.apart.is_empty()
    }

    /// Notes that the file ends with the last known part.
    pub(crate) fn ends(&mut self) {
        self.end = true;
    }

    /// Notes that the file grew: it goes on after the last known part.
    pub(crate) fn grew(&mut self) {
        self.end = false;
    }

    /// Whether the file ends with the last known part, and its last line has no line feed
    /// after it: bytes added to the file go on with that line.
    pub(crate) fn ends_open(&self) -> bool {
        self.end && self.last().is_some_and(|part| part.open)
    }

    /// Adds the part read for `want` where it belongs, and gives its index: after the last
    /// part read in order, after the last of those apart, before the first of them, or, read
    /// by a jump, in their place. `None` if it belongs nowhere, as a part asked for before the
    /// others changed.
    pub(crate) fn add(&mut self, part: Known, want: Want, end: bool) -> Option<usize> {
        let start = self.apart_start();
        let in_order = self.order.len();
        let reaches = start == Some(part.end());
        match (want.new, want.after_feed) {
            // A jump into a long line can come back to its start at the frontier.
            (true, _) if part.offset == self.frontier() => {
                match start {
                    Some(start) if part.end() > start => return None,
                    Some(_) => {}
                    None if self.end => return None,
                    None => self.end = end,
                }
                self.make_room();
                self.push_in_order(part);
                // The parts apart are in order too once the others reach them.
                if reaches {
                    self.join();
                }
                Some(in_order)
            }
            (true, false) if start.is_some() && !self.end && part.offset == self.last_end() => {
                self.apart.push_back(part);
                self.end = end;
                Some(self.len() - 1)
            }
            (true, true) if part.offset > self.frontier() => {
                if self.held.end > in_order {
                    self.held = in_order..in_order;
                }
                self.apart.clear();
                self.apart_line = None;
                self.apart.push_back(part);
                self.end = end;
                Some(in_order)
            }
            (false, true) if reaches && part.offset >= self.frontier() => {
                self.make_room();
                self.apart_line = self
                    .apart_line
                    .and_then(|line| line.checked_sub(part.lines));
                self.apart.push_front(part);
                if part.offset == self.frontier() {
                    self.join();
                }
                Some(in_order)
            }
            _ => None,
        }
    }

    /// A switch can land on a known line. Otherwise the last part gives us a count from
    /// the end, even if the jump itself landed inside a long line before that part.
    pub(crate) fn number_apart(&mut self, first: Option<usize>) {
        if self.apart.is_empty() || self.apart_line.is_some() {
            return;
        }
        self.apart_line = first.or_else(|| {
            if !self.end {
                return None;
            }
            self.total?
                .checked_sub(self.apart.iter().map(|part| part.lines).sum())
        });
    }

    /// Makes room for a part between the ones read in order and the ones apart: the held parts
    /// apart move on by one.
    fn make_room(&mut self) {
        if !self.held.is_empty() && self.held.start >= self.order.len() {
            self.held = self.held.start + 1..self.held.end + 1;
        }
    }

    fn push_in_order(&mut self, part: Known) {
        let through = self.through.last().copied().unwrap_or(0) + part.lines;
        self.through.push(through);
        self.order.push(part);
    }

    /// Takes the parts apart in among the ones read in order, which reach them. Their indexes stay.
    fn join(&mut self) {
        while let Some(part) = self.apart.pop_front() {
            self.push_in_order(part);
        }
    }

    /// The index of the first known part for which `before` no longer holds, as they lie in the
    /// file: by halving, as they are in order.
    fn partition(&self, before: impl Fn(&Known) -> bool) -> usize {
        let index = self.order.partition_point(&before);
        if index < self.order.len() {
            return index;
        }
        index + self.apart.partition_point(before)
    }

    /// The index of the known part at `offset`.
    pub(crate) fn at(&self, offset: u64) -> Option<usize> {
        let index = self.partition(|part| part.offset < offset);
        self.get(index)
            .filter(|part| part.offset == offset)
            .map(|_| index)
    }

    /// What to ask for to read part `index` again.
    pub(crate) fn again(&self, index: usize) -> Option<Want> {
        let part = self.get(index)?;
        Some(Want {
            offset: part.offset,
            length: part.len,
            most: part.len,
            new: false,
            after_feed: false,
            ahead: false,
        })
    }

    /// A stopped reread leaves the rest of the known part for the next scroll. Splitting a
    /// line with no line feed in the prefix adds one line, as at the limit of a new part.
    pub(crate) fn split(&mut self, index: usize, prefix: Known) {
        let whole = self[index];
        let rest = Known {
            offset: prefix.end(),
            len: whole.len - prefix.len,
            lines: whole.lines - prefix.lines + usize::from(prefix.open),
            open: whole.open,
        };
        if index < self.order.len() {
            self.order[index] = rest;
            self.order.insert(index, prefix);
            let through = self.through[index] - whole.lines + prefix.lines;
            self.through.insert(index, through);
            if prefix.open {
                for count in &mut self.through[index + 1..] {
                    *count += 1;
                }
            }
        } else {
            let at = index - self.order.len();
            self.apart[at] = rest;
            self.apart.insert(at, prefix);
        }
        if index < self.held.start {
            self.held = self.held.start + 1..self.held.end + 1;
        }
    }

    /// What to ask for to read the next part in order from the start, of `length` bytes, or
    /// `most` where a line goes on: no further than the parts apart, which it then joins.
    pub(crate) fn in_order(&self, length: u64, most: u64) -> Option<Want> {
        let offset = self.frontier();
        let room = match self.apart_start() {
            Some(start) => start - offset,
            None if self.end => return None,
            None => u64::MAX,
        };
        Some(Want {
            offset,
            length: length.min(room),
            most: most.min(room),
            new: true,
            after_feed: false,
            ahead: false,
        })
    }

    /// What to ask for to read a new part after the last known one, of `length` bytes, or
    /// `most` where a line goes on.
    pub(crate) fn on(&self, length: u64, most: u64) -> Option<Want> {
        (!self.end).then(|| Want {
            offset: self.last_end(),
            length,
            most,
            new: true,
            after_feed: false,
            ahead: false,
        })
    }

    /// What to ask for to read the part after the held ones.
    pub(crate) fn next(&self, length: u64, most: u64) -> Option<Want> {
        if self.first_apart() == Some(self.held.end) {
            return self.in_order(length, most);
        }
        self.again(self.held.end).or_else(|| self.on(length, most))
    }

    /// What to ask for to read the part before the held ones: before the parts apart, what
    /// lies between them and the ones read in order if it is no more than `length` bytes, else
    /// the `length` bytes before them.
    pub(crate) fn previous(&self, length: u64) -> Option<Want> {
        if self.held.is_empty() {
            return None;
        }
        if self.first_apart() != Some(self.held.start) {
            return self.again(self.held.start.checked_sub(1)?);
        }
        let start = self[self.held.start].offset;
        if start - self.frontier() <= length {
            return self.in_order(length, length);
        }
        Some(Want {
            offset: start - length,
            length,
            most: length,
            new: false,
            after_feed: true,
            ahead: false,
        })
    }

    /// Whether known part `index` comes right after the held ones in the file.
    pub(crate) fn follows(&self, index: usize) -> bool {
        !self.held.is_empty() && index == self.held.end && self.first_apart() != Some(index)
    }

    /// Whether known part `index` comes right before the held ones in the file.
    pub(crate) fn precedes(&self, index: usize) -> bool {
        !self.held.is_empty()
            && index + 1 == self.held.start
            && self.first_apart() != Some(index + 1)
    }

    /// Whether the file has more after the held parts.
    pub(crate) fn more_after(&self) -> bool {
        self.held.end < self.len() || !self.end
    }

    /// Whether the file has more before the held parts.
    pub(crate) fn more_before(&self) -> bool {
        !self.held.is_empty() && self[self.held.start].offset > 0
    }

    /// Whether the held parts are the whole file.
    pub(crate) fn whole(&self) -> bool {
        !self.more_before() && !self.more_after()
    }

    /// The first line of part `index` in the file, if known.
    pub(crate) fn line_of(&self, index: usize) -> Option<usize> {
        if let Some(first) = self.first_apart().filter(|&first| index >= first) {
            let before = self.apart.iter().take(index - first);
            return Some(self.apart_line? + before.map(|part| part.lines).sum::<usize>());
        }
        let before = &self.through[..index.min(self.through.len())];
        Some(before.last().copied().unwrap_or(0))
    }

    /// The first line held, in the file, if its number is known.
    pub(crate) fn first_line(&self) -> Option<usize> {
        self.line_of(self.held.start)
    }

    /// The lines of the file, supplied by the source or counted in order.
    pub(crate) fn lines(&self) -> Option<usize> {
        self.total.or_else(|| {
            self.all_known()
                .then(|| self.through.last().copied().unwrap_or(0))
        })
    }

    /// The bytes held.
    pub(crate) fn held_bytes(&self) -> u64 {
        if self.held.is_empty() {
            return 0;
        }
        // The held parts are consecutive even after a jump. A stream can have many small ones.
        self[self.held.end - 1].end() - self[self.held.start].offset
    }

    /// The index of the part with line `line` of the file, among the ones read in order.
    pub(crate) fn part_of_line(&self, line: usize) -> Option<usize> {
        let index = self.through.partition_point(|&through| through <= line);
        (index < self.through.len()).then_some(index)
    }

    /// The index of the known part with byte `byte` of the file.
    pub(crate) fn part_of_byte(&self, byte: u64) -> Option<usize> {
        let index = self.partition(|part| part.end() <= byte);
        self.get(index)
            .filter(|part| part.offset <= byte)
            .map(|_| index)
    }

    /// The held line about where byte `byte` of held part `index` is, as if its lines were of
    /// one length.
    pub(crate) fn held_line_at(&self, index: usize, byte: u64) -> usize {
        let part = self[index];
        let before: usize = (self.held.start.min(index)..index)
            .map(|index| self[index].lines)
            .sum();
        let into = byte.saturating_sub(part.offset).min(part.len);
        let lines = u64::try_from(part.lines).unwrap_or(u64::MAX);
        let line = (into * lines).checked_div(part.len).unwrap_or(0);
        before + usize::try_from(line).unwrap_or(usize::MAX)
    }

    /// The part containing a held line and the line's index within that part.
    pub(crate) fn held_part(&self, mut line: usize) -> Option<(Known, usize)> {
        for index in self.held.clone() {
            let part = self[index];
            if line < part.lines {
                return Some((part, line));
            }
            line -= part.lines;
        }
        None
    }

    /// The byte of the file about where held line `line` starts, as if the lines of its part
    /// were of one length; after the last, the end of the held parts.
    pub(crate) fn byte_at(&self, line: usize) -> u64 {
        if let Some((part, line)) = self.held_part(line) {
            let line = u64::try_from(line).unwrap_or(u64::MAX);
            let lines = u64::try_from(part.lines).unwrap_or(u64::MAX);
            return part.offset + (line * part.len).checked_div(lines).unwrap_or(0);
        }
        self.get(self.held.end.wrapping_sub(1))
            .map_or(0, Known::end)
    }

    /// The bytes of the file as far as known: its size, or more when it grew.
    pub(crate) fn extent(&self) -> u64 {
        self.size.unwrap_or(0).max(self.last_end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEXT: Want = Want {
        offset: 0,
        length: 0,
        most: 0,
        new: true,
        after_feed: false,
        ahead: false,
    };
    const JUMP: Want = Want {
        after_feed: true,
        ..NEXT
    };
    const BEFORE: Want = Want { new: false, ..JUMP };

    fn known(offset: u64, len: u64, lines: usize) -> Known {
        Known {
            offset,
            len,
            lines,
            open: false,
        }
    }

    fn parts() -> Parts {
        let mut parts = Parts::default();
        assert_eq!(parts.add(known(0, 100, 10), NEXT, false), Some(0));
        assert_eq!(parts.add(known(100, 50, 5), NEXT, false), Some(1));
        parts.set_held(1..2);
        parts
    }

    #[test]
    fn finds_parts_by_line_and_byte() {
        let parts = parts();
        assert_eq!(parts.first_line(), Some(10));
        assert_eq!(parts.part_of_line(9), Some(0));
        assert_eq!(parts.part_of_line(10), Some(1));
        assert_eq!(parts.part_of_line(15), None);
        assert_eq!(parts.part_of_byte(120), Some(1));
        assert_eq!(parts.part_of_byte(150), None);
        assert_eq!(parts.held_line_at(1, 120), 2);
        assert_eq!(parts.byte_at(2), 120);
        assert_eq!(parts.byte_at(5), 150, "after the last line");
        assert_eq!(parts.lines(), None);
    }

    #[test]
    fn a_split_keeps_the_held_range_and_counts_both_halves_of_a_cut_line() {
        let mut parts = parts();
        let mut prefix = known(0, 4, 1);
        prefix.open = true;
        parts.split(0, prefix);
        assert_eq!(parts.held(), 2..3);
        assert_eq!(parts.first_line(), Some(11));
        assert_eq!(parts[1], known(4, 96, 10));
        assert_eq!(parts.part_of_line(1), Some(1));
        assert_eq!(parts.part_of_line(11), Some(2));

        assert_eq!(parts.add(known(300, 100, 10), JUMP, true), Some(3));
        parts.split(3, known(300, 20, 2));
        assert_eq!(parts[4], known(320, 80, 8));
        assert_eq!(parts.held(), 2..3);
        assert!(parts.ended());
        assert_eq!(parts.add(known(150, 150, 15), NEXT, false), Some(3));
        assert_eq!(parts.lines(), Some(41));
    }

    #[test]
    fn asks_for_the_parts_around_the_held_ones() {
        let mut parts = parts();
        let next = Want {
            offset: 150,
            length: 64,
            most: 96,
            ..NEXT
        };
        assert_eq!(parts.next(64, 96), Some(next));
        let first = Want {
            length: 100,
            most: 100,
            new: false,
            ..NEXT
        };
        assert_eq!(parts.previous(64), Some(first));
        parts.ends();
        assert_eq!(parts.next(64, 96), None);
        assert!(!parts.more_after() && parts.more_before() && !parts.whole());
        assert_eq!(parts.lines(), Some(15));
        assert_eq!(parts.add(known(150, 10, 1), NEXT, true), None, "all known");
    }

    #[test]
    fn a_jump_leaves_parts_apart_whose_lines_have_no_numbers() {
        let mut parts = parts();
        assert_eq!(parts.add(known(900, 100, 10), JUMP, true), Some(2));
        assert_eq!(
            (parts.frontier(), parts.last_end(), parts.apart_start()),
            (150, 1000, Some(900))
        );
        assert!(parts.ended() && !parts.all_known());
        assert_eq!(parts.lines(), None, "what lies between was not counted");
        assert_eq!(parts.held(), 1..2, "the held parts stay");
        assert!(!parts.follows(2), "not across what lies between");
        assert_eq!(parts.part_of_byte(500), None);
        assert_eq!(parts.part_of_line(20), None, "no line apart has a number");
        let on = Want {
            offset: 150,
            length: 64,
            most: 96,
            ..NEXT
        };
        assert_eq!(parts.next(64, 96), Some(on), "on in order");

        parts.set_held(2..3);
        assert!(parts.more_before() && !parts.more_after());
        assert_eq!((parts.first_line(), parts.byte_at(5)), (None, 950));
        let before = Want {
            offset: 836,
            length: 64,
            most: 64,
            ..BEFORE
        };
        assert_eq!(parts.previous(64), Some(before));
        assert_eq!(parts.add(known(840, 60, 6), BEFORE, false), Some(2));
        assert_eq!((parts.held(), parts.apart_start()), (3..4, Some(840)));
        assert!(parts.precedes(2) && !parts.precedes(1));
        assert_eq!(
            parts.add(known(700, 60, 6), BEFORE, false),
            None,
            "it does not reach them"
        );

        // Another jump takes their place, and the place of the held ones among them.
        assert_eq!(parts.add(known(500, 100, 10), JUMP, false), Some(2));
        assert_eq!((parts.len(), parts.held()), (3, 2..2));
        assert!(!parts.ended());
        let after = Want {
            offset: 600,
            length: 64,
            most: 96,
            ..NEXT
        };
        assert_eq!(parts.on(64, 96), Some(after));
        assert_eq!(parts.add(known(600, 50, 5), NEXT, false), Some(3));
    }

    #[test]
    fn the_parts_read_in_order_join_the_ones_apart() {
        let mut parts = parts();
        parts.add(known(400, 100, 10), JUMP, true);
        parts.set_held(2..3);
        // No further than the parts apart, a line that goes on neither.
        let most = Want {
            offset: 150,
            length: 100,
            most: 250,
            ..NEXT
        };
        assert_eq!(parts.in_order(100, 1000), Some(most));
        assert_eq!(parts.add(known(150, 300, 30), NEXT, false), None);
        assert_eq!(parts.add(known(150, 300, 30), JUMP, false), None);
        assert_eq!(parts.add(known(150, 100, 10), NEXT, false), Some(2));
        assert_eq!((parts.held(), parts.apart_start()), (3..4, Some(400)));
        // What lies between, once no more than a part, is read whole.
        let between = Want {
            offset: 250,
            length: 150,
            most: 150,
            ..NEXT
        };
        assert_eq!(parts.previous(200), Some(between));
        assert_eq!(parts.add(known(250, 150, 15), NEXT, false), Some(3));
        assert_eq!((parts.held(), parts.apart_start()), (4..5, None));
        assert!(parts.all_known() && parts.precedes(3));
        assert_eq!((parts.first_line(), parts.lines()), (Some(40), Some(50)));
    }

    #[test]
    fn a_read_back_joins_the_parts_apart_and_parts_are_found_on_both_sides() {
        let mut parts = parts();
        assert_eq!(parts.add(known(300, 100, 10), JUMP, true), Some(2));
        parts.set_held(2..3);
        assert_eq!(parts.add(known(250, 50, 4), BEFORE, false), Some(2));
        assert_eq!((parts.held(), parts.apart_start()), (3..4, Some(250)));
        let at = [100, 200, 250, 300].map(|offset| parts.at(offset));
        assert_eq!(at, [Some(1), None, Some(2), Some(3)]);
        let bytes = [149, 150, 249, 250, 399, 400].map(|byte| parts.part_of_byte(byte));
        assert_eq!(bytes, [Some(1), None, None, Some(2), Some(3), None]);
        let lines = [14, 15].map(|line| parts.part_of_line(line));
        assert_eq!(lines, [Some(1), None], "no line apart has a number");
        assert_eq!((parts.line_of(2), parts.first_line()), (None, None));

        assert_eq!(parts.add(known(150, 100, 7), BEFORE, false), Some(2));
        assert_eq!((parts.held(), parts.apart_start()), (4..5, None));
        assert!(parts.all_known() && parts.precedes(3));
        assert_eq!((parts.first_line(), parts.lines()), (Some(26), Some(36)));
        let lines = [21, 22, 35, 36].map(|line| parts.part_of_line(line));
        assert_eq!(lines, [Some(2), Some(3), Some(4), None]);
        assert_eq!((parts.at(150), parts.part_of_byte(200)), (Some(2), Some(2)));
    }
}
