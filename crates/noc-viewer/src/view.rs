//! The viewer on screen: a file's text, scrolled, with long lines wrapped or cut.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use noc_scroll::scrollbar::{self, Bar, BarGlyphs};
use noc_scroll::{Motion, Step};
use noc_text::{Align, Cut, Fitted, Marks};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::i18n::fl;
use crate::kept::{Change, Kept};
use crate::paint::Paint;
use crate::paired::{Cell, Row, Rows, Window, geometry};
use crate::parts::Parts;
use crate::read::{Part, Stamp, Want};
use crate::text::{Columns, column_starts, cut, row_range, row_starts, rows_of_lines, width};

/// Lines of more bytes have their cells counted once, as [`Columns`], rather than for each
/// frame.
const LONG_LINE: usize = 1 << 12;

/// Subdivisions of a logical row on the thumb of a linked document. A pair can be taller than
/// the whole screen; dragging within it must work without measuring every other pair.
const ROW_UNITS: usize = 1024;

/// As many bytes are still worked through in one go, whatever the size of a part: a line that
/// goes on past its part, up to its line feed; a part on the way to a line, whose lines are
/// only counted; and the rows of a whole file wrapped, which its scroll bar goes by. More takes
/// long enough to see.
const AT_ONCE: u64 = 16 << 20;

/// Whether rows after the first of a wrapped line start with a mark in `width` cells: not
/// where it would leave no room for text.
fn breaks(width: usize) -> bool {
    width >= 2
}

/// The cells of text in each row after the first of a line wrapped in `width` cells.
fn continued(width: usize) -> usize {
    if breaks(width) { width - 1 } else { width }
}

/// What the viewer is asked to do. The app maps its keys to these; closing the viewer is the
/// app's own business.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Scrolls; never past the end of the file at the bottom of the screen. Home goes back to
    /// the first column too.
    Scroll(Motion),
    /// Puts a line of the file at the top, or as near as the end lets it; the viewer reads the
    /// parts of the file on the way to it.
    Top(usize),
    /// Goes where the thumb of the scroll bar was dragged, in its units: lines when the whole
    /// file is held and is not too large to count its rows, else bytes; to a byte that is far
    /// from what was read, by a jump.
    Bar(usize),
    /// One column left, when lines are cut.
    Left,
    /// One column right, when lines are cut; no further than the end of the longest line on
    /// screen at the right edge.
    Right,
    /// Count columns left, when lines are cut, as vim's `zh`.
    ScrollLeft(usize),
    /// Count columns right, when lines are cut, as vim's `zl`; no further than
    /// [`Right`](Self::Right) goes.
    ScrollRight(usize),
    /// Count half widths of the text left, when lines are cut, as vim's `zH`.
    HalfLeft(usize),
    /// Count half widths of the text right, when lines are cut, as vim's `zL`; no further than
    /// [`Right`](Self::Right) goes.
    HalfRight(usize),
    /// Back to the first column, when lines are cut, as vim's `zs` with the cursor at the start
    /// of the lines.
    ScrollStart,
    /// The end of the longest line on screen to the right edge, when lines are cut, as vim's
    /// `ze`.
    ScrollEnd,
    /// Wraps long lines, or cuts them.
    ToggleWrap,
}

/// How the viewer looks: the colors of the app's theme, and the characters it draws with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Styles {
    /// The title line: the path and the position.
    pub header: Style,
    /// The style of the mark where the title is cut, over `header`.
    pub header_mark: Style,
    /// Rows the app uses for a message below the title, outside the scrolling text.
    pub notice_rows: u16,
    /// The text, the screen behind it, and the scroll bar; dimmed, the line that ends the text.
    pub text: Style,
    /// The scroll bar.
    pub bar: BarGlyphs,
    /// The one-cell character for rules and the lines on either side of the end marker.
    pub line: &'static str,
    /// The background of the end line and the space below it, dividers above painted lines,
    /// the divider between linked columns and their fixed label fields, even when empty.
    pub divider: Style,
    /// Two cells from the guide toward a heading.
    pub branch: &'static str,
    pub vertical: char,
    pub heavy_vertical: char,
    pub guide: Style,
    /// The style of the marks of text that goes on past the screen.
    pub mark: Style,
    /// In place of what cannot be shown as it is: invalid UTF-8, and characters a terminal
    /// would act on; one cell.
    pub hidden: &'static str,
    /// The style of [`Styles::hidden`], over `text`.
    pub hidden_style: Style,
    /// The marks: [`Marks::before`] over the first cell of a cut line with text hidden on the
    /// left, as vim's 'listchars' `precedes`; [`Marks::after`] over the last cell of one that
    /// goes on to the right, as `extends`, and in front of each row of a wrapped line after its
    /// first, as vim's 'showbreak'; and where the title is cut.
    pub marks: Marks,
}

/// How much of a file the viewer reads at once, and how much it holds, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    /// A part read at once: what the first screen waits for.
    pub part: u64,
    /// The parts held; at least two.
    pub window: u64,
    /// What it reads without being asked, where reading is cheap: a file of no more bytes
    /// whole, part by part ahead of the screen, so that all its lines are counted; and on in
    /// order, rather than by a jump, to the end of a file or to a byte no further from what
    /// was read. Nothing for a file on a host, which sends only what the screen needs.
    pub ahead: u64,
}

/// What came of a part the viewer took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// The part is the viewer's.
    Read,
    /// The file changed between parts: the viewer reads it again up to the line it was at.
    Changed,
}

/// What the viewer found of the file as it is now, while it follows it
/// ([`Viewer::check`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    /// As it was when it was read last.
    Same,
    /// It only grew: the viewer reads on from its end.
    Grew,
    /// It changed otherwise: the viewer reads it again to its end.
    Changed,
}

#[derive(Debug)]
enum State {
    /// A change of view can supply the byte and line of its first part.
    Loading(Option<(u64, usize)>),
    Rows(Window),
    Text {
        /// The lines of the held parts: terminal-safe, tabs expanded.
        lines: Vec<String>,
        whole_lines: bool,
        /// How each of them looks, where the text is painted; else none.
        paint: Vec<Paint>,
    },
}

/// One stretch of text, without its fixed label or any divider.
#[derive(Clone, Copy, Default)]
struct Stretch<'a> {
    text: &'a str,
    paint: Option<&'a Paint>,
    suffix: Option<&'a Line<'static>>,
    room: usize,
}

impl<'a> Stretch<'a> {
    fn cell(cell: &'a Cell, room: usize) -> Self {
        Self {
            text: &cell.text,
            paint: Some(&cell.paint),
            suffix: cell.suffix.as_deref(),
            room,
        }
    }
}

/// The byte offsets of the starts of screen rows, one list for each side of a pair.
type Starts = [Vec<usize>; 2];

/// Where the viewer goes once it has read the part that has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goal {
    Start,
    Line(usize),
    /// A line on the scale drawn before a stream grew, and the fraction within a linked pair.
    Thumb(usize, usize),
    /// A reload skips whole lines from a known part boundary. With `skip: None`, the scroll
    /// bar targets a byte that can lie partway through a wrapped line.
    Byte {
        offset: u64,
        skip: Option<usize>,
    },
    /// The end of the file at the bottom of the screen.
    End,
}

/// The next part to read and the screen rows still to move when it arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pull {
    Forward(usize),
    Back(usize),
}

/// A stream can grow between drawing the bar and pressing it.
#[derive(Debug, Clone, Copy)]
enum BarUnits {
    Bytes,
    Lines,
    Pairs,
}

/// A file on screen. Its position is a line and a row within it, so that wrapping takes
/// only the lines in view, whatever the size of the file.
///
/// It reads the file in parts and holds a few of them: the app reads the part [`want`] asks
/// for and gives it to [`take`]. Scrolled past the held parts, it asks for the next one that
/// way; told to go to a line, for the parts on the way to it, which count the lines; told to
/// go to the end of the file or to a byte far from what it read, it jumps: it asks for the
/// part there alone, whose lines have no numbers until the parts read in order reach them.
///
/// [`want`]: Self::want
/// [`take`]: Self::take
#[derive(Debug)]
pub struct Viewer {
    title: String,
    sizes: Sizes,
    state: State,
    /// Keep the last readable view through the reads on the way to the requested position.
    previous: Option<Box<Self>>,
    parts: Parts,
    /// The file as it was when its first part was read.
    stamp: Option<Stamp>,
    /// Whether the file is binary, as its start tells, once that is read.
    binary: Option<bool>,
    /// It follows the end of the file as the file grows, as `tail -f`.
    following: bool,
    /// There may be more after the last available part, without a read to ask for yet.
    streaming: bool,
    goal: Option<Goal>,
    pull: Option<Pull>,
    /// What it wanted when it stopped, which [`resume`](Self::resume) wants again.
    stopped: Option<(Option<Goal>, Option<Pull>)>,
    /// The first held line on screen, and its first row there. The line after the last is the
    /// one that marks the end of the text.
    top: (usize, usize),
    /// Cells cut off the left of each line, when lines are not wrapped.
    column: usize,
    wrap: bool,
    /// Rows and columns of text at the last render.
    page: usize,
    width: usize,
    /// The scroll bar of the last render, if the text did not fit.
    bar: Option<(Bar, BarUnits)>,
    /// The total, page and requested offset of a held thumb, in bytes.
    drag: Option<(usize, usize, usize)>,
    /// The rows, the width they were counted in (zero with wrapping off), and the lines counted.
    measured: Option<(usize, usize, usize)>,
    /// Where the rows of the long lines wrapped lately start, by line, and the width they were
    /// wrapped in, the last first: moving a row on in a line of megabytes must not wrap it all
    /// again. Two widths, as a render wraps in the whole width to tell whether the text needs
    /// the scroll bar, then in the width beside it.
    wrapped: RefCell<[(usize, Kept<Starts>); 2]>,
    /// The cells of the long lines cut lately, one index per scrollable stretch of a line.
    columns: RefCell<Kept<[Columns]>>,
}

impl Viewer {
    /// The viewer of the file `title`, while it loads. The title is shown as it is, so it
    /// must be terminal-safe.
    pub fn new(title: String, sizes: Sizes) -> Self {
        Self {
            title,
            sizes,
            state: State::Loading(None),
            previous: None,
            parts: Parts::default(),
            stamp: None,
            binary: None,
            following: false,
            streaming: false,
            goal: None,
            pull: None,
            stopped: None,
            top: (0, 0),
            column: 0,
            wrap: true,
            page: 1,
            width: 80,
            bar: None,
            drag: None,
            measured: None,
            wrapped: RefCell::default(),
            columns: RefCell::default(),
        }
    }

    /// The title, as it was given.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The scroll bar of the last render, for the mouse; `None` when the text fit.
    pub fn bar(&self) -> Option<Bar> {
        self.bar.map(|(bar, _)| bar)
    }

    /// Hold the byte scale of a comparison as drawn. Both the text and the number of bytes
    /// visible can change while the mouse is down.
    pub fn grab_bar(&mut self) {
        if self.whole_lines()
            && let Some((bar, BarUnits::Bytes)) = self.bar
            && bar.dragged(0, 0) != bar.dragged(0, u16::MAX)
        {
            self.drag = Some(bar.position());
        }
    }

    /// Let go of the thumb. Whether the bar needs drawing again with the current scale.
    pub fn release_bar(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// The part of the file to read next, if any: the first one while it loads, then the one
    /// a scroll past the held parts or a place to go to needs.
    pub fn want(&self) -> Option<Want> {
        self.request(self.goal, self.pull)
    }

    fn request(&self, goal: Option<Goal>, pull: Option<Pull>) -> Option<Want> {
        let length = self.sizes.part.max(1);
        let most = length.max(AT_ONCE);
        if let State::Loading(start) = self.state {
            return Some(Want {
                offset: start.map_or(0, |(offset, _)| offset),
                length,
                most,
                new: true,
                after_feed: start.is_some(),
                ahead: false,
            });
        }
        // While a stream has yet to reach the saved position, fill its last page first.
        let Some(goal) = goal.filter(|_| pull.is_none()) else {
            return match pull {
                Some(Pull::Forward(_)) => self.parts.next(length, most),
                Some(Pull::Back(_)) => self.parts.previous(length),
                None => self.ahead(length, most),
            };
        };
        let goal = self.available_goal(goal);
        let part = match goal {
            Goal::Start => self.parts.at(0),
            Goal::Line(line) | Goal::Thumb(line, _) => self.parts.part_of_line(line),
            Goal::Byte { offset, .. } => self.parts.part_of_byte(offset),
            Goal::End => self.last_part().filter(|_| self.parts.ended()),
        };
        match part {
            Some(index) => self.unheld(index),
            None => self.toward(goal, length, most),
        }
    }

    /// The part to read ahead of the screen, which waits for nothing: the next one of a file
    /// small enough to read and hold whole, until it is held. Not of a file that tells no size,
    /// which may never end.
    fn ahead(&self, length: u64, most: u64) -> Option<Want> {
        let size = self.parts.size().filter(|&size| size > 0)?;
        if self.stopped.is_some() || size > self.sizes.ahead.min(self.window()) {
            return None;
        }
        let next = self.parts.next(length, most)?;
        Some(Want {
            ahead: true,
            ..next
        })
    }

    /// What to ask for to read known part `index` again, unless it is held.
    fn unheld(&self, index: usize) -> Option<Want> {
        if self.parts.held().contains(&index) {
            return None;
        }
        self.parts.again(index)
    }

    /// The part to read on the way to `goal`, which no known part has. A line takes the parts
    /// in order, which count the lines up to it, large ones, as their lines are not made for
    /// the screen. The end of the file and a byte take them in order too while they are near;
    /// else the part there, apart from the others, so that going there takes one part however
    /// large the file.
    fn toward(&self, goal: Goal, length: u64, most: u64) -> Option<Want> {
        let jump = |offset| {
            // A long pair can start right at the frontier. Read it in order so the request
            // stops before any parts already known on the other side of the gap.
            if let State::Rows(window) = &self.state
                && window.document.offset(window.document.row_at(offset)) == self.parts.frontier()
            {
                return self.parts.in_order(length, most);
            }
            Some(Want {
                offset,
                length,
                most,
                new: true,
                after_feed: true,
                ahead: false,
            })
        };
        // Where the file ends before the goal, its last part has it.
        let last = || self.unheld(self.last_part()?);
        // A file that reports no size has no place to jump to.
        let size = self.parts.size().unwrap_or(0);
        match goal {
            Goal::Start => self.parts.in_order(length, most),
            Goal::Line(_) | Goal::Thumb(..) => self.parts.in_order(most, most).or_else(last),
            Goal::Byte { offset, .. } => {
                // Not read: between the parts in order and those apart, or after the last.
                let between = self.parts.apart_start().is_some_and(|start| offset < start);
                let read = if between {
                    self.parts.frontier()
                } else {
                    self.parts.last_end()
                };
                let near = read.saturating_add(self.near());
                if self.previous.is_some() && offset > read && offset < size {
                    // The saved line index is relative to this boundary, even when it is near.
                    return jump(offset);
                }
                if offset > near && size > near {
                    // The diff reader needs the target byte even in the last part.
                    return jump(if self.whole_lines() && offset < size {
                        offset
                    } else {
                        offset.min(size - length)
                    });
                }
                // In order, stop before the target line or take it alone. Its position then
                // stays exact even if the lines before it are much shorter.
                let length = if self.whole_lines() && offset > read {
                    length.min(offset - read)
                } else {
                    length
                };
                if between {
                    self.parts.in_order(length, most)
                } else {
                    self.parts.on(length, most).or_else(last)
                }
            }
            Goal::End if size > self.parts.last_end().saturating_add(self.near()) => {
                jump(size - length)
            }
            Goal::End => self.parts.on(length, most),
        }
    }

    /// How far past what was read the end of the file, or a byte to go to, still counts as
    /// near: reading on to it, which keeps the numbers of the lines, takes no longer than one
    /// sees. At least a part, so that a jump lands after what was read.
    fn near(&self) -> u64 {
        self.sizes.ahead.max(self.sizes.part.max(1))
    }

    /// The bytes it holds at most: the window, and no less than two parts.
    fn window(&self) -> u64 {
        self.sizes.window.max(self.sizes.part.saturating_mul(2))
    }

    /// The index of the last known part.
    fn last_part(&self) -> Option<usize> {
        self.parts.len().checked_sub(1)
    }

    /// Takes a part read for [`want`](Self::want). A part no longer wanted is kept if it fits.
    /// A file that only grew since the parts before, as a log that is being written, did not
    /// change: it goes on past what was its end.
    pub fn take(&mut self, part: Part) -> Taken {
        let again = !part.want.new && !part.want.after_feed;
        let known = self.parts.at(part.want.offset).filter(|_| again);
        let same = known.is_none_or(|index| {
            let old = self.parts[index];
            old.len == part.len
                || (part.stopped
                    && part.len < old.len
                    && part.lines.len() < old.lines + usize::from(part.open))
        });
        // A stopped jump still owns its last fragment unless a move superseded it.
        // Check before updating the size: a larger file has its end elsewhere.
        let jump = part.want.new && part.want.after_feed;
        let (goal, pull) = self.stopped.unwrap_or((self.goal, self.pull));
        let superseded = jump && self.request(goal, pull) != Some(part.want);
        let other = self.stamp.filter(|&stamp| stamp != part.stamp);
        let grew = other.is_some_and(|stamp| stamp.size < part.stamp.size && stamp.size.is_some());
        if !same || (other.is_some() && !grew) {
            self.reload_keeping_top();
            return Taken::Changed;
        }
        if grew {
            self.parts.grew();
        }
        self.stamp = Some(part.stamp);
        self.parts.set_size(part.stamp.size);
        if part.offset == 0 {
            // A shorter reread can stop before a NUL we already saw.
            self.binary = Some(part.binary || self.binary == Some(true));
        }
        if superseded {
            return Taken::Read;
        }
        // The last fragment may already contain the requested position. Keep the stop in effect.
        (self.goal, self.pull) = (goal, pull);
        if !again {
            self.take_new(part, jump);
        } else if let Some(index) = known
            && !self.parts.held().contains(&index)
            && self.serves(index)
        {
            let prefix = part.len < self.parts[index].len;
            let gap = prefix && self.goal.is_none() && self.parts.precedes(index);
            if prefix {
                self.parts.split(index, part.known());
            }
            // A prefix read while scrolling back may have a gap before the text on screen.
            if !gap {
                self.place(index, part);
            }
        }
        self.settle();
        if self.stopped.is_some() {
            self.stop();
        }
        // A short final part still needs the one before it. Read-ahead can run behind the view.
        if self.previous.is_some() && self.want().is_none_or(|want| want.ahead) {
            self.previous = None;
        }
        Taken::Read
    }

    /// Takes a part that was not known.
    fn take_new(&mut self, part: Part, jump: bool) {
        let want = part.want;
        self.add(part, jump);
        // A jump that came to nothing, or to a part without the byte it went to, which lies in
        // the line the part starts after, would be asked for again, for ever.
        if jump && self.want() == Some(want) {
            self.goal = None;
        }
    }

    /// Notes a part that was not known among the others, and holds its lines if they are
    /// wanted on screen: always those of a `jump`.
    fn add(&mut self, part: Part, jump: bool) {
        // Not even that of an empty file: once it grows, its first part would be another at 0.
        if part.is_empty() {
            let next = part.want.new && !part.want.after_feed;
            if next && part.end && part.offset == self.parts.last_end() {
                self.parts.ends();
            }
            if matches!(self.state, State::Loading(_)) {
                // Stopped before a line came.
                self.state = State::Text {
                    lines: Vec::new(),
                    whole_lines: part.whole_lines,
                    paint: Vec::new(),
                };
            }
            return;
        }
        let Some(index) = self.parts.add(part.known(), part.want, part.end) else {
            return;
        };
        let start = match self.state {
            State::Loading(Some((offset, line))) if part.offset == offset => Some(line),
            _ => None,
        };
        self.parts.number_apart(start.or(part.first_line));
        // Parts on the way to a line are only counted, except the last one delivered on Cancel.
        if matches!(self.state, State::Loading(_))
            || jump
            || self.stopped.is_some()
            || self.serves(index)
        {
            self.place(index, part);
            if start.is_some() {
                self.top.1 = usize::from(self.divider_before(0));
            }
        }
    }

    /// Stops wanting parts until the next move, or until it resumes.
    pub fn stop(&mut self) {
        self.stopped = Some((self.goal.take(), self.pull.take()));
    }

    /// Wants again what it wanted when it stopped, unless it moved since.
    pub fn resume(&mut self) {
        if let Some((goal, pull)) = self.stopped.take() {
            self.goal = goal;
            self.pull = pull;
        }
    }

    /// Show `old` until this view is ready. Several quick switches keep just one readable view.
    /// Returns whether there was one to keep.
    pub fn keep_visible(&mut self, mut old: Self) -> bool {
        old.release_bar();
        self.page = old.page;
        self.width = old.width;
        self.previous = if old.loading() {
            old.previous
        } else {
            Some(Box::new(old))
        };
        self.previous.is_some()
    }

    /// Reads the file again, keeping the end on screen if it was visible, even if the file grew.
    pub fn reload(&mut self) {
        let end = self.at_file_end() && !self.streaming && self.bottom() == self.end();
        self.reload_to(end);
    }

    /// Keeps the top line after editing or replacing a comparison, even if the end was visible.
    pub fn reload_keeping_top(&mut self) {
        self.reload_to(false);
    }

    fn reload_to(&mut self, keep_end: bool) {
        if matches!(self.state, State::Loading(_)) {
            return;
        }
        let next = Self {
            goal: Some(self.reload_goal(keep_end)),
            following: self.following,
            column: self.column,
            wrap: self.wrap,
            ..Self::new(self.title.clone(), self.sizes)
        };
        let previous = std::mem::replace(self, next);
        self.keep_visible(previous);
    }

    /// Restores the last readable text if a reload has not yet replaced it. The read or poll
    /// that prompted the reload must not immediately trigger another one.
    pub fn cancel_reload(&mut self) {
        if let Some(previous) = self.previous.take() {
            *self = *previous;
            self.follow(false);
            self.stop();
        }
    }

    /// Whether the file is binary, as its start tells ([`noc_text::is_binary`]); `None` until
    /// its start is read.
    pub fn binary(&self) -> Option<bool> {
        self.binary
    }

    /// The size the file reported when a part of it was read last, if it reports one.
    pub fn size(&self) -> Option<u64> {
        self.stamp.and_then(|stamp| stamp.size)
    }

    /// The line of the file at the top of the screen, from 0; `None` while it loads, and where
    /// the lines on screen have no numbers, after a jump.
    pub fn line(&self) -> Option<usize> {
        let first = match &self.state {
            State::Loading(_) => return None,
            State::Rows(window) => window.range.start,
            State::Text { .. } => self.parts.first_line()?,
        };
        Some(first + self.top.0)
    }

    /// Supply the available line count and, on a switch, the new top row. A reload already
    /// has a target. Look up its exact offset only when the batch containing it arrives.
    pub fn set_lines(
        &mut self,
        lines: usize,
        top: Option<usize>,
        offset: impl FnOnce(usize) -> u64,
    ) {
        self.parts.total = Some(lines);
        if let Some(row) = top {
            self.goal = Some(if row == lines {
                Goal::End
            } else {
                Goal::Line(row)
            });
        }
        if let Some(Goal::Line(line)) = self.goal
            && line < lines
            && let byte = offset(line)
            && byte > self.near()
        {
            self.goal = None;
            self.pull = None;
            self.state = State::Loading(Some((byte, line)));
        }
    }

    /// While waiting for a later batch, show the available end without reading the whole gap.
    fn available_goal(&self, goal: Goal) -> Goal {
        match goal {
            Goal::Line(line) if self.parts.total.is_some_and(|lines| line >= lines) => Goal::End,
            _ => goal,
        }
    }

    /// Whether it follows the end of the file as the file grows.
    pub fn following(&self) -> bool {
        self.following
    }

    /// Whether it wraps long lines, rather than cutting them.
    pub fn wraps(&self) -> bool {
        self.wrap
    }

    /// More complete lines or linked rows are available, up to `size` bytes. Read on where the
    /// screen has room, keeping its position. `None` marks the stream complete.
    pub fn stream(&mut self, size: Option<u64>) {
        self.streaming = size.is_some();
        let Some(size) = size else {
            // A shorter replacement may never reach the line requested on reload.
            self.reach();
            return;
        };
        if self.at_file_end()
            && self.goal.is_none()
            && self.pull.is_none()
            && (size <= self.sizes.part || self.bottom() == self.end())
        {
            self.pull = Some(Pull::Forward(0));
        }
        self.parts.grew();
        self.parts.set_size(Some(size));
        if let Some(stamp) = &mut self.stamp {
            stamp.size = Some(size);
        }
    }

    /// Extend a linked document, optionally separating the groups with a rule. Release the
    /// window's reference during the append so the earlier rows stay in place.
    pub fn append_rows(&mut self, document: &mut Arc<Rows>, tail: Rows, divider: bool) {
        let held = match &mut self.state {
            State::Rows(window) if Arc::ptr_eq(&window.document, document) => {
                window.document = Arc::default();
                Some(window)
            }
            _ => None,
        };
        let wider = Arc::make_mut(document).append(tail, divider);
        if let Some(window) = held {
            window.document = Arc::clone(document);
            if wider {
                self.lines_changed(Change::All);
            }
        }
    }

    /// Follows the end of the file as it grows, as `tail -f` and less's `F` do, from there; or
    /// stops. A move away from the end stops it too. The app tells it how the file is now with
    /// [`check`](Self::check).
    pub fn follow(&mut self, on: bool) {
        self.following = on;
        if on {
            self.stopped = None;
            self.scroll(Motion::End);
        }
    }

    /// Takes the file as it is now, `stamp`, while it follows it: one that only grew is read on
    /// from what was its end, or read again where its last line had no line feed, as what was
    /// added goes on with that line; one that changed otherwise is read again. Either way to
    /// its end.
    pub fn check(&mut self, stamp: Stamp) -> Checked {
        let Some(known) = self.stamp.filter(|_| self.following && !self.loading()) else {
            return Checked::Same;
        };
        if known == stamp {
            return Checked::Same;
        }
        let grew = matches!((known.size, stamp.size), (Some(old), Some(new)) if new > old);
        if !grew {
            self.reload();
            return Checked::Changed;
        }
        if self.parts.ends_open() {
            self.reload();
        } else {
            self.parts.grew();
            self.go_to(Goal::End);
        }
        Checked::Grew
    }

    /// Where to return after a reload, even if the file changed on the way there.
    fn reload_goal(&self, keep_end: bool) -> Goal {
        if self.following {
            return Goal::End;
        }
        if let Some(goal) = self.goal {
            return goal;
        }
        if keep_end {
            return Goal::End;
        }
        if let Some(line) = self.line() {
            return Goal::Line(line);
        }
        // A byte estimated from the average line length can land inside the line we want.
        match self.parts.held_part(self.top.0) {
            Some((part, skip)) => Goal::Byte {
                offset: part.offset,
                skip: Some(skip),
            },
            None => Goal::Byte {
                offset: self.parts.byte_at(self.top.0),
                skip: Some(0),
            },
        }
    }

    /// Forgets the rows of the whole text, and moves what is kept of each line with it.
    fn lines_changed(&mut self, change: Change) {
        if !matches!(change, Change::After) {
            self.measured = None;
        }
        for (_, rows) in self.wrapped.get_mut() {
            rows.change(change);
        }
        self.columns.get_mut().change(change);
    }

    /// Whether the file ends with the held parts.
    fn at_file_end(&self) -> bool {
        self.parts.ended() && self.parts.held().end == self.parts.len()
    }

    fn whole_lines(&self) -> bool {
        matches!(
            self.state,
            State::Rows(_)
                | State::Text {
                    whole_lines: true,
                    ..
                }
        )
    }

    /// Whether the lines of known part `index`, just read, are to be held: it has the goal,
    /// or is the last when the file ends before it; or it goes on from the held parts, unless
    /// it is on the way to a line or a byte, where the parts are only counted.
    fn serves(&self, index: usize) -> bool {
        let last = self.parts.ended() && index + 1 == self.parts.len();
        let joins =
            self.parts.held().is_empty() || self.parts.follows(index) || self.parts.precedes(index);
        let goal = self.goal.filter(|_| self.pull.is_none());
        match goal.map(|goal| self.available_goal(goal)) {
            None => joins,
            Some(Goal::Start) => self.parts[index].offset == 0,
            Some(Goal::Line(line) | Goal::Thumb(line, _)) => match self.parts.part_of_line(line) {
                Some(at) => at == index,
                None => last && self.parts.all_known(),
            },
            Some(Goal::Byte { offset, .. }) => match self.parts.part_of_byte(offset) {
                Some(at) => at == index,
                None => last && offset >= self.parts.last_end(),
            },
            Some(Goal::End) => last || joins,
        }
    }

    /// Holds the lines of known part `index`, and how they look: after the held parts, before
    /// them, or in their place.
    fn place(&mut self, index: usize, part: Part) {
        let held = self.parts.held();
        let (follows, precedes) = (self.parts.follows(index), self.parts.precedes(index));
        let count = self.parts[index].lines;
        let change = match (&mut self.state, part.rows) {
            (State::Rows(window), Some(new)) if follows => {
                window.range.end = new.range.end;
                Change::After
            }
            (State::Rows(window), Some(new)) if precedes => {
                window.range.start = new.range.start;
                Change::Before(count)
            }
            (_, Some(window)) => {
                self.state = State::Rows(window);
                Change::All
            }
            (State::Text { lines, paint, .. }, None) if follows => {
                lines.extend(part.lines);
                paint.extend(part.paint);
                Change::After
            }
            (State::Text { lines, paint, .. }, None) if precedes => {
                lines.splice(0..0, part.lines);
                paint.splice(0..0, part.paint);
                Change::Before(count)
            }
            (_, None) => {
                self.state = State::Text {
                    lines: part.lines,
                    whole_lines: part.whole_lines,
                    paint: part.paint,
                };
                Change::All
            }
        };
        match change {
            Change::After => self.parts.set_held(held.start..index + 1),
            Change::Before(count) => {
                self.top.0 += count;
                self.parts.set_held(index..held.end);
            }
            _ => {
                self.top = (0, 0);
                self.parts.set_held(index..index + 1);
            }
        }
        self.lines_changed(change);
        if let Some(pull @ (Pull::Back(1..) | Pull::Forward(1..))) = self.pull {
            self.move_rows(pull);
        }
    }

    /// After a part was taken: goes to the goal if it is held now, lets go of parts beyond
    /// the window, and stops pulling once the screen is filled.
    fn settle(&mut self) {
        self.reach();
        // Keep the last available lines in view when Cancel stops short of a distant target.
        if self.stopped.is_some() && self.goal.is_some() && self.parts.held_bytes() > self.window()
        {
            self.top = self.last_top().min(self.last_row());
        }
        self.trim();
        self.stop_at_edge();
    }

    fn stop_at_edge(&mut self) {
        self.pull = self.pull.filter(|pull| match pull {
            Pull::Forward(_) => self.bottom() == self.end() && self.parts.more_after(),
            Pull::Back(_) => self.top == (0, 0) && self.parts.more_before(),
        });
    }

    fn reach(&mut self) {
        if let Some(goal) = self.goal {
            let available = self.available_goal(goal);
            self.reach_goal(available);
            if self.streaming && available != goal {
                self.goal = Some(goal);
            }
        }
        // A diff part may hold just one line. Keep the requested position while filling the
        // screen, reading back only when the text really ends or the reader asked for its end.
        if !self.whole_lines() || self.goal.is_some() || self.stopped.is_some() {
            return;
        }
        if !self.at_file_end() {
            if self.pull.is_none() && self.bottom() == self.end() {
                self.pull = Some(Pull::Forward(0));
            }
        } else if !self.streaming {
            self.top = self.top.min(self.last_top());
            self.fill_above();
        }
    }

    fn fill_above(&mut self) {
        if self.top == (0, 0) && !matches!(self.pull, Some(Pull::Back(1..))) {
            self.pull = (self.parts.more_before() && self.short()).then_some(Pull::Back(0));
        }
    }

    /// Goes to the goal, if the part with it is held.
    fn reach_goal(&mut self, goal: Goal) {
        let held = self.parts.held();
        let at_end = self.at_file_end();
        let line = match goal {
            Goal::Start => self.parts.at(0).filter(|at| held.contains(at)).map(|_| 0),
            Goal::Line(line) | Goal::Thumb(line, _) => match self.parts.part_of_line(line) {
                Some(index) if held.contains(&index) => self
                    .parts
                    .first_line()
                    .map(|first| line.saturating_sub(first)),
                None if at_end && self.parts.all_known() => Some(usize::MAX),
                _ => None,
            },
            Goal::Byte { offset, skip } => match self.parts.part_of_byte(offset) {
                Some(index) if held.contains(&index) => {
                    if let State::Rows(window) = &self.state {
                        Some(window.document.row_at(offset) - window.range.start)
                    } else {
                        let line = self
                            .parts
                            .held_line_at(index, offset)
                            .saturating_add(skip.unwrap_or(0));
                        if line >= self.len() && (self.streaming || (self.whole_lines() && !at_end))
                        {
                            // A part or batch can end partway through the lines to skip on reload.
                            self.goal = Some(Goal::Byte {
                                offset: self.parts.byte_at(self.len()),
                                skip: Some(line - self.len()),
                            });
                            Some(usize::MAX)
                        } else {
                            Some(line.min(self.len().saturating_sub(1)))
                        }
                    }
                }
                None if at_end && offset >= self.parts.last_end() => Some(usize::MAX),
                _ => None,
            },
            Goal::End if !at_end => {
                // Show (MORE) while the jump or the next part is still on its way.
                self.top = self.last_top();
                return;
            }
            Goal::End => Some(usize::MAX),
        };
        let Some(line) = line else {
            return;
        };
        let (line, row) = match goal {
            Goal::Line(_) => (line, usize::from(self.divider_before(line))),
            Goal::Thumb(_, fraction) if line < self.len() => self.pair_at(line, fraction),
            Goal::Byte { offset, skip: None } if self.whole_lines() && line < self.len() => {
                (line, self.drag_row(line, offset))
            }
            _ => (line, 0),
        };
        let partial = self.streaming || (!at_end && (self.stopped.is_some() || self.whole_lines()));
        let restoring = self.previous.is_some() && matches!(goal, Goal::Byte { .. });
        if partial && matches!(goal, Goal::Line(_) | Goal::Thumb(..) | Goal::Byte { .. }) {
            if line == usize::MAX {
                // This is only the end of the available batch. A scroll can supersede the
                // original request before its line arrives.
                self.top = self.last_top();
                if self.streaming && at_end && self.whole_lines() {
                    self.fill_above();
                }
                return;
            }
            self.top = (line, row);
        } else if restoring && !at_end {
            // A reloaded top line may need rows from the next part to fill the screen.
            self.top = (line, row);
            self.pull = Some(Pull::Forward(0));
        } else {
            self.top = (line, row).min(self.last_top());
        }
        if goal == Goal::Start {
            self.column = 0;
        } else if at_end && (goal == Goal::End || (restoring && !self.streaming)) {
            // A jump or a reload of a shorter file may leave too few lines above the end.
            self.pull = (self.parts.more_before() && self.short()).then_some(Pull::Back(0));
            // Keep the end goal until the page is full. An ordinary scroll can also read back.
            if self.streaming && self.pull.is_some() {
                return;
            }
        }
        self.goal = None;
    }

    /// Whether the held text and the line that ends it leave rows of the screen empty.
    fn short(&self) -> bool {
        self.page >= 2 && self.after((0, 0), self.page - 2) == self.end()
    }

    /// Lets go of held parts while they take more than the window: those off screen, on the
    /// side away from it, and never the one a scroll past the held parts just read, which it
    /// would ask for again, for ever.
    fn trim(&mut self) {
        let window = self.window();
        loop {
            let held = self.parts.held();
            if held.len() < 2 || self.parts.held_bytes() <= window {
                return;
            }
            let front = self.parts[held.start].lines;
            let back = self.parts[held.end - 1].lines;
            let bottom = self.bottom().0;
            let change = if self.top.0 >= front && !matches!(self.pull, Some(Pull::Back(_))) {
                match &mut self.state {
                    State::Loading(_) => return,
                    State::Rows(window) => window.range.start += front,
                    State::Text { lines, paint, .. } => {
                        lines.drain(..front);
                        paint.drain(..front.min(paint.len()));
                    }
                }
                self.top.0 -= front;
                self.parts.set_held(held.start + 1..held.end);
                Change::FirstWent(front)
            } else if bottom + back < self.len() && !matches!(self.pull, Some(Pull::Forward(_))) {
                let keep = self.len() - back;
                match &mut self.state {
                    State::Loading(_) => return,
                    State::Rows(window) => window.range.end -= back,
                    State::Text { lines, paint, .. } => {
                        lines.truncate(keep);
                        paint.truncate(keep);
                    }
                }
                self.parts.set_held(held.start..held.end - 1);
                Change::RestWent(keep)
            } else {
                return;
            };
            self.lines_changed(change);
        }
    }

    /// Goes to `goal`, at once if the part with it is held, else once it is read.
    fn go_to(&mut self, goal: Goal) {
        self.pull = None;
        self.goal = Some(goal);
        if !matches!(self.state, State::Loading(_)) {
            self.reach();
        }
    }

    /// Scrolls, or switches wrapping. A move away from the end stops following the file.
    pub fn handle(&mut self, command: Command) {
        // The scroll bar and rows still on screen belong to a different document.
        if self.previous.is_some() && !matches!(command, Command::Top(_) | Command::ToggleWrap) {
            return;
        }
        if !matches!(command, Command::Bar(_)) {
            self.release_bar();
        }
        if matches!(
            command,
            Command::Scroll(_) | Command::Top(_) | Command::Bar(_)
        ) {
            self.stopped = None;
        }
        let leaves = match command {
            Command::Scroll(motion) => {
                matches!(motion.step(self.page), Step::Back(_) | Step::Start)
            }
            Command::Top(_) | Command::Bar(_) => true,
            _ => false,
        };
        if leaves {
            self.following = false;
        }
        match command {
            Command::Scroll(motion) => self.scroll(motion),
            Command::Top(line) => self.go_to(Goal::Line(line)),
            Command::Bar(position) => self.drag_bar(position),
            Command::Left => self.column = self.column.saturating_sub(1),
            Command::ToggleWrap => {
                self.wrap.toggle();
                if self.top.1 > 0 {
                    self.top.1 = self.text_rows(self.top.0).start;
                }
                self.column = 0;
                if self.whole_lines() {
                    self.reach();
                }
            }
            // Wrapped lines hold still sideways, as in vim.
            _ if self.wrap => {}
            Command::Right => self.go_right(1),
            Command::ScrollLeft(count) => self.column = self.column.saturating_sub(count),
            Command::ScrollRight(count) => self.go_right(count),
            Command::HalfLeft(count) => {
                self.column = self
                    .column
                    .saturating_sub(count.saturating_mul(self.half_width()));
            }
            Command::HalfRight(count) => self.go_right(count.saturating_mul(self.half_width())),
            Command::ScrollStart => self.column = 0,
            Command::ScrollEnd => self.column = self.last_column(),
        }
    }

    fn len(&self) -> usize {
        match &self.state {
            State::Text { lines, .. } => lines.len(),
            State::Rows(window) => window.range.len(),
            State::Loading(_) => 0,
        }
    }

    fn row(&self, index: usize) -> Option<&Row> {
        match &self.state {
            State::Rows(window) => window.rows().get(index),
            _ => None,
        }
    }

    /// A divider at either edge can leave its text just outside the view.
    fn visible_unwrapped(&self) -> Range<usize> {
        let (first, top) = self.top;
        let (last, bottom) = self.bottom();
        let start = first + usize::from(top >= self.text_rows(first).end);
        let end = last + usize::from(bottom >= self.text_rows(last).start);
        start..end.min(self.len())
    }

    /// Half a text column, excluding the fixed parts of paired lines.
    fn half_width(&self) -> usize {
        self.visible_unwrapped()
            .filter_map(|index| match self.row(index)? {
                Row::Pair {
                    gutter, heading, ..
                } => Some(geometry(self.width, *gutter, *heading).0[0]),
                Row::Full { .. } => None,
            })
            .min()
            .unwrap_or(self.width)
            / 2
    }

    /// What scrolls, and the room it has. A full-width line uses only the first stretch.
    fn stretches(&self, index: usize) -> [Stretch<'_>; 2] {
        let full = match self.row(index) {
            Some(Row::Pair {
                cells,
                gutter,
                heading,
                ..
            }) => {
                let (rooms, _) = geometry(self.width, *gutter, *heading);
                return [0, 1].map(|i| {
                    cells[i]
                        .as_ref()
                        .map_or_else(Stretch::default, |cell| Stretch::cell(cell, rooms[i]))
                });
            }
            Some(Row::Full { cell, .. }) => Stretch::cell(cell, self.width),
            None => match &self.state {
                State::Text { lines, paint, .. } => Stretch {
                    text: &lines[index],
                    paint: paint.get(index),
                    suffix: None,
                    room: self.width,
                },
                _ => Stretch::default(),
            },
        };
        [full, Stretch::default()]
    }

    /// The cells of line `index`, counted once while it is among the last ones cut; `None` for
    /// a line short enough to count each time.
    fn columns(&self, index: usize) -> Option<Rc<[Columns]>> {
        let stretches = self.stretches(index);
        if stretches.iter().all(|s| s.text.len() <= LONG_LINE) {
            return None;
        }
        let mut columns = self.columns.borrow_mut();
        Some(columns.get(index, || stretches.map(|s| Columns::of(s.text)).into()))
    }

    /// How far the lines can scroll left: until the end of the longest line on screen is at the
    /// right edge, as `ze` puts it, so that scrolling never leaves the screen empty.
    fn last_column(&self) -> usize {
        let mut last = 0;
        for index in self.visible_unwrapped() {
            let columns = self.columns(index);
            for (side, stretch) in self.stretches(index).into_iter().enumerate() {
                if stretch.room == 0 {
                    continue;
                }
                let cells = columns
                    .as_ref()
                    .map_or_else(|| width(stretch.text), |c| c[side].width());
                last = last.max(cells.saturating_sub(stretch.room));
            }
        }
        last
    }

    /// `count` columns right, as vim's `zl`, but no further than [`Self::last_column`].
    fn go_right(&mut self, count: usize) {
        self.column = self.column.saturating_add(count).min(self.last_column());
    }

    fn divider_before(&self, index: usize) -> bool {
        match &self.state {
            State::Text { paint, .. } => paint.get(index).is_some_and(|line| line.divider),
            State::Rows(_) | State::Loading(_) => false,
        }
    }

    fn divider_after(&self, index: usize) -> bool {
        matches!(
            self.row(index),
            Some(Row::Pair { closing: true, .. } | Row::Full { closing: true, .. })
        )
    }

    /// Screen rows occupied by text within a logical row, excluding dividers.
    fn text_rows(&self, index: usize) -> Range<usize> {
        let first = usize::from(self.divider_before(index));
        let count = self
            .row_starts(index)
            .map_or(1, |starts| starts[0].len().max(starts[1].len()));
        first..first + count
    }

    /// Dividers scroll with the group without adding logical lines.
    fn rows_of(&self, index: usize) -> usize {
        self.text_rows(index).end + usize::from(self.divider_after(index))
    }

    /// Where the rows of line `index` start, wrapped; `None` for a line of one row however it
    /// wraps. A line wraps once for each width, while it is among the last ones wrapped.
    fn row_starts(&self, index: usize) -> Option<Rc<Starts>> {
        if !self.wrap || index >= self.len() {
            return None;
        }
        let stretches = self.stretches(index);
        // No cell takes less than a byte.
        if stretches.iter().all(|s| s.text.len() <= s.room) {
            return None;
        }
        let mut wrapped = self.wrapped.borrow_mut();
        if wrapped[0].0 != self.width {
            wrapped.swap(0, 1);
            if wrapped[0].0 != self.width {
                wrapped[0] = (self.width, Kept::default());
            }
        }
        Some(wrapped[0].1.get(index, || {
            let starts = if matches!(self.state, State::Rows(_)) {
                stretches.map(|s| column_starts(s.text, s.room, continued(s.room)))
            } else {
                let first = row_starts(stretches[0].text, self.width, continued(self.width));
                [first, Vec::new()]
            };
            Rc::new(starts)
        }))
    }

    /// The position `count` rows after `from`, or the end of the text.
    fn after(&self, (mut line, mut row): (usize, usize), count: usize) -> (usize, usize) {
        let lines = self.len();
        for _ in 0..count {
            if row + 1 < self.rows_of(line) {
                row += 1;
            } else if line < lines {
                (line, row) = (line + 1, 0);
            } else {
                break;
            }
        }
        (line, row)
    }

    /// The position `count` rows before `from`, or the first one.
    fn before(&self, (mut line, mut row): (usize, usize), count: usize) -> (usize, usize) {
        for _ in 0..count {
            if row > 0 {
                row -= 1;
            } else if line > 0 {
                line -= 1;
                row = self.rows_of(line) - 1;
            } else {
                break;
            }
        }
        (line, row)
    }

    /// The position of the line that marks the end of the text, after its last line.
    fn end(&self) -> (usize, usize) {
        (self.len(), 0)
    }

    /// The position of the last row of the text, before the line that marks its end.
    fn last_row(&self) -> (usize, usize) {
        match self.len().checked_sub(1) {
            Some(last) => (last, self.rows_of(last) - 1),
            None => (0, 0),
        }
    }

    /// Count wraps and dividers once per width, not on every frame.
    fn total_rows(&mut self) -> usize {
        let State::Text { lines, paint, .. } = &self.state else {
            return self.len();
        };
        if !self.wrap && paint.is_empty() {
            return lines.len();
        }
        let width = if self.wrap { self.width } else { 0 };
        let (rows, _, first) = self
            .measured
            .filter(|&(_, counted, _)| counted == width)
            .unwrap_or_default();
        if first == lines.len() {
            return rows;
        }
        let text = if self.wrap {
            rows_of_lines(&lines[first..], width, continued(width))
        } else {
            lines.len() - first
        };
        let rows = rows + text + paint.iter().skip(first).filter(|line| line.divider).count();
        self.measured = Some((rows, width, lines.len()));
        rows
    }

    /// The top that shows the end of the text at the bottom of the screen.
    fn last_top(&self) -> (usize, usize) {
        self.before(self.end(), self.page.saturating_sub(1))
    }

    /// The last position on screen.
    fn bottom(&self) -> (usize, usize) {
        self.after(self.top, self.page.saturating_sub(1))
    }

    /// A comparison reads synchronously, so a page or wheel step can cross several parts.
    fn move_rows(&mut self, pull: Pull) {
        self.pull = Some(match pull {
            Pull::Back(mut rows) => {
                while rows > 0 && self.top != (0, 0) {
                    self.top = self.before(self.top, 1);
                    rows -= 1;
                }
                Pull::Back(if self.whole_lines() { rows } else { 0 })
            }
            Pull::Forward(mut rows) => {
                let last = self.last_top();
                while rows > 0 && self.top < last {
                    self.top = self.after(self.top, 1);
                    rows -= 1;
                }
                Pull::Forward(if self.whole_lines() { rows } else { 0 })
            }
        });
    }

    /// Scrolls within the held parts; past them, asks for the next part that way. The start
    /// and the end are those of the file, whatever is held.
    fn scroll(&mut self, motion: Motion) {
        self.goal = None;
        let pending = self.pull.take();
        match motion.step(self.page) {
            Step::Back(count) => {
                // A wheel step can send several motions before the next read.
                let count = match pending {
                    Some(Pull::Back(rows)) => count.saturating_add(rows),
                    _ => count,
                };
                self.move_rows(Pull::Back(count));
                self.stop_at_edge();
            }
            Step::On(count) => {
                let count = match pending {
                    Some(Pull::Forward(rows)) => count.saturating_add(rows),
                    _ => count,
                };
                self.move_rows(Pull::Forward(count));
                self.stop_at_edge();
            }
            Step::Start => {
                self.column = 0;
                self.top = (0, 0);
                if self.parts.more_before() {
                    self.goal = Some(Goal::Start);
                }
            }
            Step::End => self.go_to(Goal::End),
        }
    }

    /// Measuring a page in lines takes counting the rows of every line held.
    fn bar_units(&self) -> BarUnits {
        if self.drag.is_some() || !self.parts.whole() {
            BarUnits::Bytes
        } else if matches!(self.state, State::Rows(_)) {
            BarUnits::Pairs
        } else if self.parts.held_bytes() <= AT_ONCE {
            BarUnits::Lines
        } else {
            BarUnits::Bytes
        }
    }

    fn drag_bar(&mut self, position: usize) {
        let units = match self.bar {
            Some((_, units)) if self.whole_lines() => units,
            _ => self.bar_units(),
        };
        self.goal = None;
        match units {
            // The first part may have left the window since this bar was drawn.
            BarUnits::Pairs if self.parts.more_before() => {
                self.go_to(Goal::Thumb(position / ROW_UNITS, position % ROW_UNITS));
            }
            BarUnits::Lines if self.parts.more_before() => self.go_to(Goal::Thumb(position, 0)),
            BarUnits::Pairs => {
                let last = self.before(self.last_row(), self.page.saturating_sub(1));
                self.top = if position >= self.pair_units(last) {
                    last
                } else {
                    self.pair_at(position / ROW_UNITS, position % ROW_UNITS)
                };
            }
            BarUnits::Lines => self.top = (position, 0).min(self.last_top()),
            BarUnits::Bytes => {
                if self.drag.is_none() {
                    self.grab_bar();
                }
                if let Some((total, page, _)) = self.drag {
                    self.drag = Some((total, page, position));
                    // The final page can span fewer bytes than the one we dragged from.
                    if position == total - page {
                        self.go_to(Goal::End);
                        return;
                    }
                }
                self.go_to(Goal::Byte {
                    offset: u64::try_from(position).unwrap_or(u64::MAX),
                    skip: None,
                });
            }
        }
    }

    fn line_byte(&self, line: usize) -> usize {
        let byte = match &self.state {
            State::Rows(window) => window.document.offset(window.range.start + line),
            _ => self.parts.byte_at(line),
        };
        usize::try_from(byte).unwrap_or(usize::MAX)
    }

    /// Invert the fraction in `thumb_in_bytes`. The dragged byte is a lower bound.
    fn drag_row(&self, line: usize, offset: u64) -> usize {
        let start = self.line_byte(line);
        let bytes = self.line_byte(line + 1) - start;
        let rows = self.rows_of(line);
        let at = usize::try_from(offset).unwrap_or(usize::MAX);
        at.saturating_sub(start)
            .saturating_mul(rows)
            .div_ceil(bytes.max(1))
            .min(rows - 1)
    }

    fn pair_units(&self, (line, row): (usize, usize)) -> usize {
        let fraction = (row * ROW_UNITS).div_ceil(self.rows_of(line));
        line * ROW_UNITS + fraction.min(ROW_UNITS - 1)
    }

    fn pair_at(&self, line: usize, fraction: usize) -> (usize, usize) {
        if fraction == 0 {
            return (line, 0);
        }
        // Bar::dragged gives a lower bound. Take the first screen row whose rounded-up
        // fraction reaches it, even when that is the start of the next pair.
        let height = self.rows_of(line);
        let row = (fraction - 1) * height / ROW_UNITS + 1;
        if row == height {
            (line + 1, 0)
        } else {
            (line, row)
        }
    }

    /// Whether it still waits for the first view of the file or its replacement.
    pub fn loading(&self) -> bool {
        matches!(self.state, State::Loading(_)) || self.previous.is_some()
    }

    /// A message in place of empty output needs neither a position nor an end marker.
    fn shows_text(&self, styles: &Styles) -> bool {
        !(self.loading() || styles.notice_rows > 0 && self.size() == Some(0))
    }

    /// Let the caller supply any extra parts of an in-memory comparison before drawing a
    /// larger screen. Once the whole comparison is held, rendering alone handles the resize.
    pub fn resize(&mut self, area: Rect, notice_rows: u16) {
        if area.height >= 2 && area.width > 0 && !self.parts.whole() && self.whole_lines() {
            self.fit(area, notice_rows);
        }
    }

    fn fit(&mut self, area: Rect, notice_rows: u16) -> (Rect, bool) {
        let start = 1 + notice_rows.min(area.height - 1);
        let text_area = Rect::new(area.x, area.y + start, area.width, area.height - start);
        let old_size = (self.width, self.page);
        let old_text = (self.top.1 > 0).then(|| self.text_rows(self.top.0));
        self.width = usize::from(area.width);
        self.page = usize::from(text_area.height.max(1));
        // The scroll bar takes the last column when the text, without the line that ends it,
        // does not fit, wrapped narrower even less, or is not all of the file.
        let bar = area.width > 1
            && (!self.parts.whole() || self.after((0, 0), self.page - 1) < self.last_row());
        if bar {
            self.width -= 1;
        }
        if self.previous.is_some() {
            return (text_area, bar);
        }
        // A change of width can remove a wrap. Keep a continuation on text.
        if let Some(old) = old_text {
            self.top.1 = if self.top.1 == old.end {
                self.rows_of(self.top.0) - 1
            } else {
                let new = self.text_rows(self.top.0);
                (new.start + self.top.1 - old.start).min(new.end - 1)
            };
        }
        if old_size != (self.width, self.page) {
            self.release_bar();
            if self.whole_lines() && !self.parts.whole() {
                self.reach();
            }
        }
        // Keep (MORE) at the bottom across resizes until the jump reaches the file's end.
        if self.goal == Some(Goal::End) {
            self.top = self.last_top();
        } else if self.at_file_end() && (!self.streaming || self.top == self.end()) {
            // A taller or wider screen shows the text above rather than empty rows after its end.
            self.top = self.top.min(self.last_top());
        }
        (text_area, bar)
    }

    /// Draws the viewer over `area`: a title line, `icon` in front of the path, then the text.
    /// While it waits, it draws the last readable view, if any, with the app's dots as `icon`.
    /// `size` writes a number of bytes short, with its unit, in the formats of the
    /// region: where the screen is in a file after a jump, whose lines have no numbers. `pair`
    /// writes a part of a whole, as the app writes every one, such as `120/4,512`.
    pub fn render(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        styles: &Styles,
        icon: char,
        size: &dyn Fn(u64) -> String,
        pair: &dyn Fn(&str, &str) -> String,
    ) {
        self.bar = None;
        if area.height < 2 || area.width == 0 {
            return;
        }
        let (text_area, bar) = self.fit(area, styles.notice_rows);
        if let Some(previous) = &mut self.previous {
            previous.render(frame, area, styles, icon, size, pair);
            return;
        }
        // Other lines on screen, or a wider screen, may need less of the scroll. Wrapped lines
        // never scroll sideways, and need not be counted.
        if !self.wrap {
            self.column = self.column.min(self.last_column());
        }
        let row = |index: u16| Rect::new(area.x, area.y + index, area.width, 1);
        // Rows of text leave the scroll bar's column alone, which the end line's style would dim.
        let text_width = u16::try_from(self.width).unwrap_or(area.width);
        let text_row = |index: u16| Rect::new(area.x, area.y + index, text_width, 1);
        let header = self.header(usize::from(area.width), icon, styles, size, pair);
        frame.render_widget(header, row(0));
        frame.buffer_mut().set_style(text_area, styles.text);
        if text_area.is_empty() || !self.shows_text(styles) {
            return;
        }
        if bar {
            let column = Rect::new(area.right() - 1, text_area.y, 1, text_area.height);
            let units = self.bar_units();
            let thumb = self.thumb(units);
            self.bar = scrollbar::render(frame, column, thumb, styles.text, styles.bar)
                .map(|bar| (bar, units));
        }
        let mut position = self.top;
        for y in text_area.y - area.y..area.height {
            if position.0 >= self.len() {
                let label = self.end_text();
                let label_width = width(&label).min(self.width);
                // Give up the two strokes and one space on each side before cutting the label.
                let margin = ((self.width - label_width) / 2).min(3);
                let end = noc_text::rule(&label, label_width + 2 * margin, styles.line);
                let dim = styles.text.add_modifier(Modifier::DIM);
                let mark = styles.text.patch(styles.mark);
                let line = fitted_line(end, (dim, mark), styles.marks);
                frame.render_widget(line.centered(), text_row(y));
                // Apply the background last so the end line's text style cannot cover it.
                let tail = Rect::new(area.x, area.y + y, text_width, area.height - y);
                frame.buffer_mut().set_style(tail, styles.divider);
                break;
            }
            self.draw_row(frame, text_row(y), position, styles);
            let next = self.after(position, 1);
            if next == position {
                break;
            }
            position = next;
        }
    }

    fn draw_divider(frame: &mut Frame<'_>, area: Rect, styles: &Styles) {
        let buffer = frame.buffer_mut();
        let dim = styles.text.add_modifier(Modifier::DIM);
        for x in area.left()..area.right() {
            buffer[(x, area.y)].set_symbol(styles.line).set_style(dim);
        }
        buffer.set_style(area, styles.divider);
    }

    /// Give each side a rectangle of its own: a wide grapheme that does not fit at the edge
    /// cannot move the divider or the text beside it.
    fn draw_row(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        (index, mut row): (usize, usize),
        styles: &Styles,
    ) {
        let mut areas = [area, Rect::default()];
        let mut fills = areas;
        let pair = self.row(index);
        let divider = area.x + area.width.saturating_sub(1) / 2;
        if self.divider_before(index) || self.divider_after(index) {
            let text = self.text_rows(index);
            if !text.contains(&row) {
                Self::draw_divider(frame, area, styles);
                return;
            }
            row -= text.start;
        }
        let starts = self.row_starts(index);
        if let Some(Row::Pair {
            cells,
            gutter,
            heading,
            ..
        }) = pair
        {
            let (rooms, prefix) = geometry(self.width, *gutter, *heading);
            let prefix = u16::try_from(prefix).unwrap_or_default();
            let widths = rooms.map(|room| u16::try_from(room).unwrap_or_default());
            frame
                .buffer_mut()
                .set_style(Rect::new(divider, area.y, 1, 1), styles.divider);
            fills[0].width = divider - area.x;
            fills[1] = Rect::new(divider + 1, area.y, area.right() - divider - 1, 1);
            let origins = [area.x + prefix, area.right() - widths[1]];
            for side in 0..2 {
                let start = fills[side].x;
                let x = origins[side];
                areas[side] = Rect::new(x, area.y, widths[side], 1);
                let cell = cells[side].as_ref();
                let labeled = cell.filter(|cell| !cell.label.content.is_empty());
                // A blank line has a first row. Space below the shorter side does not.
                let on_line = row == 0 || starts.as_ref().is_some_and(|s| row < s[side].len());
                if labeled.is_some() {
                    fills[side] = if on_line {
                        Rect::new(x, area.y, fills[side].right() - x, 1)
                    } else {
                        Rect::default()
                    };
                }
                if prefix == 0 {
                    continue;
                }
                let buffer = frame.buffer_mut();
                buffer.set_style(Rect::new(start, area.y, x - start, 1), styles.divider);
                if *heading && row == 0 && prefix > 1 {
                    buffer.set_string(start, area.y, styles.branch, styles.guide);
                    continue;
                }
                let (vertical, guide) = if let Some(cell) = cell
                    && cell.heavy_guide
                    && on_line
                {
                    (styles.heavy_vertical, cell.label.style)
                } else {
                    (styles.vertical, styles.guide)
                };
                buffer[(start, area.y)].set_char(vertical).set_style(guide);
                if row == 0
                    && prefix > 1
                    && let Some(cell) = labeled
                {
                    let label = Line::from(cell.label.clone()).right_aligned();
                    frame.render_widget(label, Rect::new(start + 1, area.y, prefix - 2, 1));
                }
            }
        }
        self.draw_text(frame, areas, fills, (index, row), starts.as_deref(), styles);
    }

    fn draw_text(
        &self,
        frame: &mut Frame<'_>,
        areas: [Rect; 2],
        fills: [Rect; 2],
        (index, row): (usize, usize),
        starts: Option<&Starts>,
        styles: &Styles,
    ) {
        let columns = if self.wrap { None } else { self.columns(index) };
        for (side, stretch) in self.stretches(index).into_iter().enumerate() {
            if let Some(paint) = stretch.paint
                && paint.fill != Style::new()
            {
                frame.buffer_mut().set_style(fills[side], paint.fill);
            }
            if stretch.room == 0 {
                continue;
            }
            let mut spans = Vec::new();
            if self.wrap {
                let text = stretch.text;
                let range = starts.map_or(0..text.len(), |s| row_range(text, &s[side], row));
                // A shorter side may have ended, and a wide grapheme may need the whole row.
                if row > 0
                    && breaks(stretch.room)
                    && let Some((_, _, cells)) = noc_text::graphemes(&text[range.clone()]).next()
                    && cells < stretch.room
                {
                    spans.push(Span::styled(styles.marks.after, styles.mark));
                }
                push_painted(&mut spans, (text, range), stretch.paint, styles);
            } else {
                let marks = columns.as_ref().map(|c| &c[side]);
                self.push_cut(&mut spans, stretch, marks, styles);
            }
            let area = areas[side];
            frame.render_widget(Line::from(spans), area);
            if row == 0
                && let Some(suffix) = stretch.suffix
                && let Ok(len) = u16::try_from(suffix.width())
                && width(stretch.text) + usize::from(len) < stretch.room
            {
                frame.render_widget(suffix, Rect::new(area.right() - len, area.y, len, 1));
            }
        }
    }

    fn push_cut(
        &self,
        spans: &mut Vec<Span<'static>>,
        stretch: Stretch<'_>,
        columns: Option<&Columns>,
        styles: &Styles,
    ) {
        let (marks, mark) = (styles.marks, styles.mark);
        let text = stretch.text;
        let cells_wide = stretch.room;
        let cells = columns.map_or_else(|| width(text), Columns::width);
        let extends = cells > self.column + cells_wide;
        let precedes = self.column > 0 && cells > 0 && (cells_wide > 1 || !extends);
        let taken = usize::from(precedes) + usize::from(extends);
        let room = cells_wide.saturating_sub(taken);
        if precedes {
            spans.push(Span::styled(marks.before, mark));
        }
        let skip = self.column + usize::from(precedes);
        let (byte, before) = columns.map_or((0, 0), |columns| columns.before(skip));
        let (spaces, shown) = cut(&text[byte..], skip - before, room);
        let shown = byte + shown.start..byte + shown.end;
        if spaces > 0 {
            spans.push(Span::raw(" ".repeat(spaces)));
        }
        let gap = room.saturating_sub(spaces + width(&text[shown.clone()]));
        push_painted(spans, (text, shown), stretch.paint, styles);
        // A wide character that does not fit leaves a gap before the mark at the edge.
        if gap > 0 && extends {
            spans.push(Span::raw(" ".repeat(gap)));
        }
        if extends {
            spans.push(Span::styled(marks.after, mark));
        }
    }

    /// The line that marks the end of the text.
    fn end_text(&self) -> String {
        if self.at_file_end() && !self.streaming {
            fl!("viewer-mark-eof")
        } else {
            fl!("viewer-mark-more")
        }
    }

    /// For the scroll bar, without the line that ends the text, so that the bar reaches its
    /// bottom with the last line as the percentage reaches 100: how many, how many show, and
    /// the first on screen. The thumb goes in lines of the file, from the first to the one on
    /// top when the last shows at the bottom, where it holds still, the end line shown too or
    /// not. Its length is the share of the rows of the whole text that show, so that it keeps
    /// it however many lines wrapped lines leave on screen.
    fn thumb(&mut self, units: BarUnits) -> (usize, usize, usize) {
        match units {
            BarUnits::Bytes => return self.drag.unwrap_or_else(|| self.thumb_in_bytes()),
            BarUnits::Pairs => {
                let total = self.len() * ROW_UNITS;
                let top = self.before(self.last_row(), self.page.saturating_sub(1));
                let last = self.pair_units(top);
                return (total, total - last, self.pair_units(self.top).min(last));
            }
            BarUnits::Lines => {}
        }
        let last_row = self.last_row();
        let last_top = self.before(last_row, self.page.saturating_sub(1)).0;
        let top = if self.bottom() >= last_row {
            last_top
        } else {
            self.top.0.min(last_top)
        };
        // The page, in lines, that gives the thumb `page` rows of the whole text over the
        // `last_top` lines it moves across: as many lines as rows, where none wraps.
        let others = self.total_rows().saturating_sub(self.page);
        let page = (self.page * last_top + others / 2)
            .checked_div(others)
            .unwrap_or(0)
            .max(1);
        (last_top + page, page, top)
    }

    /// The thumb in bytes of the file, as if the lines of each part were of one length: while
    /// only parts of the file are held, or too much to count its rows.
    fn thumb_in_bytes(&self) -> (usize, usize, usize) {
        let units = |bytes: u64| usize::try_from(bytes).unwrap_or(usize::MAX);
        if self.whole_lines() {
            // A wrapped line can be the entire part. Estimate just the fraction on screen.
            let at = |(line, row)| {
                let start = self.line_byte(line);
                if row == 0 {
                    return start;
                }
                let bytes = self.line_byte(line + 1) - start;
                start + bytes.saturating_mul(row) / self.rows_of(line)
            };
            let top = at(self.top);
            let page = at(self.after(self.top, self.page))
                .saturating_sub(top)
                .max(1);
            return (units(self.parts.extent()), page, top);
        }
        let lines = u64::try_from(self.len().max(1)).unwrap_or(u64::MAX);
        let rows = u64::try_from(self.page).unwrap_or(u64::MAX);
        let page = (self.parts.held_bytes() * rows / lines).max(1);
        let total = self.parts.extent().max(page);
        let top = self.parts.byte_at(self.top.0).min(total - page);
        (units(total), units(page), units(top))
    }

    /// `icon` and the path on the left, and where the screen is on the right, `width` cells wide
    /// in all: its first line, the lines, and how far the last one on screen is, in percent, or
    /// that the end shows. The lines of the file are a question mark until it is all read; the
    /// percentage is in bytes until all of it is held. After a jump, where the lines before were
    /// not counted, the byte its first line is at, about, and the size of the file stand for
    /// them. The path never moves, whatever `icon` is.
    fn header(
        &self,
        width: usize,
        icon: char,
        styles: &Styles,
        size: &dyn Fn(u64) -> String,
        pair: &dyn Fn(&str, &str) -> String,
    ) -> Line<'static> {
        let held = self.len();
        let mut position = String::new();
        if self.shows_text(styles) {
            let bottom = self.bottom();
            let percent = if self.parts.whole() {
                ((bottom.0 + 1) * 100).checked_div(held).unwrap_or(100)
            } else {
                let byte = self.parts.byte_at(bottom.0 + 1);
                let percent = (byte * 100).checked_div(self.parts.extent()).unwrap_or(100);
                usize::try_from(percent.min(100)).unwrap_or(100)
            };
            let at_end = bottom == self.end() && self.at_file_end() && !self.streaming;
            let line = |first: usize| {
                let line = first + (self.top.0 + 1).min(held);
                noc_locale::current().integer(u64::try_from(line).unwrap_or(u64::MAX))
            };
            // A linked document has an index even where a jump left earlier parts unread.
            let numbers = match &self.state {
                State::Rows(window) => (
                    Some(window.range.start),
                    Some(window.document.as_slice().len()),
                ),
                _ => (self.parts.first_line(), self.parts.lines()),
            };
            let (at, ends) = match numbers {
                (Some(first), Some(lines)) => {
                    let lines = u64::try_from(lines).unwrap_or(u64::MAX);
                    (
                        pair(&line(first), &noc_locale::current().integer(lines)),
                        true,
                    )
                }
                (Some(first), None) => (pair(&line(first), &fl!("viewer-lines-unknown")), false),
                (None, _) => {
                    let at = size(self.parts.byte_at(self.top.0));
                    (pair(&at, &size(self.parts.extent())), true)
                }
            };
            position = match (ends && at_end, self.following) {
                // A percentage of the available rows looks like progress of the whole walk.
                _ if self.streaming => at,
                (true, true) => fl!("viewer-position-follow", position = at),
                (true, false) => fl!("viewer-position-end", position = at),
                (false, _) => fl!("viewer-position", position = at, percent = percent.min(100)),
            };
        }
        let position = format!(" {position} ");
        let lead = format!(" {icon} ");
        let room = width.saturating_sub(noc_text::width(&position) + noc_text::width(&lead));
        let title = noc_text::fit_cut(&self.title, room, Align::Left, Cut::Middle);
        let mark = styles.header.patch(styles.header_mark);
        let mut line = fitted_line(title, (styles.header, mark), styles.marks).style(styles.header);
        line.spans.insert(0, Span::styled(lead, styles.header));
        line.push_span(Span::styled(position, styles.header));
        line
    }
}

/// `fitted` in `style`, with its mark of `marks`, if it was cut, in `mark`.
fn fitted_line(fitted: Fitted, (style, mark): (Style, Style), marks: Marks) -> Line<'static> {
    let mut spans = vec![Span::styled(fitted.head.clone(), style)];
    if fitted.cut.is_some() {
        spans.push(Span::styled(fitted.mark(marks), mark));
    }
    spans.push(Span::styled(fitted.tail, style));
    Line::from(spans)
}

/// Pushes the bytes `range` of `line` to `spans`, in the styles of `paint` where it is painted.
fn push_painted(
    spans: &mut Vec<Span<'static>>,
    (line, range): (&str, Range<usize>),
    paint: Option<&Paint>,
    styles: &Styles,
) {
    let Some(paint) = paint else {
        push_text(spans, &line[range], Style::default(), styles);
        return;
    };
    // The run the range starts in, then those that start in it.
    let after = paint.runs.partition_point(|&(at, _)| at <= range.start);
    let mut style = after
        .checked_sub(1)
        .map_or_else(Style::default, |run| paint.runs[run].1);
    let mut start = range.start;
    for &(at, next) in paint.runs[after..]
        .iter()
        .take_while(|&&(at, _)| at < range.end)
    {
        push_text(spans, &line[start..at], style, styles);
        (start, style) = (at, next);
    }
    push_text(spans, &line[start..range.end], style, styles);
}

/// Pushes `text` to `spans` in `style`, each U+FFFD in it as [`Styles::hidden`].
fn push_text(spans: &mut Vec<Span<'static>>, text: &str, style: Style, styles: &Styles) {
    if !text.contains(char::REPLACEMENT_CHARACTER) {
        if !text.is_empty() {
            spans.push(Span::styled(text.to_owned(), style));
        }
        return;
    }
    let hidden = style.patch(styles.hidden_style);
    for (index, piece) in text.split(char::REPLACEMENT_CHARACTER).enumerate() {
        if index > 0 {
            spans.push(Span::styled(styles.hidden, hidden));
        }
        if !piece.is_empty() {
            spans.push(Span::styled(piece.to_owned(), style));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::Rows;

    const STYLES: Styles = Styles {
        header: Style::new(),
        header_mark: Style::new(),
        notice_rows: 0,
        text: Style::new(),
        bar: BarGlyphs {
            up: "▲",
            down: "▼",
            track: "░",
            thumb: "█",
        },
        line: "─",
        divider: Style::new().bg(ratatui::style::Color::Blue),
        branch: "├─",
        vertical: '│',
        heavy_vertical: '┃',
        guide: Style::new().fg(ratatui::style::Color::Cyan),
        mark: Style::new(),
        marks: Marks {
            before: "«",
            after: "»",
        },
        hidden: "·",
        hidden_style: Style::new(),
    };

    const SIZES: Sizes = Sizes {
        part: 1 << 20,
        window: 1 << 22,
        ahead: 0,
    };

    const STAMP: Stamp = Stamp {
        size: None,
        modified: None,
    };

    /// A part of `bytes` at `offset`, new, the last one of the file if `end`.
    fn part(offset: u64, bytes: &[u8], end: bool) -> Part {
        let want = Want {
            offset,
            length: SIZES.part,
            most: AT_ONCE,
            new: true,
            after_feed: false,
            ahead: false,
        };
        Part::new(want, bytes, (end, false), STAMP)
    }

    /// A size as the tests write it: its bytes.
    fn bytes(size: u64) -> String {
        format!("{size}B")
    }

    /// A part of a whole as the app writes it.
    fn pair(first: &str, second: &str) -> String {
        format!("{first}/{second}")
    }

    impl Viewer {
        fn lines(&self) -> &[String] {
            match &self.state {
                State::Text { lines, .. } => lines,
                _ => &[],
            }
        }

        /// Shows the whole file of `bytes`, in the same width and wrapping.
        fn show(&mut self, bytes: &[u8]) {
            let (wrap, page, width) = (self.wrap, self.page, self.width);
            *self = Viewer::new(self.title.clone(), self.sizes);
            (self.wrap, self.page, self.width) = (wrap, page, width);
            assert_eq!(self.take(part(0, bytes, true)), Taken::Read);
        }
    }

    fn draw(viewer: &mut Viewer, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| viewer.render(frame, frame.area(), &STYLES, '*', &bytes, &pair))
            .unwrap();
        terminal.backend().to_string()
    }

    fn numbered(count: usize) -> Vec<u8> {
        use std::fmt::Write as _;
        let mut text = String::new();
        for n in 1..=count {
            writeln!(text, "line {n}").unwrap();
        }
        text.into_bytes()
    }

    #[test]
    fn the_app_writes_the_pair_of_the_position() {
        let mut viewer = Viewer::new("/srv/log".to_owned(), SIZES);
        viewer.show(&numbered(20));
        let of = |first: &str, second: &str| format!("{first} of {second}");
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        terminal
            .draw(|frame| viewer.render(frame, frame.area(), &STYLES, '*', &bytes, &of))
            .unwrap();
        let text = terminal.backend().to_string();
        assert!(text.contains("1 of 20 25%"), "{text}");
    }

    #[test]
    fn scrolls_within_the_text_and_stops_at_its_end() {
        let mut viewer = Viewer::new("/srv/log".to_owned(), SIZES);
        assert!(viewer.loading());
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        terminal
            .draw(|frame| viewer.render(frame, frame.area(), &STYLES, '|', &bytes, &pair))
            .unwrap();
        let text = terminal.backend().to_string();
        let rows: Vec<&str> = text
            .lines()
            .map(|row| row.trim_matches('"').trim_end())
            .collect();
        assert_eq!(rows[..3], [" | /srv/log", "", ""], "{text}");
        viewer.show(&numbered(20));
        assert!(!viewer.loading());
        let mut press = |motion| {
            viewer.handle(Command::Scroll(motion));
            draw(&mut viewer, 30, 6)
        };
        let top = press(Motion::Home);
        assert!(top.contains("/srv/log"), "{top}");
        assert!(top.contains("1/20 25%"), "{top}");
        assert!(top.contains("line 5") && !top.contains("line 6"), "{top}");
        // A page keeps two of the five rows on screen, as in vim. A whole window keeps none.
        assert!(press(Motion::PageDown).contains("4/20"));
        assert!(press(Motion::WindowDown).contains("9/20"));
        press(Motion::WindowUp);
        assert!(press(Motion::PageUp).contains("1/20"));
        press(Motion::WindowDown);
        // Half of the five rows, rounded down, as vim's 'scroll'.
        assert!(press(Motion::HalfPageDown).contains("8/20"));
        assert!(press(Motion::HalfPageUp).contains("6/20"));
        let end = press(Motion::End);
        assert!(end.contains("17/20 (END)"), "{end}");
        assert!(
            end.contains("line 20") && end.contains("─ (EOF) ─"),
            "{end}"
        );
        for motion in [
            Motion::Down,
            Motion::PageDown,
            Motion::WindowDown,
            Motion::HalfPageDown,
        ] {
            assert_eq!(press(motion), end, "{motion:?} stops at the end");
        }
        assert!(press(Motion::Home).contains("1/20"));
    }

    #[test]
    fn a_taller_or_wider_screen_shows_the_text_above_rather_than_empty_rows() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show(&numbered(20));
        draw(&mut viewer, 30, 6);
        viewer.handle(Command::Scroll(Motion::End));
        assert!(draw(&mut viewer, 30, 6).contains("17/20 (END)"));
        let taller = draw(&mut viewer, 30, 11);
        assert!(taller.contains("12/20 (END)"), "{taller}");
        assert!(
            taller.contains("line 12") && taller.contains("─ (EOF) ─"),
            "{taller}"
        );
        let all = draw(&mut viewer, 30, 30);
        assert!(all.contains("1/20") && all.contains("line 1 "), "{all}");

        viewer.show(&[b'a'; 100]);
        draw(&mut viewer, 10, 6);
        viewer.handle(Command::Scroll(Motion::End));
        draw(&mut viewer, 10, 6);
        let wide = draw(&mut viewer, 60, 6);
        assert!(wide.contains(&"a".repeat(59)), "{wide}");
    }

    #[test]
    fn long_lines_wrap_again_in_a_new_width_and_for_a_new_file() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show(&[b'a'; 50]);
        let narrow = draw(&mut viewer, 10, 8);
        assert!(
            narrow.contains(&format!("\"{}\"", "a".repeat(10))),
            "{narrow}"
        );
        let wide = draw(&mut viewer, 30, 8);
        assert!(wide.contains(&format!("\"{}\"", "a".repeat(30))), "{wide}");
        viewer.show(&[b'b'; 50]);
        let other = draw(&mut viewer, 30, 8);
        assert!(
            other.contains(&"b".repeat(30)) && !other.contains('a'),
            "{other}"
        );
    }

    #[test]
    fn the_thumb_keeps_its_length_through_wrapped_lines_of_every_length() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        // Short lines first, then lines of three rows each.
        let text = format!(
            "{}{}",
            "x\n".repeat(15),
            format!("{}\n", "x".repeat(50)).repeat(15)
        );
        viewer.show(text.as_bytes());
        let bar = |screen: &str| -> String {
            let rows = screen.lines().skip(1);
            rows.filter_map(|line| line.trim_end_matches('"').chars().last())
                .collect()
        };
        let mut lengths = std::collections::BTreeSet::new();
        let mut screens = Vec::new();
        for _ in 0..60 {
            let screen = bar(&draw(&mut viewer, 20, 24));
            lengths.insert(screen.matches('█').count());
            screens.push(screen);
            viewer.handle(Command::Scroll(Motion::Down));
        }
        assert_eq!(lengths.len(), 1, "{lengths:?}");
        let (first, last) = (&screens[0], &screens[screens.len() - 1]);
        assert!(
            first.starts_with("▲█") && last.ends_with("█▼"),
            "{first} {last}"
        );
    }

    #[test]
    fn a_scroll_bar_shows_where_the_text_does_not_fit() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show(&numbered(20));
        let column = |screen: &str, row: usize| {
            let line = screen.lines().nth(row).unwrap_or_default();
            line.trim_end_matches('"').chars().last()
        };
        let top = draw(&mut viewer, 20, 6);
        assert_eq!(column(&top, 1), Some('▲'), "{top}");
        assert_eq!(column(&top, 2), Some('█'), "{top}");
        assert_eq!(column(&top, 4), Some('░'), "{top}");
        assert_eq!(column(&top, 5), Some('▼'), "{top}");
        viewer.handle(Command::Scroll(Motion::End));
        let end = draw(&mut viewer, 20, 6);
        assert_eq!(column(&end, 2), Some('░'), "{end}");
        assert_eq!(column(&end, 4), Some('█'), "{end}");
        viewer.handle(Command::Scroll(Motion::Up));
        let last = draw(&mut viewer, 20, 6);
        assert!(last.contains("100%") && !last.contains("EOF"), "{last}");
        let bar = |screen: &str| (1..6).map(|row| column(screen, row)).collect::<Vec<_>>();
        assert_eq!(
            bar(&last),
            bar(&end),
            "at the bottom with the last line, and still, the end line or not: {last}"
        );
        viewer.handle(Command::Scroll(Motion::Up));
        let before = draw(&mut viewer, 20, 6);
        assert_eq!(column(&before, 4), Some('░'), "{before}");
        // A long thumb keeps its length too, though the end line takes a row of the text.
        viewer.show(&numbered(10));
        let tall_bar = |viewer: &mut Viewer| {
            let screen = draw(viewer, 20, 9);
            (1..9).map(|row| column(&screen, row)).collect::<Vec<_>>()
        };
        tall_bar(&mut viewer);
        viewer.handle(Command::Scroll(Motion::End));
        let tall_end = tall_bar(&mut viewer);
        viewer.handle(Command::Scroll(Motion::Up));
        assert_eq!(tall_bar(&mut viewer), tall_end);

        viewer.show(&numbered(5));
        let filled = draw(&mut viewer, 20, 6);
        assert!(
            !filled.contains('█'),
            "the end line alone needs no bar: {filled}"
        );
        viewer.show(&numbered(3));
        let short = draw(&mut viewer, 20, 6);
        assert!(!short.contains('█') && !short.contains('░'), "{short}");
        assert!(short.contains("1/3 (END)"), "{short}");
        let end_row = short.lines().nth(4).unwrap_or_default();
        assert!(
            end_row.contains("─ (EOF) ─"),
            "right after the text: {short}"
        );
    }

    #[test]
    fn the_scroll_bar_is_kept_for_the_mouse_and_its_thumb_puts_a_line_at_the_top() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show(&numbered(20));
        draw(&mut viewer, 20, 12);
        let bar = viewer.bar().unwrap();
        assert_eq!(
            bar.part(ratatui::layout::Position::new(19, 1)),
            Some(scrollbar::Part::Up)
        );
        viewer.handle(Command::Bar(bar.dragged(0, 5)));
        assert!(draw(&mut viewer, 20, 12).contains("7/20"));
        viewer.handle(Command::Top(99));
        let end = draw(&mut viewer, 20, 12);
        assert!(
            end.contains("11/20 (END)"),
            "no further than the end: {end}"
        );
        viewer.show(&numbered(3));
        draw(&mut viewer, 20, 12);
        assert_eq!(viewer.bar(), None, "the text fits");
    }

    #[test]
    fn the_end_line_leaves_the_scroll_bar_undimmed() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show(&numbered(20));
        let mut terminal = Terminal::new(TestBackend::new(20, 6)).unwrap();
        let mut render = |viewer: &mut Viewer| {
            terminal
                .draw(|frame| viewer.render(frame, frame.area(), &STYLES, '*', &bytes, &pair))
                .unwrap()
                .buffer
                .clone()
        };
        render(&mut viewer);
        viewer.handle(Command::Scroll(Motion::End));
        let screen = render(&mut viewer);
        let end_row = 5;
        assert_eq!(screen[(19, end_row)].symbol(), "▼");
        assert!(!screen[(19, end_row)].modifier.contains(Modifier::DIM));
        assert_eq!(screen[(19, end_row - 1)].symbol(), "█");
        assert!(screen[(8, end_row)].modifier.contains(Modifier::DIM));
    }

    #[test]
    fn the_end_background_starts_after_the_last_blank_line_and_stops_before_the_bar() {
        let mut terminal = Terminal::new(TestBackend::new(20, 6)).unwrap();
        let band = STYLES.divider.bg.unwrap();
        for (end, marker) in [(true, " ── (EOF) ── "), (false, " ── (MORE) ── ")] {
            let mut viewer = Viewer::new("f".to_owned(), SIZES);
            viewer.take(part(0, b"text\n\n", end));
            terminal
                .draw(|frame| viewer.render(frame, frame.area(), &STYLES, '*', &bytes, &pair))
                .unwrap();
            assert!(terminal.backend().to_string().contains(marker));
            let cells = terminal.backend().buffer();
            for y in 1..6 {
                for x in 0..20 {
                    let in_band = y >= 3 && (end || x < 19);
                    assert_eq!(cells[(x, y)].bg == band, in_band, "{marker} at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn the_short_lines_shrink_together_before_the_end_marker_is_cut() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show(b"x\n");
        for (width, expected) in [
            (11, "── (EOF) ──"),
            (10, "─ (EOF) ─ "),
            (8, " (EOF)  "),
            (5, "(EOF)"),
        ] {
            let screen = draw(&mut viewer, width, 3);
            assert_eq!(screen.lines().nth(2).unwrap().trim_matches('"'), expected);
        }
    }

    #[test]
    fn wraps_long_lines_and_scrolls_sideways_without() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        let long: String = ('a'..='z').cycle().take(50).collect();
        viewer.show(format!("{long}\nshort\n").as_bytes());
        let wrapped = draw(&mut viewer, 20, 6);
        insta::assert_snapshot!(wrapped);
        // Three rows of text, twenty cells wide beside the scroll bar: Down goes into the rows
        // of the long line.
        let small = |viewer: &mut Viewer| draw(viewer, 21, 4);
        small(&mut viewer);
        viewer.handle(Command::Scroll(Motion::Down));
        let text = small(&mut viewer);
        assert!(text.contains("short"), "{text}");
        assert!(text.contains("\"»uvwxyzabcdefghijklm "), "{text}");
        let first_row = |text: String| {
            text.contains("\"abcdefghijklmnopqrst") && !text.contains("abcdefghijklmnopqrstu")
        };
        viewer.handle(Command::Scroll(Motion::Up));
        assert!(first_row(small(&mut viewer)));

        viewer.handle(Command::Right);
        assert!(
            first_row(small(&mut viewer)),
            "wrapped lines do not scroll sideways"
        );
        viewer.handle(Command::ToggleWrap);
        viewer.handle(Command::Scroll(Motion::Home));
        viewer.handle(Command::Right);
        viewer.handle(Command::Right);
        let cut = draw(&mut viewer, 20, 6);
        assert!(cut.contains("\"«defghijklmnopqrstu»\""), "{cut}");
        assert!(cut.contains("\"«rt "), "{cut}");
    }

    /// The screen, and whether each of its cells is drawn as a mark.
    fn draw_marks(viewer: &mut Viewer, width: u16, height: u16) -> (String, Vec<String>) {
        let mark = Style::new().add_modifier(Modifier::UNDERLINED);
        let styles = Styles {
            header_mark: mark,
            mark,
            hidden_style: mark,
            ..STYLES
        };
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let buffer = terminal
            .draw(|frame| viewer.render(frame, frame.area(), &styles, '*', &bytes, &pair))
            .unwrap()
            .buffer
            .clone();
        let marks = (0..height)
            .map(|y| {
                (0..width)
                    .filter(|&x| buffer[(x, y)].modifier.contains(Modifier::UNDERLINED))
                    .map(|x| buffer[(x, y)].symbol().to_owned())
                    .collect()
            })
            .collect();
        (terminal.backend().to_string(), marks)
    }

    #[test]
    fn cut_lines_mark_text_hidden_past_either_edge() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show("abcdefghijklmnopqrstuvwxyz\nshort\n\nabcdefghij\nabcdefgh文x\n".as_bytes());
        viewer.handle(Command::ToggleWrap);
        let (screen, marks) = draw_marks(&mut viewer, 10, 8);
        let rows: Vec<&str> = screen.lines().collect();
        assert_eq!(rows[1], "\"abcdefghi»\"", "{screen}");
        assert_eq!(rows[2], "\"short     \"", "{screen}");
        assert_eq!(rows[4], "\"abcdefghij\"", "a line that fits: {screen}");
        assert_eq!(
            rows[5], "\"abcdefgh »\"",
            "a wide character that does not fit leaves a gap: {screen}"
        );
        assert_eq!(marks[1], "»");
        assert_eq!(marks[2..=4], ["", "", ""]);
        assert_eq!(marks[5], "»");
        assert_eq!(marks[6], "", "the end line has no marks");

        for _ in 0..3 {
            viewer.handle(Command::Right);
        }
        let (screen, marks) = draw_marks(&mut viewer, 10, 8);
        let rows: Vec<&str> = screen.lines().collect();
        assert_eq!(rows[1], "\"«efghijkl»\"", "{screen}");
        assert_eq!(rows[2], "\"«t        \"", "{screen}");
        assert_eq!(
            rows[3], "\"          \"",
            "an empty line hides nothing: {screen}"
        );
        assert_eq!(rows[4], "\"«efghij   \"", "{screen}");
        assert!(rows[6].contains("EOF") && marks[6].is_empty(), "{screen}");
        assert_eq!(marks[1], "«»");
        assert_eq!(marks[2], "«");
        assert_eq!(marks[3], "");

        viewer.handle(Command::ScrollEnd);
        let (screen, _) = draw_marks(&mut viewer, 10, 8);
        assert!(screen.contains("\"«rstuvwxyz\""), "{screen}");
    }

    #[test]
    fn what_cannot_be_shown_is_a_mark_of_one_cell() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show(b"\x1b[2J\xff ok\x07\n\xfe\xfe\xfe\xfe\xfe\xfe\xfe\xfe\xfe\xfe\xfe\xfe\n");
        let (screen, marks) = draw_marks(&mut viewer, 10, 5);
        let rows: Vec<&str> = screen.lines().collect();
        assert_eq!(rows[1], "\"·[2J· ok· \"", "{screen}");
        assert_eq!(marks[1], "···");
        assert_eq!(rows[3], "\"»··       \"", "a wrapped row: {screen}");
        assert_eq!(marks[3], "»··");

        viewer.handle(Command::ToggleWrap);
        let (screen, _) = draw_marks(&mut viewer, 10, 5);
        let rows: Vec<&str> = screen.lines().collect();
        assert_eq!(rows[2], "\"·········»\"", "a cut line: {screen}");
    }

    #[test]
    fn a_title_and_an_end_line_cut_short_draw_their_marks_as_marks() {
        let mut viewer = Viewer::new("/a/very/long/path/to/the/file.txt".to_owned(), SIZES);
        viewer.show(b"x\n");
        let (screen, marks) = draw_marks(&mut viewer, 30, 4);
        let rows: Vec<&str> = screen.lines().collect();
        assert!(rows[0].contains('»'), "{screen}");
        assert_eq!(marks[0], "»", "{screen}");
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.take(part(0, b"x\n", false));
        let (screen, marks) = draw_marks(&mut viewer, 5, 4);
        let rows: Vec<&str> = screen.lines().collect();
        assert!(rows[2].contains('»'), "{screen}");
        assert_eq!(marks[2], "»", "{screen}");
    }

    #[test]
    fn wrapped_rows_after_the_first_start_with_a_break_mark() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show(format!("{}\nab\n", "x".repeat(12)).as_bytes());
        let (screen, marks) = draw_marks(&mut viewer, 5, 7);
        let rows: Vec<&str> = screen.lines().skip(1).take(4).collect();
        assert_eq!(
            rows,
            ["\"xxxxx\"", "\"»xxxx\"", "\"»xxx \"", "\"ab   \""],
            "{screen}"
        );
        assert_eq!(marks[1..=4], ["", "»", "»", ""]);

        let (screen, marks) = draw_marks(&mut viewer, 1, 6);
        let rows: Vec<&str> = screen.lines().skip(1).take(3).collect();
        assert_eq!(rows, ["\"x\"", "\"x\"", "\"x\""], "no room for the mark");
        assert!(marks.iter().all(String::is_empty));
    }

    #[test]
    fn scrolls_sideways_as_vims_z_commands() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        let mut text = format!("{}\n", "x".repeat(40));
        text.push_str(&"y\n".repeat(10));
        viewer.show(text.as_bytes());
        viewer.handle(Command::ToggleWrap);
        // Three rows of text, nineteen cells wide beside the scroll bar.
        draw(&mut viewer, 20, 4);
        assert_eq!(viewer.width, 19);
        let mut press = |command| {
            viewer.handle(command);
            viewer.column
        };
        assert_eq!(press(Command::ScrollRight(3)), 3);
        assert_eq!(press(Command::ScrollLeft(2)), 1);
        assert_eq!(
            press(Command::ScrollLeft(5)),
            0,
            "not below the first column"
        );
        assert_eq!(
            press(Command::HalfRight(2)),
            18,
            "two halves of 19 cells, rounded down"
        );
        assert_eq!(press(Command::HalfLeft(1)), 9);
        assert_eq!(press(Command::HalfLeft(3)), 0);
        assert_eq!(
            press(Command::ScrollEnd),
            21,
            "the end of the longest line at the edge"
        );
        assert_eq!(press(Command::ScrollStart), 0);
        assert_eq!(
            press(Command::ScrollRight(100)),
            21,
            "no further than the end of the longest line at the right edge"
        );
        assert_eq!(press(Command::Right), 21, "Right stops there too");
        assert_eq!(press(Command::HalfRight(1)), 21);
        assert_eq!(press(Command::Left), 20);

        viewer.handle(Command::Scroll(Motion::Down));
        draw(&mut viewer, 20, 4);
        assert_eq!(
            viewer.column, 0,
            "the long line is off screen and the lines on screen fit"
        );
        viewer.handle(Command::ScrollRight(5));
        assert_eq!(viewer.column, 0, "nor do they scroll");
    }

    #[test]
    fn the_lines_scroll_back_as_far_as_the_lines_on_screen_need() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        let text = format!("{}\n{}\nz\n", "x".repeat(40), "y".repeat(25));
        viewer.show(text.as_bytes());
        viewer.handle(Command::ToggleWrap);
        // Two rows of text, nineteen cells wide beside the scroll bar.
        draw(&mut viewer, 20, 3);
        assert_eq!(viewer.width, 19);
        viewer.handle(Command::ScrollRight(100));
        assert_eq!(viewer.column, 21);
        viewer.handle(Command::Scroll(Motion::Down));
        let screen = draw(&mut viewer, 20, 3);
        assert_eq!(viewer.column, 6, "the end of the line of 25 at the edge");
        let rows: Vec<&str> = screen.lines().collect();
        assert!(rows[1].starts_with("\"«yyyyyyyyyyyyyyyyyy"), "{screen}");
    }

    #[test]
    fn a_line_of_many_marks_is_cut_where_it_shows() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        let line: String = ('a'..='z').cycle().take(10_000).collect();
        assert!(line.len() > LONG_LINE);
        viewer.show(format!("{line}\nshort\n").as_bytes());
        viewer.handle(Command::ToggleWrap);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::ScrollRight(5000));
        let screen = draw(&mut viewer, 20, 6);
        let row = format!("\"«{}»\"", &line[5001..5019]);
        assert!(screen.contains(&row), "{screen}");
        viewer.handle(Command::ScrollEnd);
        assert_eq!(viewer.column, 9980);
        let screen = draw(&mut viewer, 20, 6);
        let row = format!("\"«{}\"", &line[9981..]);
        assert!(screen.contains(&row), "{screen}");
        assert_eq!(viewer.columns.borrow().iter().count(), 1);
    }

    #[test]
    fn a_render_keeps_the_rows_of_both_widths_it_wraps_in() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show(&[b'a'; 500]);
        let widths = |viewer: &mut Viewer| {
            draw(viewer, 20, 6);
            let wrapped = viewer.wrapped.borrow();
            let kept = wrapped
                .iter()
                .map(|(width, rows)| (*width, rows.iter().count()));
            kept.collect::<Vec<_>>()
        };
        // Whether the text fits in the whole width, then beside the scroll bar.
        assert_eq!(widths(&mut viewer), [(19, 1), (20, 1)]);
        assert_eq!(widths(&mut viewer), [(19, 1), (20, 1)]);
    }

    #[test]
    fn the_rows_kept_move_with_their_lines_as_parts_come_and_go() {
        use std::fmt::Write as _;
        let mut text = String::new();
        // Lines of one to four rows, no two in a row of the same length.
        for n in 1..=60 {
            let letter = ('a'..='z').cycle().nth(n).unwrap();
            let rest: String = std::iter::repeat_n(letter, n * 7 % 11 * 3 + 9).collect();
            writeln!(text, "{n:02}{rest}").unwrap();
        }
        let sizes = Sizes {
            part: 128,
            window: 256,
            ahead: 0,
        };
        let mut viewer = Viewer::new("f".to_owned(), sizes);
        let step = |viewer: &mut Viewer, command| {
            viewer.handle(command);
            feed(viewer, text.as_bytes());
            draw(viewer, 11, 6);
            let mut kept = 0;
            for (width, wrapped) in &*viewer.wrapped.borrow() {
                for (index, starts) in wrapped.iter() {
                    let line = &viewer.lines()[index];
                    let fresh = row_starts(line, *width, continued(*width));
                    assert_eq!(starts[0], fresh, "line {index} after {command:?}");
                    kept += 1;
                }
            }
            kept
        };
        step(&mut viewer, Command::Scroll(Motion::Home));
        for _ in 0..100 {
            if viewer.parts.held().start > 0 {
                break;
            }
            step(&mut viewer, Command::Scroll(Motion::WindowDown));
        }
        assert_eq!(viewer.parts.held().start, 1, "the first part let go");
        for _ in 0..100 {
            if viewer.parts.held().start == 0 {
                break;
            }
            assert!(step(&mut viewer, Command::Scroll(Motion::WindowUp)) > 0);
        }
        assert_eq!(viewer.parts.held().start, 0, "read again before the others");
        // A jump to the end, and the parts before it as it scrolls back.
        step(&mut viewer, Command::Scroll(Motion::End));
        assert_eq!(viewer.parts.first_line(), None, "apart from the others");
        for _ in 0..10 {
            assert!(step(&mut viewer, Command::Scroll(Motion::WindowUp)) > 0);
        }
        for _ in 0..10 {
            step(&mut viewer, Command::Scroll(Motion::WindowDown));
        }
    }

    #[test]
    fn wrapped_lines_hold_still_sideways() {
        let mut viewer = Viewer::new("f".to_owned(), SIZES);
        viewer.show("x".repeat(40).as_bytes());
        let before = draw(&mut viewer, 20, 6);
        for command in [
            Command::Right,
            Command::ScrollRight(3),
            Command::HalfRight(1),
            Command::ScrollEnd,
            Command::ScrollLeft(1),
            Command::HalfLeft(1),
            Command::ScrollStart,
        ] {
            viewer.handle(command);
            assert_eq!(viewer.column, 0, "{command:?}");
            assert_eq!(draw(&mut viewer, 20, 6), before, "{command:?}");
        }
    }

    /// Lines `range` of five bytes each.
    fn short_lines(range: std::ops::RangeInclusive<usize>) -> Vec<u8> {
        range
            .flat_map(|n| format!("l{n:03}\n").into_bytes())
            .collect()
    }

    /// The part `viewer` wants, read from a file of 24 lines of five bytes each.
    fn reply(viewer: &Viewer) -> Part {
        let want = viewer.want().expect("a part to read");
        crate::read::part_of(&short_lines(1..=24), want)
    }

    /// Gives `viewer` the parts of `text` it wants, until it wants none.
    fn feed(viewer: &mut Viewer, text: &[u8]) {
        feed_with(viewer, |want| crate::part_of(text, want));
    }

    fn feed_with(viewer: &mut Viewer, read: impl Fn(Want) -> Part) {
        for _ in 0..100 {
            let Some(want) = viewer.want() else {
                return;
            };
            viewer.take(read(want));
        }
        panic!("it wants {:?} for ever", viewer.want());
    }

    #[test]
    fn a_streamed_reload_waits_for_the_previous_line_unless_the_reader_moves() {
        let mut viewer = Viewer::new("text".into(), SIZES);
        let text = short_lines(1..=140);
        feed(&mut viewer, &text);
        draw(&mut viewer, 40, 6);
        for manual in [false, true] {
            viewer.handle(Command::Top(100));
            assert_eq!(viewer.line(), Some(100));
            viewer.reload();
            viewer.stream(Some(25));
            feed(&mut viewer, &short_lines(1..=5));
            assert!(draw(&mut viewer, 40, 6).contains("(MORE)"));
            if manual {
                viewer.handle(Command::Scroll(Motion::Home));
            }
            viewer.stream(Some(505));
            feed(&mut viewer, &short_lines(1..=101));
            draw(&mut viewer, 40, 6);
            assert_eq!(viewer.line(), Some(if manual { 0 } else { 100 }));
            viewer.stream(Some(700));
            feed(&mut viewer, &text);
            viewer.stream(None);
            assert_eq!(viewer.line(), Some(if manual { 0 } else { 100 }));
        }
        viewer.handle(Command::Top(100));
        viewer.reload();
        viewer.stream(Some(25));
        feed(&mut viewer, &short_lines(1..=5));
        viewer.stream(None);
        assert_eq!(viewer.goal, None);
        assert_eq!(viewer.line(), Some(1));
    }

    #[test]
    fn a_streamed_reload_after_a_jump_can_resume_partway_through_a_batch() {
        // The part starting at byte 200 has four lines to skip. The lines just before it are
        // shorter, so averaging their lengths would give the wrong starting point.
        let mut text = short_lines(1..=36);
        text.extend_from_slice(b"a\nb\nc\nd\ne\n");
        text.extend(short_lines(39..=48));
        let mut longer = text.clone();
        longer.splice(200..200, [b'x'; 40]); // The first line to skip now fills a part by itself.
        for (replacement, batches, top) in [
            (&text, &[210, 220, 240][..], "l045"),
            (&text, &[180, 240], "l045"),
            (&text, &[210], "l039"),
            (&longer, &[280], "l045"),
        ] {
            let mut viewer = Viewer::new("diff".into(), SMALL);
            let read = |want| crate::part_of_lines(&text, want);
            feed_with(&mut viewer, read);
            draw(&mut viewer, 20, 6);
            viewer.handle(Command::Scroll(Motion::End));
            feed_with(&mut viewer, read);
            assert_eq!(viewer.lines()[viewer.top.0], "l045");
            viewer.reload_keeping_top();
            let mut batch = &replacement[..];
            for &end in batches {
                batch = &replacement[..end];
                viewer.stream(Some(batch.len() as u64));
                feed_with(&mut viewer, |want| crate::part_of_lines(batch, want));
                if matches!(end, 180 | 210) {
                    let screen = draw(&mut viewer, 20, 6);
                    let top = if end == 180 { "l033" } else { "l039" };
                    assert!(
                        screen.contains(top) && screen.contains("(MORE)"),
                        "{screen}"
                    );
                }
            }
            viewer.stream(None);
            feed_with(&mut viewer, |want| crate::part_of_lines(batch, want));
            let screen = draw(&mut viewer, 20, 6);
            assert_eq!(viewer.lines()[viewer.top.0], top, "{batches:?}: {screen}");
        }
    }

    #[test]
    fn a_stream_fills_the_screen_as_it_grows_without_following_the_end() {
        let mut viewer = Viewer::new("text".into(), SIZES);
        viewer.stream(Some(10));
        feed(&mut viewer, &short_lines(1..=2));
        let screen = draw(&mut viewer, 40, 6);
        assert!(
            screen.contains("(MORE)") && !screen.contains("(END)") && !screen.contains('%'),
            "{screen}"
        );
        assert_eq!(viewer.total_rows(), 2);
        viewer.stream(Some(20));
        feed(&mut viewer, &short_lines(1..=4));
        let screen = draw(&mut viewer, 40, 6);
        assert!(
            screen.contains("l004") && screen.contains("(MORE)"),
            "{screen}"
        );
        assert_eq!(viewer.total_rows(), 4);
        viewer.stream(Some(100));
        feed(&mut viewer, &short_lines(1..=20));
        assert_eq!(viewer.line(), Some(0));
        viewer.handle(Command::Scroll(Motion::End));
        let screen = draw(&mut viewer, 40, 6);
        assert!(
            screen.contains("l020") && screen.contains("(MORE)"),
            "{screen}"
        );
        viewer.stream(None);
        let screen = draw(&mut viewer, 40, 6);
        assert!(
            screen.contains("(END)") && screen.contains("(EOF)"),
            "{screen}"
        );
        assert_eq!(viewer.line(), Some(16));
    }

    #[test]
    fn growth_after_a_jump_keeps_the_held_lines_and_the_new_end_is_reachable() {
        let mut viewer = Viewer::new("text".into(), SMALL);
        viewer.stream(Some(200));
        feed(&mut viewer, &short_lines(1..=40));
        draw(&mut viewer, 40, 6);
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &short_lines(1..=40));
        assert!(draw(&mut viewer, 40, 6).contains("l037"));
        let text = short_lines(1..=80);
        viewer.stream(Some(400));
        feed(&mut viewer, &text);
        let screen = draw(&mut viewer, 40, 6);
        assert!(
            screen.contains("l037") && screen.contains("l041"),
            "{screen}"
        );
        viewer.stream(None);
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        let screen = draw(&mut viewer, 40, 6);
        assert!(
            screen.contains("l080") && screen.contains("(EOF)"),
            "{screen}"
        );
    }

    /// Parts of eight lines of five bytes, three of which are more than the window.
    const SMALL: Sizes = Sizes {
        part: 40,
        window: 80,
        ahead: 0,
    };

    const NEXT: Want = Want {
        offset: 40,
        length: 40,
        most: AT_ONCE,
        new: true,
        after_feed: false,
        ahead: false,
    };

    #[test]
    fn reads_the_next_part_when_scrolled_past_the_held_ones() {
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        viewer.take(reply(&viewer));
        let top = draw(&mut viewer, 20, 6);
        assert!(top.contains("1/? "), "{top}");
        assert_eq!(viewer.want(), None, "the screen shows no end");
        viewer.handle(Command::Scroll(Motion::WindowDown));
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("(MORE)"), "{end}");
        assert_eq!(viewer.want(), Some(NEXT));
        viewer.stop();
        assert_eq!(viewer.want(), None, "stopped until the next move");
        viewer.resume();
        assert_eq!(viewer.want(), Some(NEXT), "or until it resumes");
        viewer.stop();
        viewer.handle(Command::Scroll(Motion::Down));
        assert_eq!(viewer.want(), Some(NEXT));
        viewer.resume();
        assert_eq!(viewer.want(), Some(NEXT), "the move wants it now");
        viewer.take(reply(&viewer));
        assert_eq!(viewer.want(), None, "the screen is filled");
        let below = draw(&mut viewer, 20, 6);
        assert!(
            below.contains("5/? ") && below.contains("l009"),
            "held still: {below}"
        );
        for _ in 0..3 {
            viewer.handle(Command::Scroll(Motion::WindowDown));
            draw(&mut viewer, 20, 6);
        }
        assert_eq!(viewer.want(), Some(Want { offset: 80, ..NEXT }));
        viewer.take(reply(&viewer));
        assert_eq!(viewer.parts.held(), 1..3, "the first part let go");
        viewer.handle(Command::Scroll(Motion::End));
        assert_eq!(viewer.want(), None, "the end is read");
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("21/24 (END)") && end.contains("EOF"), "{end}");

        viewer.handle(Command::Scroll(Motion::Home));
        let first = Want {
            offset: 0,
            most: 40,
            new: false,
            ..NEXT
        };
        assert_eq!(viewer.want(), Some(first), "read again");
        viewer.take(reply(&viewer));
        let top = draw(&mut viewer, 20, 6);
        assert!(top.contains("1/24 20%") && top.contains("l001"), "{top}");
        assert_eq!(viewer.parts.held(), 0..2, "the last part let go");

        viewer.handle(Command::Top(19));
        viewer.take(reply(&viewer));
        let line = draw(&mut viewer, 20, 6);
        assert!(line.contains("20/24") && line.contains("l020"), "{line}");
        viewer.handle(Command::Scroll(Motion::Up));
        assert_eq!(viewer.want(), None, "the part before is held");
    }

    #[test]
    fn a_part_read_back_into_a_full_window_is_not_let_go_at_once() {
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        viewer.take(reply(&viewer));
        draw(&mut viewer, 20, 6);
        for _ in 0..6 {
            viewer.handle(Command::Scroll(Motion::WindowDown));
            feed(&mut viewer, &short_lines(1..=24));
            draw(&mut viewer, 20, 6);
        }
        assert_eq!(viewer.parts.held(), 1..3, "the window is full");
        for _ in 0..4 {
            viewer.handle(Command::Scroll(Motion::WindowUp));
        }
        let first = Want {
            offset: 0,
            most: 40,
            new: false,
            ..NEXT
        };
        assert_eq!(viewer.want(), Some(first), "scrolled past the first held");
        viewer.take(reply(&viewer));
        assert_eq!(viewer.want(), None, "held, not asked for again");
        assert_eq!(viewer.parts.held(), 0..2, "the part at the other end went");
        viewer.handle(Command::Scroll(Motion::Up));
        let screen = draw(&mut viewer, 20, 6);
        assert!(
            screen.contains("8/24") && screen.contains("l008"),
            "{screen}"
        );
    }

    #[test]
    fn goes_to_a_line_through_the_parts_before_it() {
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        viewer.take(reply(&viewer));
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Top(20));
        let stretch = Want {
            length: AT_ONCE,
            ..NEXT
        };
        assert_eq!(
            viewer.want(),
            Some(stretch),
            "as much as it counts in one go"
        );
        while viewer.want().is_some() {
            viewer.take(reply(&viewer));
        }
        let screen = draw(&mut viewer, 20, 6);
        assert!(
            screen.contains("21/24 (END)") && screen.contains("l024"),
            "{screen}"
        );
        assert_eq!(viewer.parts.held(), 1..2, "the part with the line alone");
    }

    #[test]
    fn stopping_before_the_requested_line_keeps_the_last_fragment() {
        for (counted, expected) in [(false, &["first", "fragment"][..]), (true, &["fragment"])] {
            let mut viewer = Viewer::new("f".to_owned(), SMALL);
            viewer.handle(Command::Top(20));
            viewer.take(part(0, b"first\n", false));
            if counted {
                viewer.take(part(6, b"counted\n", false));
            }
            let want = viewer.want().unwrap();
            viewer.stop();
            viewer.take(Part::new(want, b"fragment\n", (false, true), STAMP));
            assert_eq!(viewer.lines(), expected);
            assert_eq!(viewer.want(), None);
        }
    }

    #[test]
    fn stopping_a_read_back_at_the_start_keeps_the_prefix_and_reads_on_from_it() {
        let mut text = short_lines(1..=48);
        text[15] = 0;
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        viewer.handle(Command::Scroll(Motion::Home));
        let first = viewer.want().unwrap();
        assert!(!first.new && first.offset == 0);
        viewer.stop();
        let stamp = viewer.stamp.unwrap();
        viewer.take(Part::new(first, &text[..10], (false, true), stamp));
        let top = draw(&mut viewer, 20, 6);
        assert!(top.contains("l001") && top.contains("(MORE)"), "{top}");
        assert_eq!(viewer.binary(), Some(true), "the NUL lay past the prefix");
        assert_eq!(viewer.want(), None);
        viewer.handle(Command::Scroll(Motion::Down));
        assert_eq!(viewer.want().unwrap().offset, 10);
        feed(&mut viewer, &text);
        assert_eq!(viewer.lines(), crate::text::lines_of(&text[..40]));
        assert_eq!(viewer.line(), Some(0));
    }

    #[test]
    fn a_stopped_read_to_a_distant_line_keeps_its_last_part_in_a_full_window() {
        for height in [6, 2] {
            let mut viewer = Viewer::new("f".to_owned(), SMALL);
            viewer.handle(Command::Top(20));
            viewer.take(part(0, &short_lines(1..=8), false));
            draw(&mut viewer, 20, height);
            let want = viewer.want().unwrap();
            viewer.stop();
            viewer.take(Part::new(want, &short_lines(9..=17), (false, true), STAMP));
            assert!(draw(&mut viewer, 20, height).contains("l017"));
            let text = draw(&mut viewer, 20, 6);
            assert!(text.contains("l017") && text.contains("(MORE)"), "{text}");
            assert!(viewer.parts.held_bytes() <= SMALL.window);
            assert_eq!(viewer.want(), None);
        }
    }

    #[test]
    fn the_end_of_a_file_is_jumped_to_and_what_is_before_it_comes_as_it_scrolls_up() {
        let text = short_lines(1..=48);
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        viewer.handle(Command::Scroll(Motion::End));
        let first = viewer.want().expect("the first part");
        assert_eq!(first.offset, 0, "which tells its size");
        viewer.take(crate::read::part_of(&text, first));
        draw(&mut viewer, 20, 6);
        let last = Want {
            offset: 200,
            after_feed: true,
            ..NEXT
        };
        assert_eq!(viewer.want(), Some(last), "the last part alone");
        viewer.take(crate::read::part_of(&text, last));
        assert_eq!(viewer.want(), None);
        let end = draw(&mut viewer, 20, 6);
        // The lines before it were not counted: where it is goes in bytes.
        assert!(end.contains("220B/240B (END)"), "{end}");
        assert!(end.contains("l045") && end.contains("l048"), "{end}");
        assert!(end.contains("EOF") && !end.contains("l044"), "{end}");

        for _ in 0..2 {
            viewer.handle(Command::Scroll(Motion::WindowUp));
        }
        let before = Want {
            offset: 160,
            most: 40,
            new: false,
            after_feed: true,
            ..NEXT
        };
        assert_eq!(viewer.want(), Some(before), "the part before the last");
        feed(&mut viewer, &text);
        let above = draw(&mut viewer, 20, 6);
        assert!(
            above.contains("200B/240B") && above.contains("l041"),
            "{above}"
        );
        viewer.handle(Command::Scroll(Motion::Up));
        let above = draw(&mut viewer, 20, 6);
        assert!(
            above.contains("195B/240B") && above.contains("l040"),
            "{above}"
        );

        // What lies between, once no more than a part, joins them to the start: the lines
        // have numbers again.
        for _ in 0..40 {
            viewer.handle(Command::Scroll(Motion::WindowUp));
            feed(&mut viewer, &text);
            draw(&mut viewer, 20, 6);
        }
        let top = draw(&mut viewer, 20, 6);
        assert!(top.contains("1/48 ") && top.contains("l001"), "{top}");
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("45/48 (END)") && end.contains("l048"), "{end}");
    }

    #[test]
    fn a_last_part_shorter_than_the_screen_shows_with_the_part_before_it() {
        let text = short_lines(1..=24);
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        viewer.take(reply(&viewer));
        draw(&mut viewer, 20, 13);
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        let end = draw(&mut viewer, 20, 13);
        assert!(end.contains("l014") && !end.contains("l013"), "{end}");
        assert!(end.contains("14/24 (END)") && end.contains("EOF"), "{end}");

        // Reopening the log as the screen grows must also fill it before switching.
        draw(&mut viewer, 20, 6);
        let mut next = Viewer::new("log".to_owned(), SMALL);
        next.handle(Command::Scroll(Motion::End));
        next.keep_visible(viewer);
        draw(&mut next, 20, 13);
        next.take(reply(&next));
        next.take(reply(&next));
        let waiting = draw(&mut next, 20, 13);
        assert_eq!(waiting, end);
        feed(&mut next, &text);
        let reopened = draw(&mut next, 20, 13);
        assert!(
            reopened.contains("log") && reopened.contains("l014"),
            "{reopened}"
        );
    }

    #[test]
    fn the_end_of_a_file_that_is_near_or_has_no_size_is_read_in_order() {
        let text = short_lines(1..=16);
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        assert_eq!(viewer.want(), Some(NEXT), "no further than a jump reads");
        feed(&mut viewer, &text);
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("13/16 (END)") && end.contains("l016"), "{end}");
        assert_eq!(viewer.parts.held(), 0..2, "and held on the way");

        // A file of the system, which makes its text as it is read.
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        viewer.take(part(0, &short_lines(1..=8), false));
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        let next = Want {
            length: SMALL.part,
            ..NEXT
        };
        assert_eq!(viewer.want(), Some(next));
    }

    #[test]
    fn a_file_small_enough_is_read_whole_ahead_of_the_screen() {
        let sizes = Sizes {
            ahead: 200,
            ..SMALL
        };
        let text = short_lines(1..=16);
        let first = |text: &[u8]| {
            let mut viewer = Viewer::new("f".to_owned(), sizes);
            let want = viewer.want().expect("the first part");
            viewer.take(crate::read::part_of(text, want));
            viewer
        };
        let mut viewer = first(&text);
        let top = draw(&mut viewer, 20, 6);
        assert!(top.contains("1/? "), "{top}");
        let ahead = Want {
            ahead: true,
            ..NEXT
        };
        assert_eq!(viewer.want(), Some(ahead), "though the screen shows no end");
        viewer.stop();
        assert_eq!(viewer.want(), None, "stopped until the next move");
        viewer.handle(Command::Scroll(Motion::Down));
        feed(&mut viewer, &text);
        let whole = draw(&mut viewer, 20, 6);
        assert!(whole.contains("2/16 37%"), "all its lines counted: {whole}");
        assert_eq!(viewer.parts.held(), 0..2);

        // Not one that the window does not hold, nor one that tells no size.
        let mut viewer = first(&short_lines(1..=17));
        draw(&mut viewer, 20, 6);
        assert_eq!(viewer.want(), None);
        let mut viewer = Viewer::new("f".to_owned(), sizes);
        viewer.take(part(0, &short_lines(1..=8), false));
        assert_eq!(viewer.want(), None);
    }

    #[test]
    fn the_end_no_further_than_it_reads_ahead_is_read_in_order() {
        let sizes = Sizes {
            ahead: 200,
            ..SMALL
        };
        let mut viewer = Viewer::new("f".to_owned(), sizes);
        let text = short_lines(1..=48);
        viewer.take(crate::read::part_of(&text, viewer.want().expect("a part")));
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        assert_eq!(viewer.want(), Some(NEXT));
        let more = draw(&mut viewer, 20, 6);
        assert!(more.contains("l008") && more.contains("(MORE)"), "{more}");
        viewer.take(crate::read::part_of(&text, NEXT));
        let more = draw(&mut viewer, 20, 6);
        assert!(more.contains("l016") && more.contains("(MORE)"), "{more}");
        feed(&mut viewer, &text);
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("45/48 (END)") && end.contains("l048"), "{end}");

        // A byte more, and it jumps.
        let mut viewer = Viewer::new("f".to_owned(), sizes);
        let text = [text, b"x".to_vec()].concat();
        viewer.take(crate::read::part_of(&text, viewer.want().expect("a part")));
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        assert_eq!(viewer.want().map(|want| want.after_feed), Some(true));
    }

    /// Reads the parts `viewer` wants from the file at `path`, as the app does.
    async fn read(viewer: &mut Viewer, path: &std::path::PathBuf) {
        use std::future::{pending, ready};
        for _ in 0..10_000 {
            let Some(want) = viewer.want() else {
                return;
            };
            let part =
                crate::read::read_part(&noc_vfs::LocalFs, path, want, pending(), |_| ready(()));
            viewer.take(part.await.unwrap().unwrap());
        }
        panic!("it wants {:?} for ever", viewer.want());
    }

    #[tokio::test]
    async fn a_file_read_part_by_part_has_every_line_once_whichever_way_it_is_read() {
        use std::fmt::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        // A window for all of it, so that the lines held can be told from those of the file.
        let sizes = Sizes {
            part: 4096,
            window: 1 << 30,
            ahead: 0,
        };
        // Lines of many lengths, down the file; some are longer than a part.
        let mut text = String::new();
        for n in 0..4000 {
            let length = if n % 700 == 350 { 9000 } else { n * 31 % 211 };
            writeln!(text, "{n:04} {}", "x".repeat(length)).unwrap();
        }
        std::fs::write(&path, &text).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let mut viewer = Viewer::new("f".to_owned(), sizes);
        for _ in 0..10_000 {
            read(&mut viewer, &path).await;
            draw(&mut viewer, 40, 12);
            if viewer.at_file_end() {
                break;
            }
            viewer.handle(Command::Scroll(Motion::WindowDown));
        }
        assert_eq!(viewer.lines(), lines, "read down");
        assert_eq!(viewer.parts.lines(), Some(lines.len()));

        // Up from a jump to the end; no line is longer than a part, which a jump would cut.
        let text = text.replace(&"x".repeat(9000), "long");
        std::fs::write(&path, &text).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let mut viewer = Viewer::new("f".to_owned(), sizes);
        read(&mut viewer, &path).await;
        draw(&mut viewer, 40, 12);
        viewer.handle(Command::Scroll(Motion::End));
        read(&mut viewer, &path).await;
        let end = draw(&mut viewer, 40, 12);
        assert!(end.contains("3999") && end.contains("EOF"), "{end}");
        assert_eq!(viewer.parts.lines(), None, "not counted");
        for _ in 0..10_000 {
            if !viewer.parts.more_before() {
                break;
            }
            viewer.handle(Command::Scroll(Motion::WindowUp));
            read(&mut viewer, &path).await;
            draw(&mut viewer, 40, 12);
        }
        assert_eq!(viewer.lines(), lines, "read up from the end");
        assert_eq!(viewer.parts.lines(), Some(lines.len()), "the parts met");
    }

    #[test]
    fn a_byte_far_from_what_was_read_is_jumped_to() {
        let text = short_lines(1..=48);
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Bar(150));
        let there = Want {
            offset: 150,
            after_feed: true,
            ..NEXT
        };
        assert_eq!(viewer.want(), Some(there));
        feed(&mut viewer, &text);
        let screen = draw(&mut viewer, 20, 6);
        assert!(
            screen.contains("150B/240B") && screen.contains("l031"),
            "{screen}"
        );
        // In the middle of a line: from the next one on.
        viewer.handle(Command::Bar(102));
        feed(&mut viewer, &text);
        let screen = draw(&mut viewer, 20, 6);
        assert!(
            screen.contains("105B/240B") && screen.contains("l022"),
            "{screen}"
        );
        // No nearer the end than a part, which then shows from the line with the byte.
        viewer.handle(Command::Bar(230));
        assert_eq!(viewer.want().map(|want| want.offset), Some(200));
        feed(&mut viewer, &text);
        let screen = draw(&mut viewer, 20, 6);
        assert!(
            screen.contains("l045") && screen.contains("EOF"),
            "{screen}"
        );
        // A byte near what was read is read up to in order, no further than the parts apart,
        // and its line has a number.
        viewer.handle(Command::Bar(60));
        let on = Want { most: 160, ..NEXT };
        assert_eq!(viewer.want(), Some(on));
        feed(&mut viewer, &text);
        let screen = draw(&mut viewer, 20, 6);
        assert!(
            screen.contains("13/? ") && screen.contains("l013"),
            "{screen}"
        );
    }

    #[test]
    fn a_jump_no_longer_wanted_leaves_the_text_as_it_is() {
        let text = short_lines(1..=48);
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        let last = viewer.want().expect("the last part");
        let more = draw(&mut viewer, 20, 6);
        assert!(more.contains("l008") && more.contains("(MORE)"), "{more}");
        let smaller = draw(&mut viewer, 20, 4);
        assert!(
            smaller.contains("l008") && smaller.contains("(MORE)"),
            "{smaller}"
        );
        assert_eq!(draw(&mut viewer, 20, 6), more);
        viewer.handle(Command::Scroll(Motion::Up));
        let before = draw(&mut viewer, 20, 6);
        assert!(
            before.contains("l004") && !before.contains("(MORE)"),
            "{before}"
        );
        viewer.take(crate::read::part_of(&text, last));
        assert_eq!(viewer.parts.len(), 1);
        assert_eq!(draw(&mut viewer, 20, 6), before);

        // Nor does one take the place of the end on screen.
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        viewer.handle(Command::Bar(120));
        let there = viewer.want().expect("the part there");
        viewer.handle(Command::Scroll(Motion::Up));
        viewer.take(crate::read::part_of(&text, there));
        let screen = draw(&mut viewer, 20, 6);
        assert!(
            screen.contains("l044") && screen.contains("l048"),
            "{screen}"
        );
    }

    #[test]
    fn a_file_that_grew_goes_on_past_what_was_its_end() {
        let text = short_lines(1..=24);
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        for _ in 0..8 {
            feed(&mut viewer, &text);
            draw(&mut viewer, 20, 6);
            viewer.handle(Command::Scroll(Motion::WindowDown));
        }
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("21/24 (END)") && end.contains("EOF"), "{end}");
        assert_eq!(viewer.parts.held(), 1..3);
        // The part read again on the way back finds more of the file: what was read stays.
        let text = short_lines(1..=28);
        for _ in 0..4 {
            viewer.handle(Command::Scroll(Motion::WindowUp));
        }
        let first = viewer.want().expect("the first part again");
        assert_eq!(viewer.take(crate::read::part_of(&text, first)), Taken::Read);
        assert_eq!(viewer.parts.len(), 3);
        let above = draw(&mut viewer, 20, 6);
        assert!(above.contains("9/? ") && above.contains("l009"), "{above}");
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("25/28 (END)") && end.contains("l028"), "{end}");
    }

    #[test]
    fn the_end_of_a_file_that_grows_meanwhile_is_reached() {
        let text = short_lines(1..=48);
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        let last = viewer.want().expect("the last part");
        // The part of the jump comes from a file that has a line more by now.
        let text = short_lines(1..=49);
        assert_eq!(viewer.take(crate::read::part_of(&text, last)), Taken::Read);
        assert_eq!(viewer.parts.len(), 2, "taken, though not the end");
        feed(&mut viewer, &text);
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("l049") && end.contains("EOF"), "{end}");
        assert!(end.contains("225B/245B (END)"), "{end}");
    }

    #[test]
    fn reads_the_file_again_when_it_changed() {
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        viewer.take(reply(&viewer));
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::WindowDown));
        let mut changed = reply(&viewer);
        changed.stamp.size = Some(115);
        assert_eq!(viewer.take(changed), Taken::Changed);
        assert!(viewer.loading());
        assert_eq!(viewer.want().map(|want| want.offset), Some(0));
        viewer.take(reply(&viewer));
        let screen = draw(&mut viewer, 20, 6);
        assert!(
            screen.contains(" 5/? ") && screen.contains("l005"),
            "where it was: {screen}"
        );

        // Where the lines have no numbers, it goes back to the byte.
        let text = short_lines(1..=48);
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::WindowUp));
        let mut changed = crate::read::part_of(&text, viewer.want().expect("the part before"));
        // As large as it was, written at another time.
        changed.stamp.modified = Some(std::time::SystemTime::UNIX_EPOCH);
        assert_eq!(viewer.take(changed), Taken::Changed);
        feed(&mut viewer, &text);
        let screen = draw(&mut viewer, 20, 6);
        assert!(
            screen.contains("200B/240B") && screen.contains("l041"),
            "{screen}"
        );
    }

    #[test]
    fn reloading_after_a_jump_keeps_the_end_or_the_line_scrolled_back_to() {
        let mut text = short_lines(1..=48);
        text.pop(); // The last part has 39 bytes across eight lines.
        let mut viewer = Viewer::new("f".into(), SMALL);
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("l045") && end.contains("(EOF)"), "{end}");
        viewer.reload();
        feed(&mut viewer, &text);
        assert_eq!(draw(&mut viewer, 20, 6), end);

        viewer.handle(Command::Scroll(Motion::Up));
        let above = draw(&mut viewer, 20, 6);
        assert!(
            above.contains("l044") && !above.contains("(EOF)"),
            "{above}"
        );
        viewer.reload();
        feed(&mut viewer, &text);
        assert_eq!(draw(&mut viewer, 20, 6), above);

        // Only one line remains in the part that held the top line.
        viewer.reload();
        feed(&mut viewer, &short_lines(1..=41));
        let shorter = draw(&mut viewer, 20, 6);
        assert!(
            shorter.lines().nth(1).unwrap().contains("l038"),
            "{shorter}"
        );
        assert!(
            shorter.contains("l041") && shorter.contains("(EOF)"),
            "{shorter}"
        );
    }

    #[test]
    fn a_reload_after_scrolling_to_the_previous_part_keeps_its_last_line() {
        let mut far = short_lines(1..=48);
        far.insert(199, b'x');
        for (text, top) in [(far, "l040x"), (short_lines(1..=31), "l023")] {
            let mut viewer = Viewer::new("f".into(), SMALL);
            feed(&mut viewer, &text);
            draw(&mut viewer, 20, 6);
            viewer.handle(Command::Scroll(Motion::End));
            feed(&mut viewer, &text);
            for _ in 0..5 {
                viewer.handle(Command::Scroll(Motion::Up));
                feed(&mut viewer, &text);
            }
            let before = draw(&mut viewer, 20, 6);
            assert!(before.lines().nth(1).unwrap().contains(top), "{before}");
            viewer.reload();
            feed(&mut viewer, &text);
            let after = draw(&mut viewer, 20, 6);
            assert!(after.lines().nth(1).unwrap().contains(top), "{after}");
        }
    }

    #[test]
    fn reloads_the_file_up_to_the_line_on_top_and_tells_what_it_is() {
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        assert_eq!(
            (viewer.binary(), viewer.size(), viewer.line()),
            (None, None, None)
        );
        feed(&mut viewer, &short_lines(1..=24));
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::WindowDown));
        feed(&mut viewer, &short_lines(1..=24));
        let before = draw(&mut viewer, 20, 6);
        let line = viewer.line().expect("a line on top");
        assert!(before.contains(&format!(" {}/? ", line + 1)), "{before}");
        assert_eq!((viewer.binary(), viewer.size()), (Some(false), Some(120)));
        viewer.reload();
        viewer.cancel_reload();
        assert_eq!(draw(&mut viewer, 20, 6), before);
        viewer.reload();
        assert!(viewer.loading());
        assert_eq!((viewer.binary(), viewer.line()), (None, None));
        let text: Vec<u8> = short_lines(1..=24)
            .iter()
            .map(|&byte| if byte == b'l' { b'm' } else { byte })
            .collect();
        feed(&mut viewer, &text);
        let after = draw(&mut viewer, 20, 6);
        assert_eq!(viewer.line(), Some(line), "where it was: {after}");
        assert!(after.contains(&format!("m{:03}", line + 1)), "{after}");

        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        feed(&mut viewer, b"\x7fELF\x02\x01\x01\0\n");
        assert_eq!(viewer.binary(), Some(true));
        // After a jump, the lines on screen have no numbers.
        let text = short_lines(1..=48);
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        assert_eq!(viewer.line(), None);
        assert_eq!(viewer.binary(), Some(false), "from the start it read first");
    }

    #[test]
    fn follows_the_end_of_a_file_as_it_grows_until_it_scrolls_away() {
        let stamp = |text: &[u8]| Stamp {
            size: Some(text.len() as u64),
            modified: None,
        };
        let text = short_lines(1..=24);
        // Read whole, so that the lines have numbers.
        let sizes = Sizes {
            ahead: 1 << 10,
            window: 1 << 10,
            ..SMALL
        };
        let mut viewer = Viewer::new("f".to_owned(), sizes);
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        assert_eq!(viewer.check(stamp(b"")), Checked::Same, "not following");
        viewer.follow(true);
        feed(&mut viewer, &text);
        let end = draw(&mut viewer, 20, 6);
        assert!(end.contains("21/24 (FOLLOW)"), "{end}");
        assert_eq!(viewer.check(stamp(&text)), Checked::Same);
        assert_eq!(viewer.want(), None);
        let grown = short_lines(1..=26);
        assert_eq!(viewer.check(stamp(&grown)), Checked::Grew);
        assert_eq!(
            viewer.want().map(|want| want.offset),
            Some(120),
            "on from the end"
        );
        feed(&mut viewer, &grown);
        let end = draw(&mut viewer, 20, 6);
        assert!(
            end.contains("23/26 (FOLLOW)") && end.contains("l026"),
            "{end}"
        );

        // What goes on with a last line that had no line feed has it read again.
        let mut open = grown.clone();
        open.extend_from_slice(b"l0");
        assert_eq!(viewer.check(stamp(&open)), Checked::Grew);
        feed(&mut viewer, &open);
        draw(&mut viewer, 20, 6);
        let mut closed = open.clone();
        closed.extend_from_slice(b"27\n");
        assert_eq!(viewer.check(stamp(&closed)), Checked::Grew);
        assert!(viewer.loading(), "read again");
        feed(&mut viewer, &closed);
        let end = draw(&mut viewer, 20, 6);
        let rows: Vec<&str> = end
            .lines()
            .filter_map(|row| row.trim_matches('"').split_whitespace().next())
            .collect();
        assert!(rows.contains(&"l026") && rows.contains(&"l027"), "{end}");
        assert!(!rows.contains(&"l0"), "one line: {end}");
        assert!(end.contains("(FOLLOW)"), "{end}");

        // A file cut short, as a log emptied, is read again, to its end.
        let short = short_lines(1..=3);
        assert_eq!(viewer.check(stamp(&short)), Checked::Changed);
        feed(&mut viewer, &short);
        let end = draw(&mut viewer, 20, 6);
        assert!(
            end.contains("1/3 (FOLLOW)") && end.contains("l003"),
            "{end}"
        );
        viewer.handle(Command::Scroll(Motion::Down));
        assert!(viewer.following(), "the end stays on screen");
        viewer.handle(Command::Scroll(Motion::Up));
        assert!(!viewer.following());
        assert_eq!(
            viewer.check(stamp(&text)),
            Checked::Same,
            "no longer follows"
        );
        assert!(draw(&mut viewer, 20, 6).contains("1/3 (END)"));
    }

    #[test]
    fn a_file_that_was_empty_is_read_back_to_its_start_once_it_grew() {
        let mut viewer = Viewer::new("f".to_owned(), SMALL);
        feed(&mut viewer, b"");
        assert!(draw(&mut viewer, 20, 6).contains("0/0 (END)"));
        viewer.follow(true);
        let text = short_lines(1..=24);
        let stamp = Stamp {
            size: Some(text.len() as u64),
            modified: None,
        };
        assert_eq!(viewer.check(stamp), Checked::Grew);
        feed(&mut viewer, &text);
        assert!(draw(&mut viewer, 20, 6).contains("l024"));
        // The parts read again on the way up are as they were.
        for _ in 0..8 {
            viewer.handle(Command::Scroll(Motion::WindowUp));
            for _ in 0..100 {
                let Some(want) = viewer.want() else {
                    break;
                };
                let part = crate::read::part_of(&text, want);
                assert_eq!(viewer.take(part), Taken::Read, "{want:?}");
            }
            draw(&mut viewer, 20, 6);
        }
        viewer.handle(Command::Scroll(Motion::End));
        feed(&mut viewer, &text);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::Home));
        feed(&mut viewer, &text);
        let top = draw(&mut viewer, 20, 6);
        assert!(top.contains("1/24") && top.contains("l001"), "{top}");
    }

    #[test]
    fn a_jump_into_a_long_line_followed_by_short_ones_shows_the_long_line() {
        let mut text = short_lines(1..=20);
        let long = "x".repeat(29);
        text.extend_from_slice(long.as_bytes());
        text.push(b'\n');
        for count in [5, 44] {
            let mut text = text.clone();
            text.extend_from_slice(&b"y\n".repeat(count));
            let read = |want| crate::part_of_lines(&text, want);
            let mut viewer = Viewer::new("diff".into(), SMALL);
            feed_with(&mut viewer, read);
            draw(&mut viewer, 40, 7);
            for at in [110, 126] {
                // Byte 110 happens to be the bottom of the track in the shorter example.
                viewer.go_to(Goal::Byte {
                    offset: at,
                    skip: None,
                });
                feed_with(&mut viewer, read);
                assert_eq!(viewer.lines()[viewer.top.0], long, "{at}, {count}");
            }
        }
    }

    #[test]
    fn a_wrapped_line_after_a_jump_keeps_the_bar_and_fills_a_wider_screen() {
        let mut text = short_lines(1..=20);
        text.extend_from_slice(&[b'x'; 29]);
        text.push(b'\n');
        text.extend_from_slice(&b"y\n".repeat(5));
        let read = |want| crate::part_of_lines(&text, want);
        let mut viewer = Viewer::new("diff".into(), SMALL);
        feed_with(&mut viewer, read);
        draw(&mut viewer, 6, 7);
        viewer.handle(Command::Bar(101));
        feed_with(&mut viewer, read);
        let narrow = draw(&mut viewer, 6, 7);
        assert!(viewer.bar().is_some() && !narrow.contains('y'), "{narrow}");
        draw(&mut viewer, 40, 7);
        feed_with(&mut viewer, read);
        let wide = draw(&mut viewer, 40, 7);
        assert_eq!(wide.matches('y').count(), 5, "{wide}");
    }

    #[test]
    fn dragging_the_thumb_along_a_wrapped_diff_line_moves_by_screen_row() {
        let mut text = short_lines(1..=20);
        text.extend_from_slice(&[b'x'; 299]);
        text.push(b'\n');
        text.extend_from_slice(&b"y\n".repeat(5));
        let read = |want| crate::part_of_lines(&text, want);
        let mut viewer = Viewer::new("diff".into(), SMALL);
        feed_with(&mut viewer, read);
        draw(&mut viewer, 7, 7);
        viewer.handle(Command::Bar(110));
        feed_with(&mut viewer, read);
        for _ in 0..20 {
            viewer.handle(Command::Scroll(Motion::Down));
        }
        draw(&mut viewer, 7, 7);
        for y in [4, 3] {
            let before = viewer.top;
            let bar = viewer.bar().unwrap();
            viewer.handle(Command::Bar(bar.dragged(0, y)));
            feed_with(&mut viewer, read);
            let screen = draw(&mut viewer, 7, 7);
            assert_eq!(viewer.top.0, before.0);
            assert_eq!(
                viewer.top.1 > before.1,
                y == 4,
                "{before:?} -> {:?}",
                viewer.top
            );
            assert_eq!(
                viewer
                    .bar()
                    .unwrap()
                    .part(ratatui::layout::Position::new(6, y)),
                Some(scrollbar::Part::Thumb(0)),
                "{screen}"
            );
        }
        // On reload the saved boundary may now lie inside a line. Keep its first row on top.
        viewer.reload_keeping_top();
        feed_with(&mut viewer, |want| crate::part_of_lines(&text[5..], want));
        assert_eq!(viewer.parts.byte_at(viewer.top.0), 95);
        assert_eq!(viewer.top.1, 0);
    }

    #[test]
    fn holding_the_thumb_still_inside_a_wrapped_diff_line_keeps_the_same_row() {
        for tail in [b"tail\n".to_vec(), b"y\n".repeat(88)] {
            let mut text = short_lines(1..=20);
            text.extend_from_slice(&[b'x'; 297]);
            text.push(b'\n');
            text.extend(tail);
            let read = |want| crate::part_of_lines(&text, want);
            let mut viewer = Viewer::new("diff".into(), SMALL);
            feed_with(&mut viewer, read);
            draw(&mut viewer, 7, 7);
            viewer.handle(Command::Bar(110));
            feed_with(&mut viewer, read);
            let mut previous = None;
            for _ in 0..4 {
                draw(&mut viewer, 7, 7);
                viewer.handle(Command::Bar(viewer.bar().unwrap().dragged(0, 4)));
                feed_with(&mut viewer, read);
                if let Some(top) = previous {
                    assert_eq!(viewer.top, top);
                }
                previous = Some(viewer.top);
            }
        }
    }

    #[test]
    fn a_drag_keeps_the_thumb_under_the_pointer_between_wraps() {
        let text = format!("{}\n{}", "x".repeat(209), "y\n".repeat(45));
        let read = |want| crate::part_of_lines(text.as_bytes(), want);
        let mut viewer = Viewer::new("diff".into(), SMALL);
        feed_with(&mut viewer, read);
        draw(&mut viewer, 106, 7);
        feed_with(&mut viewer, read);
        draw(&mut viewer, 106, 7);
        let byte = viewer.bar().unwrap().dragged(0, 3);
        assert_eq!(byte, 41);
        viewer.handle(Command::Bar(byte));
        feed_with(&mut viewer, read);
        let screen = draw(&mut viewer, 106, 7);
        assert_eq!(viewer.top, (0, 1));
        let bar = viewer.bar().unwrap();
        assert_eq!(
            bar.part(ratatui::layout::Position::new(105, 3)),
            Some(scrollbar::Part::Thumb(0)),
            "{screen}"
        );
    }

    #[test]
    fn a_press_between_a_stream_update_and_redraw_keeps_lines_distinct_from_bytes() {
        let text = short_lines(1..=16);
        for (height, press, drag, top) in [(6, 2, 3, 5), (7, 4, 5, 11)] {
            let mut viewer = Viewer::new("diff".into(), SMALL);
            viewer.stream(Some(40));
            feed_with(&mut viewer, |want| crate::part_of_lines(&text[..40], want));
            draw(&mut viewer, 20, height);
            let page = usize::from(height - 1);
            let bar = viewer.bar().unwrap();
            assert_eq!(bar.position(), (8, page, 0));
            viewer.stream(Some(80));
            let at = ratatui::layout::Position::new(19, press);
            let Some(scrollbar::Part::Thumb(grab)) = bar.part(at) else {
                panic!("expected the thumb");
            };
            viewer.grab_bar();
            draw(&mut viewer, 20, height);
            let bar = viewer.bar().unwrap();
            assert_eq!(bar.position(), (80, page * 5, 0));
            viewer.handle(Command::Bar(bar.dragged(grab, drag)));
            feed_with(&mut viewer, |want| crate::part_of_lines(&text, want));
            let screen = draw(&mut viewer, 20, height);
            assert_eq!(viewer.line(), Some(top), "{screen}");
        }
    }

    #[test]
    fn a_drag_before_redraw_can_return_to_lines_dropped_as_the_stream_grew() {
        let text = short_lines(1..=24);
        let batch = |count| {
            let mut rows = Rows::default();
            for _ in 0..count {
                rows.push(linked("a", "b")); // Five bytes, as in short_lines.
            }
            rows
        };
        for split in [false, true] {
            let mut viewer = Viewer::new("diff".into(), SMALL);
            let mut rows = Arc::new(batch(16));
            let feed = |viewer: &mut Viewer, rows: &Arc<Rows>, end| {
                if split {
                    read_rows(viewer, rows);
                } else {
                    feed_with(viewer, |want| crate::part_of_lines(&text[..end], want));
                }
            };
            viewer.stream(Some(80));
            feed(&mut viewer, &rows, 80);
            draw(&mut viewer, 20, 6);
            viewer.handle(Command::Scroll(Motion::End));
            feed(&mut viewer, &rows, 80);
            draw(&mut viewer, 20, 6);
            let bar = viewer.bar().unwrap();
            viewer.grab_bar();
            if split {
                viewer.append_rows(&mut rows, batch(8), false);
            }
            viewer.stream(Some(120));
            feed(&mut viewer, &rows, 120);
            assert!(viewer.parts.more_before());
            // Halfway down the track is line 6, or pair 5½ rounded up to 6.
            viewer.handle(Command::Bar(bar.dragged(0, 3)));
            feed(&mut viewer, &rows, 120);
            assert_eq!(viewer.line(), Some(6), "split={split}");
        }
    }

    #[test]
    fn a_drag_to_the_bottom_keeps_its_scale_as_the_diff_grows() {
        let mut text = format!("{}\n{}", "x".repeat(209), "y\n".repeat(5));
        text.push_str(&format!("{}\n", "z".repeat(43)).repeat(5));
        let first = text.len();
        text.push_str("y\n");
        let mut viewer = Viewer::new("diff".into(), SMALL);
        draw(&mut viewer, 7, 7);
        viewer.handle(Command::ToggleWrap);
        for end in [first, text.len()] {
            viewer.stream(Some(end as u64));
            let read = |want| crate::part_of_lines(&text.as_bytes()[..end], want);
            feed_with(&mut viewer, read);
            draw(&mut viewer, 7, 7);
            viewer.handle(Command::Bar(viewer.bar().unwrap().dragged(0, 4)));
            feed_with(&mut viewer, read);
            let screen = draw(&mut viewer, 7, 7);
            assert!(
                viewer.at_file_end() && viewer.bottom() == viewer.end(),
                "{screen}"
            );
            assert_eq!(viewer.bar().unwrap().position().0, first);
        }
        assert!(viewer.release_bar());
        draw(&mut viewer, 7, 7);
        assert_eq!(viewer.bar().unwrap().position().0, text.len());
    }

    #[test]
    fn a_drag_to_the_last_page_keeps_the_same_scale_over_shorter_lines() {
        let text = format!("{}\n{}", "x".repeat(209), "y\n".repeat(45));
        let read = |want| crate::part_of_lines(text.as_bytes(), want);
        let mut viewer = Viewer::new("diff".into(), SMALL);
        feed_with(&mut viewer, read);
        draw(&mut viewer, 7, 7);
        viewer.handle(Command::ToggleWrap);
        feed_with(&mut viewer, read);
        for _ in 0..4 {
            draw(&mut viewer, 7, 7);
            let bar = viewer.bar().unwrap();
            viewer.handle(Command::Bar(bar.dragged(0, 4)));
            feed_with(&mut viewer, read);
            assert!(viewer.at_file_end() && viewer.bottom() == viewer.end());
        }
        let thumb = |viewer: &mut Viewer| {
            draw(viewer, 7, 7);
            let bar = viewer.bar().unwrap();
            bar.part(ratatui::layout::Position::new(6, 4))
        };
        assert_eq!(thumb(&mut viewer), Some(scrollbar::Part::Thumb(0)));
        viewer.handle(Command::Scroll(Motion::Up));
        assert_eq!(thumb(&mut viewer), Some(scrollbar::Part::PageUp));
    }

    #[test]
    fn dragging_to_the_bottom_reaches_the_last_lines_even_when_their_lengths_differ() {
        let mut text = short_lines(1..=20);
        text.extend_from_slice(&[b'x'; 299]);
        text.push(b'\n');
        text.extend_from_slice(&b"y\n".repeat(5));
        let read = |want| crate::part_of_lines(&text, want);
        let mut viewer = Viewer::new("diff".into(), SMALL);
        feed_with(&mut viewer, read);
        draw(&mut viewer, 7, 7);
        viewer.handle(Command::Bar(viewer.bar().unwrap().dragged(0, 5)));
        feed_with(&mut viewer, read);
        let screen = draw(&mut viewer, 7, 7);
        assert_eq!(screen.matches('y').count(), 5, "{screen}");
        assert_eq!(
            viewer
                .bar()
                .unwrap()
                .part(ratatui::layout::Position::new(6, 5)),
            Some(scrollbar::Part::Thumb(0)),
            "{screen}"
        );
    }

    #[test]
    fn a_switch_to_a_distant_header_starts_with_its_text_and_can_scroll_up_to_the_rule() {
        let mut text = short_lines(1..=80);
        text.extend_from_slice(b"\x1b[L--- a\n");
        text.extend(short_lines(82..=100));
        let mut viewer = Viewer::new("diff".into(), SMALL);
        viewer.set_lines(100, Some(80), |_| 400);
        feed_with(&mut viewer, |want| {
            assert_eq!((want.offset, want.length), (400, SMALL.part));
            crate::part_of_painted(&text, want)
        });
        assert_eq!((viewer.line(), viewer.top.1), (Some(80), 1));
        viewer.handle(Command::Scroll(Motion::Up));
        feed_with(&mut viewer, |want| crate::part_of_painted(&text, want));
        assert_eq!((viewer.line(), viewer.top.1), (Some(80), 0));
        viewer.handle(Command::Scroll(Motion::Up));
        assert_eq!(viewer.line(), Some(79));
    }

    #[test]
    fn a_jump_to_the_live_end_stops_when_the_last_page_fits_exactly() {
        let tail = format!("{}\n", "y".repeat(19)).repeat(4);
        let text = format!("{}\n{tail}", "x".repeat(1023));
        let mut viewer = Viewer::new("diff".into(), SMALL);
        viewer.set_lines(5, Some(3), |_| 1064);
        viewer.stream(Some(text.len() as u64));
        let read = |want| crate::part_of_lines(text.as_bytes(), want);
        feed_with(&mut viewer, read);
        draw(&mut viewer, 40, 6);
        assert_eq!(viewer.line(), Some(3));
        viewer.handle(Command::Scroll(Motion::End));
        let want = viewer.want().unwrap();
        assert_eq!(want.offset, 1024);
        viewer.take(read(want));
        assert_eq!(viewer.line(), Some(1));
        assert_eq!(viewer.want(), None, "the long first line is off screen");
    }

    #[test]
    fn a_jump_near_the_end_fills_the_screen_with_whole_unwrapped_lines() {
        let text = format!("{}\n", "x".repeat(59)).repeat(10);
        let read = |want| crate::part_of_lines(text.as_bytes(), want);
        for command in [
            Command::Scroll(Motion::End),
            Command::Bar(542),
            Command::Bar(482),
        ] {
            let mut viewer = Viewer::new("diff".into(), SMALL);
            feed_with(&mut viewer, read);
            draw(&mut viewer, 20, 6);
            viewer.handle(Command::ToggleWrap);
            feed_with(&mut viewer, read);
            assert_ne!(viewer.bottom(), viewer.end(), "the next lines fit now");
            viewer.handle(command);
            feed_with(&mut viewer, read);
            let screen = draw(&mut viewer, 20, 6);
            assert_eq!(
                viewer.parts.byte_at(viewer.top.0),
                360,
                "{command:?}: {screen}"
            );
        }
    }

    #[test]
    fn jumps_and_reads_back_meet_at_the_start_of_a_long_painted_line() {
        let mut text = short_lines(1..=8);
        // The ninth line takes bytes 40..100. The last part starts at 110.
        text.extend_from_slice(format!("\x1b[31m{}\n", "a".repeat(54)).as_bytes());
        text.extend(short_lines(10..=19));
        let read = |want| crate::part_of_painted(&text, want);
        let mut viewer = Viewer::new("diff".into(), SMALL);
        feed_with(&mut viewer, read);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        feed_with(&mut viewer, read);
        assert_eq!(viewer.parts.apart_start(), Some(110));
        viewer.handle(Command::Bar(90));
        feed_with(&mut viewer, read);
        assert_eq!(viewer.line(), Some(8));
        assert_eq!(viewer.lines()[viewer.top.0], "a".repeat(54));
        viewer.handle(Command::Bar(105));
        feed_with(&mut viewer, read);
        assert_eq!(viewer.line(), Some(10));
        assert_eq!(viewer.parts.lines(), Some(19));

        viewer.handle(Command::ToggleWrap);
        viewer.handle(Command::Top(7));
        feed_with(&mut viewer, read);
        viewer.reload_keeping_top();
        feed_with(&mut viewer, read);
        assert_eq!(viewer.line(), Some(7));
        assert!(draw(&mut viewer, 20, 6).contains("l011"));

        let mut viewer = Viewer::new("diff".into(), SMALL);
        feed_with(&mut viewer, read);
        draw(&mut viewer, 20, 6);
        viewer.handle(Command::Scroll(Motion::End));
        feed_with(&mut viewer, read);
        for _ in 0..5 {
            viewer.handle(Command::Scroll(Motion::Up));
            feed_with(&mut viewer, read);
        }
        assert_eq!(viewer.lines()[viewer.top.0], "l011");
        viewer.reload();
        feed_with(&mut viewer, read);
        assert_eq!(viewer.lines()[viewer.top.0], "l011");
        for _ in 0..2 {
            viewer.handle(Command::Scroll(Motion::Up));
            feed_with(&mut viewer, read);
        }
        assert_eq!(viewer.line(), Some(8));
        assert_eq!(viewer.lines()[viewer.top.0], "a".repeat(54));
    }

    #[test]
    fn painted_lines_keep_their_colors_as_parts_come_and_go() {
        use std::fmt::Write as _;

        use ratatui::style::Color;

        /// Reads what `viewer` wants of `text`, draws it, and checks that each line on screen,
        /// `lNN`, is in its color; how many it checked.
        fn checked(viewer: &mut Viewer, text: &[u8]) -> usize {
            let mut terminal = Terminal::new(TestBackend::new(20, 6)).unwrap();
            for _ in 0..3 {
                feed_with(viewer, |want| crate::part_of_painted(text, want));
                terminal
                    .draw(|frame| viewer.render(frame, frame.area(), &STYLES, '*', &bytes, &pair))
                    .unwrap();
            }
            let buffer = terminal.backend().buffer();
            let mut count = 0;
            for y in 1..6 {
                let digits: String = (1..3).map(|x| buffer[(x, y)].symbol()).collect();
                if let Ok(n) = digits.parse::<u8>() {
                    assert_eq!(buffer[(0, y)].fg, Color::Indexed(n % 7 + 1), "line {n}");
                    count += 1;
                }
            }
            count
        }

        let mut text = String::new();
        for n in 0..60 {
            writeln!(text, "\x1b[3{}ml{n:02}\x1b[0m", n % 7 + 1).unwrap();
        }
        let sizes = Sizes {
            part: 64,
            window: 256,
            ahead: 0,
        };
        let mut viewer = Viewer::new("diff".to_owned(), sizes);
        assert!(checked(&mut viewer, text.as_bytes()) > 0);
        // A jump to the end, then back up through the parts before it, and down again: the
        // window drops parts on either side.
        viewer.handle(Command::Scroll(Motion::End));
        assert!(checked(&mut viewer, text.as_bytes()) > 0);
        for _ in 0..12 {
            viewer.handle(Command::Scroll(Motion::PageUp));
            assert!(checked(&mut viewer, text.as_bytes()) > 0);
        }
        for _ in 0..12 {
            viewer.handle(Command::Scroll(Motion::PageDown));
            assert!(checked(&mut viewer, text.as_bytes()) > 0);
        }
        viewer.handle(Command::Scroll(Motion::Home));
        assert!(checked(&mut viewer, text.as_bytes()) > 0);
    }

    fn linked(left: &str, right: &str) -> Row {
        let cells = [
            (left, "1", Style::new().red()),
            (right, "2", Style::new().green()),
        ]
        .map(|(text, label, style)| {
            let mut cell = Cell {
                label: label.into(),
                ..Cell::default()
            };
            cell.push(text, style);
            Some(cell)
        });
        Row::Pair {
            cells,
            gutter: 2,
            heading: false,
            closing: false,
        }
    }

    fn read_rows(viewer: &mut Viewer, rows: &Arc<Rows>) {
        for _ in 0..100 {
            let Some(want) = viewer.want() else {
                return;
            };
            viewer.take(rows.part(want));
        }
        panic!("the viewer keeps asking for parts");
    }

    #[test]
    fn a_window_shares_the_growing_document_and_keeps_its_wrapped_position() {
        let mut rows = Rows::default();
        rows.push(linked("one two three four five", "xyz"));
        let mut rows = Arc::new(rows);
        let original = Arc::as_ptr(&rows);
        let mut viewer = Viewer::new("columns".into(), SIZES);
        viewer.stream(Some(rows.byte_len()));
        read_rows(&mut viewer, &rows);
        draw(&mut viewer, 22, 4);
        viewer.handle(Command::Scroll(Motion::Down));
        assert_eq!(viewer.top, (0, 1));
        let mut tail = Rows::default();
        tail.push(linked("cat", "dog"));
        viewer.append_rows(&mut rows, tail, true);
        assert_eq!(Arc::as_ptr(&rows), original);
        viewer.stream(Some(rows.byte_len()));
        read_rows(&mut viewer, &rows);
        draw(&mut viewer, 22, 4);
        assert_eq!(viewer.top, (0, 1));
        viewer.handle(Command::ToggleWrap);
        let screen = draw(&mut viewer, 22, 5);
        assert!(screen.contains("cat") && screen.contains("dog"), "{screen}");
        assert!(
            screen.contains(&"─".repeat(22)) && screen.contains("(MORE)"),
            "{screen}"
        );
        viewer.stream(None);
        assert!(draw(&mut viewer, 22, 5).contains("(EOF)"));
    }

    #[test]
    fn a_pair_counts_once_and_scrolls_by_screen_row_on_either_side() {
        let mut rows = Rows::default();
        rows.push(linked("cat", "black cat"));
        rows.push(linked("very long", "dog"));
        let mut viewer = Viewer::new("columns".into(), SIZES);
        read_rows(&mut viewer, &Arc::new(rows));
        let screen = draw(&mut viewer, 22, 4);
        assert!(screen.contains("1/2"), "{screen}");
        assert!(screen.contains("│1 cat     │2 black"), "{screen}");
        assert!(screen.contains("│          │  »cat"), "{screen}");
        assert!(viewer.bar().is_some());
        viewer.handle(Command::Scroll(Motion::Down));
        assert_eq!(viewer.top, (0, 1));
        let screen = draw(&mut viewer, 22, 4);
        assert!(screen.contains("│  »long"), "{screen}");
        assert_eq!(viewer.line(), Some(0));
        assert!(draw(&mut viewer, 48, 4).contains("1/2 (END)"));
        assert_eq!(viewer.top, (0, 0));
        assert!(viewer.bar().is_none());
    }

    #[test]
    fn a_break_mark_leaves_room_for_the_first_grapheme_in_each_column() {
        let mut rows = Rows::default();
        rows.push(linked("ab", "12文xy"));
        let mut viewer = Viewer::new("columns".into(), SIZES);
        read_rows(&mut viewer, &Arc::new(rows));
        // One cell on the left, two on the right.
        let (screen, marks) = draw_marks(&mut viewer, 10, 6);
        assert!(screen.contains("│  b │  文"), "{screen}");
        assert!(screen.contains("│    │  »x"), "{screen}");
        assert!(screen.contains("│    │  »y"), "{screen}");
        assert_eq!(marks[1..=4], ["", "", "»", "»"], "{screen}");
    }

    #[test]
    fn a_closing_row_keeps_offscreen_text_out_of_the_horizontal_scroll() {
        let mut rows = Rows::default();
        rows.push(linked("short", "text"));
        rows.rule();
        rows.push(linked("a line outside the screen", ""));
        let mut viewer = Viewer::new("columns".into(), SIZES);
        read_rows(&mut viewer, &Arc::new(rows));
        viewer.handle(Command::ToggleWrap);
        let screen = draw(&mut viewer, 22, 3);
        assert!(screen.contains(&"─".repeat(21)), "{screen}");
        viewer.handle(Command::ScrollEnd);
        assert_eq!(viewer.column, 0);
        viewer.handle(Command::Scroll(Motion::Down));
        assert_eq!(viewer.line(), Some(0));
        viewer.handle(Command::ScrollEnd);
        assert!(viewer.column > 0);
    }

    #[test]
    fn rules_span_both_columns_with_or_without_guides() {
        let mut rows = Rows::default();
        rows.push(linked("a", "b"));
        rows.rule();
        rows.push(linked("c", "d"));
        let mut viewer = Viewer::new("columns".into(), SIZES);
        read_rows(&mut viewer, &Arc::new(rows));
        let wide = draw(&mut viewer, 5, 5);
        assert!(wide.contains("\"│a │b\"\n\"─────\"\n\"│c │d\""), "{wide}");
        let narrow = draw(&mut viewer, 4, 5);
        assert!(narrow.contains("\"a b \"\n\"────\"\n\"c d \""), "{narrow}");
    }

    #[test]
    fn a_divider_takes_a_screen_row_but_only_visible_text_scrolls_sideways() {
        let mut viewer = Viewer::new("text".to_owned(), SIZES);
        let text = b"short\n\x1b[L12345678901234567890\nlast\n";
        while let Some(want) = viewer.want() {
            viewer.take(crate::read::part_of_painted(text, want));
        }
        // Two screen rows, 19 cells beside the scroll bar.
        assert!(draw(&mut viewer, 20, 3).contains("1/3"));
        assert_eq!(viewer.total_rows(), 5);
        viewer.handle(Command::ToggleWrap);
        draw(&mut viewer, 20, 3);
        assert_eq!(viewer.total_rows(), 4);
        viewer.handle(Command::ScrollEnd);
        assert_eq!(viewer.column, 0, "only the divider is visible below short");
        viewer.handle(Command::Scroll(Motion::Down));
        viewer.handle(Command::ScrollEnd);
        assert_eq!(viewer.column, 1);
        assert_eq!(viewer.line(), Some(1));
    }

    #[test]
    fn a_full_width_group_scrolls_sideways_only_while_its_text_is_visible() {
        let mut rows = Rows::default();
        rows.push(linked("short", "text"));
        let mut cell = Cell::default();
        cell.push("abcdefghijklmnopqrstuv", Style::new());
        rows.rule();
        rows.push(Row::Full {
            cell,
            closing: true,
        });
        rows.push(linked("short", "text"));
        let mut viewer = Viewer::new("columns".into(), SIZES);
        read_rows(&mut viewer, &Arc::new(rows));
        viewer.handle(Command::ToggleWrap);
        // Two screen rows, 17 cells of text beside the scroll bar.
        for (row, column) in [
            ("│1 short", 0),
            ("abcdefghijklmnop»", 5),
            ("«ghijklmnopqrstuv", 5),
            ("│1 short", 0),
        ] {
            let screen = draw(&mut viewer, 18, 3);
            assert!(screen.contains(row), "{screen}");
            viewer.handle(Command::ScrollEnd);
            assert_eq!(viewer.column, column, "{screen}");
            viewer.handle(Command::Scroll(Motion::Down));
        }
    }

    #[test]
    fn dragging_through_short_pairs_keeps_the_thumb_under_the_pointer() {
        let mut rows = Rows::default();
        for _ in 0..100 {
            rows.push(linked("one", "two"));
        }
        let mut viewer = Viewer::new("columns".into(), SIZES);
        read_rows(&mut viewer, &Arc::new(rows));
        draw(&mut viewer, 22, 11);
        for y in [3, 3, 6, 9, 2] {
            let bar = viewer.bar().unwrap();
            viewer.handle(Command::Bar(bar.dragged(0, y)));
            let screen = draw(&mut viewer, 22, 11);
            let at = ratatui::layout::Position::new(21, y);
            assert_eq!(
                viewer.bar().unwrap().part(at),
                Some(scrollbar::Part::Thumb(0)),
                "{screen}"
            );
        }
    }

    #[test]
    fn jumping_back_into_a_long_pair_before_an_earlier_jump() {
        let mut rows = Rows::default();
        // Four ten-byte pairs fill the first part. The next pair occupies bytes 40..100.
        for i in 0..35 {
            rows.push(linked(&"a".repeat(if i == 4 { 54 } else { 4 }), "xyz"));
        }
        let rows = Arc::new(rows);
        let mut viewer = Viewer::new("columns".into(), SMALL);
        read_rows(&mut viewer, &rows);
        for (byte, line) in [(110, 6), (90, 4), (105, 5)] {
            viewer.handle(Command::Bar(byte));
            read_rows(&mut viewer, &rows);
            assert_eq!(viewer.line(), Some(line), "byte {byte}");
        }
    }

    #[test]
    fn dragging_through_a_tall_pair_reaches_its_last_screen_row() {
        let mut rows = Rows::default();
        rows.push(linked("short", &"word ".repeat(2000)));
        let mut viewer = Viewer::new("columns".into(), SIZES);
        read_rows(&mut viewer, &Arc::new(rows));
        draw(&mut viewer, 22, 8);
        let bar = viewer.bar().unwrap();
        viewer.handle(Command::Bar(bar.dragged(0, 4)));
        assert_eq!(viewer.line(), Some(0));
        assert!(viewer.top.1 > 0 && viewer.bottom() < viewer.last_row());
        viewer.handle(Command::Bar(bar.dragged(0, 7)));
        assert_eq!(viewer.bottom(), viewer.last_row());
        viewer.handle(Command::Bar(bar.dragged(0, 1)));
        assert_eq!(viewer.top, (0, 0));
    }

    #[test]
    fn paired_columns_keep_their_marks_and_colors_after_a_jump() {
        use ratatui::style::Color;

        let mut rows = Rows::default();
        for _ in 0..1024 {
            rows.push(linked("a line", "to jump past"));
        }
        let long = "x".repeat(LONG_LINE + 2);
        rows.push(linked(&format!("{long}❤️12345"), &format!("{long}abcdefg")));
        let rows = Arc::new(rows);
        let mut viewer = Viewer::new("columns".to_owned(), SMALL);
        viewer.handle(Command::ToggleWrap);
        viewer.handle(Command::Scroll(Motion::End));
        read_rows(&mut viewer, &rows);
        assert_eq!(viewer.parts.first_line(), None, "it jumped");
        assert_eq!(viewer.line(), Some(1025), "the end marker on a page of one");
        let mut terminal = Terminal::new(TestBackend::new(22, 3)).unwrap();
        let mut paint = |viewer: &mut Viewer| {
            terminal
                .draw(|frame| viewer.render(frame, frame.area(), &STYLES, '*', &bytes, &pair))
                .unwrap();
        };
        paint(&mut viewer);
        viewer.handle(Command::ScrollEnd);
        paint(&mut viewer);
        let buffer = terminal.backend().buffer();
        assert_eq!(viewer.column, long.len());
        assert_eq!(buffer[(5, 1)].fg, Color::Red);
        assert_eq!(buffer[(15, 1)].fg, Color::Green);
        let screen = terminal.backend().to_string();
        assert!(screen.contains("│1 « 12345 │2 «bcdefg"), "{screen}");
        assert_eq!(buffer[(10, 1)].bg, Color::Blue);
        assert_eq!(viewer.line(), Some(1024));
        viewer.handle(Command::Scroll(Motion::PageUp));
        read_rows(&mut viewer, &rows);
        viewer.handle(Command::Scroll(Motion::WindowUp));
        viewer.handle(Command::ScrollStart);
        assert!(
            draw(&mut viewer, 22, 3).contains("│1 a line"),
            "back a part"
        );
    }

    #[test]
    fn painted_text_keeps_its_colors_wrapped_and_cut() {
        use ratatui::style::Color;
        let text = b"\x1b[31m-red\x1b[0m \x1b[48;5;22m+green\x1b[0m\nplain\n";
        let mut viewer = Viewer::new("diff".to_owned(), SIZES);
        while let Some(want) = viewer.want() {
            viewer.take(crate::read::part_of_painted(text, want));
        }
        let red = Style::default().fg(Color::Indexed(1));
        let green = Style::default().bg(Color::Indexed(22));
        let cells = |viewer: &mut Viewer, width: u16| {
            let mut terminal = Terminal::new(TestBackend::new(width, 5)).unwrap();
            terminal
                .draw(|frame| viewer.render(frame, frame.area(), &STYLES, '*', &bytes, &pair))
                .unwrap();
            let buffer = terminal.backend().buffer().clone();
            move |x: u16, y: u16| {
                let cell = &buffer[(x, y)];
                (cell.symbol().to_owned(), cell.style().fg, cell.style().bg)
            }
        };
        // A cell keeps the terminal's own colors as Reset.
        let style = |text: &str, style: Style| {
            let or_reset = |color: Option<Color>| color.or(Some(Color::Reset));
            (text.to_owned(), or_reset(style.fg), or_reset(style.bg))
        };
        let at = cells(&mut viewer, 20);
        assert_eq!(at(0, 1), style("-", red));
        assert_eq!(at(4, 1), style(" ", Style::default()));
        assert_eq!(at(5, 1), style("+", green));
        assert_eq!(at(0, 2), style("p", Style::default()));
        // Wrapped, the second row of the line goes on in green.
        let at = cells(&mut viewer, 8);
        assert_eq!(at(5, 1), style("+", green));
        assert_eq!((at(0, 2).0.as_str(), at(1, 2)), ("»", style("e", green)));
        // Cut, the mark over the third column.
        viewer.handle(Command::ToggleWrap);
        viewer.handle(Command::ScrollRight(2));
        let at = cells(&mut viewer, 8);
        assert_eq!(at(0, 1).0, "«");
        assert_eq!((at(1, 1), at(3, 1)), (style("d", red), style("+", green)));
        assert_eq!(at(7, 1).0, "»");
    }
}
