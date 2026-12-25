//! A panel that lists a local or remote directory.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use jiff::tz::TimeZone;
use noc_locale::Formats;
use noc_scroll::scrollbar::Bar;
use noc_vfs::{Code, DirEntry, Location, RemotePath, Space, VfsError};
use ratatui::layout::Rect;
use unicode_segmentation::UnicodeSegmentation as _;

use super::cd;
use super::cells;
use super::decor::Decor;
use super::describe;
use super::dialog::Field;
use super::glyphs;
use super::keymap::Action;
use super::machine::{Identity, Names};
use super::scroll::Window;
use super::search::Input;
use super::spinner::{Spin, Wait};
use super::theme::Theme;
use changes::{Changes, OnLine};
use layout::Layout;

mod changes;
mod jumps;
mod layout;
mod marks;
mod pointer;
mod quick_search;
mod rename;
mod render;
mod visual;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use changes::{FADE_STEP, HOLD, LIT};

/// Jumps the jump list of a panel keeps, as vim's keeps 100.
const MAX_JUMPS: usize = 100;

/// Narrow panels drop columns to keep at least this many cells for names.
const MIN_NAME_WIDTH: usize = 8;

/// Cells a text cut short on the status line keeps, its mark among them: the name and the target
/// of a symlink, with less room the name alone; the names of an owner and its group, with less
/// room neither.
const MIN_CUT: usize = 4;

/// A request to list `location` for a panel; the reply must carry `generation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ListRequest {
    pub(crate) generation: u64,
    pub(crate) location: Location,
    /// Where a host opens, if the location is the host itself (the empty path) and the
    /// directory is still there: the last one shown on it, for `remember_dir`.
    pub(crate) resume: Option<RemotePath>,
}

/// The reply to a [`ListRequest`]: where the listing is from, which may be more exact than
/// the request (a host's start directory as a path), and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) location: Location,
    pub(crate) listing: Listing,
    /// The directory itself, as its parent lists it, which `..` stands for; `None` for a `/`,
    /// and where it could not be read.
    pub(crate) this: Option<DirEntry>,
    /// The space of the file system that holds the directory; `None` when unknown.
    pub(crate) space: Option<Space>,
    /// The names of the owners of the entries and of their groups, those that are known.
    pub(crate) owners: Names,
}

/// What a location holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Listing {
    /// The entries of a directory, in any order.
    Dir(Vec<DirEntry>),
}

/// Why a location could not be listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ListError {
    pub(crate) kind: ListErrorKind,
    /// The reason in words.
    pub(crate) reason: String,
    /// The number the system or the server gave the failure, if any.
    pub(crate) code: Option<Code>,
    /// Where the listing failed, if more exact than the request: the directory a host opens
    /// in, as a path.
    pub(crate) location: Option<Location>,
}

impl ListError {
    pub(crate) fn vfs(error: &VfsError) -> Self {
        let kind = match error {
            VfsError::NotFound(..) => ListErrorKind::NotFound,
            VfsError::PermissionDenied(..) => ListErrorKind::Denied,
            _ => ListErrorKind::Other,
        };
        let reason = describe::vfs_reason(error);
        Self {
            kind,
            reason: reason.text,
            code: reason.code,
            location: None,
        }
    }

    pub(crate) fn other(reason: String) -> Self {
        Self {
            kind: ListErrorKind::Other,
            reason,
            code: None,
            location: None,
        }
    }

    /// The same failure, at `location`.
    #[must_use]
    pub(crate) fn at(self, location: Location) -> Self {
        Self {
            location: Some(location),
            ..self
        }
    }
}

/// What kind of failure a [`ListError`] is: a directory that is not there is passed by on the
/// way up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListErrorKind {
    /// The directory is not there.
    NotFound,
    /// The directory may not be read.
    Denied,
    /// Anything else, such as a connection that broke: trying again may help.
    Other,
}

/// A listing that failed, for the app to report with the ways out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    /// Where the panel tried to go, a host by the directory it opens in where known; Retry goes
    /// there again.
    pub(crate) destination: Destination,
    /// The location as the message names it: a subdirectory by its name alone.
    pub(crate) shown: String,
    pub(crate) error: ListError,
    /// The parent of the location, with the cursor on its name.
    pub(crate) parent: Option<Destination>,
    /// The panel stands on the location, as when its directory was removed or the panel never
    /// got to show it: staying there shows nothing.
    pub(crate) stranded: bool,
    /// The panel went up to the location on its way to the nearest directory that is there.
    pub(crate) climbing: bool,
}

/// What the app knows about a host beyond the ssh config.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HostState {
    pub(crate) status: HostStatus,
    /// `user@hostname[:port]` from `ssh -G` in this run; `None` until it tells.
    pub(crate) address: Option<String>,
    /// The `ProxyJump` that `ssh -G` gave with `address`, terminal-safe; `None` without one.
    pub(crate) jump: Option<String>,
    /// `ssh -G` failed for it in this run; why is in the log.
    pub(crate) unresolved: bool,
    /// Why the last attempt failed, or the connection was lost, while it is `Failed` or
    /// `Stalled`: terminal-safe, on one line.
    pub(crate) reason: Option<String>,
    /// Who the connection runs as on the host, once `id` told it.
    pub(crate) identity: Option<Identity>,
}

/// The connection state of a host.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum HostStatus {
    #[default]
    Idle,
    Connecting,
    Connected,
    /// The last attempt failed, or the connection was lost.
    Failed,
    /// As `Failed`, while a dialog asks whether to try again; panels still wait for it.
    Stalled,
}

/// Quick search while it runs, as vim keeps its incremental search. Positions between rows
/// are in half rows: `2 * row + 1` is the start of a row, and `2 * row + 2` is in the row after
/// its start, where Ctrl+g and Ctrl+t leave vim's `search_start`.
#[derive(Debug)]
struct Search {
    field: Field,
    /// The row it started on, where Esc puts the cursor back: vim's `save_cursor`.
    origin: usize,
    /// Where it searches from: down to the first match after it, or up to the first before
    /// it; vim's `search_start`.
    from: usize,
    /// The row of the match the cursor is on, if what is typed matches: vim's `match_start`.
    found: Option<usize>,
    /// The count typed before `/` or `?`: it goes to that match, as vim's `3/` does.
    count: usize,
    /// It goes up the rows, as vim's `?`.
    back: bool,
    /// The rows on screen that Esc puts back, as vim's `old_viewstate`.
    view: Window,
    /// How it matches what is typed, and whether case counts: as the last quick search did,
    /// until the keys after Ctrl+s switch them.
    input: Input,
}

impl Search {
    fn new(origin: usize, count: usize, back: bool, view: Window, input: Input) -> Self {
        Self {
            field: Field::plain(""),
            origin,
            from: 2 * origin + 1,
            found: None,
            count: count.max(1),
            back,
            view,
            input,
        }
    }

    /// The row where it searches from, where the cursor stays while nothing matches.
    fn start_row(&self) -> usize {
        self.from.saturating_sub(1) / 2
    }
}

/// How quick search ended on Enter: what it searched for, which way, and what it found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SearchEnd {
    pub(crate) text: String,
    pub(crate) back: bool,
    /// How it matched, and whether case counted, which `n` and `N` match the same way.
    pub(crate) input: Input,
    /// Whether it went round past the end, or the start, if it found a match.
    pub(crate) found: Option<bool>,
}

/// What drawing a panel needs from the app.
pub(crate) struct View<'a> {
    /// What the app knows about a host.
    pub(crate) hosts: &'a dyn Fn(&str) -> HostState,
    /// The local directories whose changes are not seen, as the system would not watch them.
    pub(crate) unwatched: &'a HashSet<PathBuf>,
    pub(crate) decor: Decor,
    pub(crate) theme: &'a Theme,
    /// What spinners look like in this frame.
    pub(crate) spin: Spin,
    pub(crate) tz: &'a TimeZone,
    /// How dates and numbers are written.
    pub(crate) formats: &'a Formats,
    /// Whether the status line shows the whole name under the cursor, as `K` asks.
    pub(crate) whole: bool,
    /// Whether what changed fades, as `animations.changes` says.
    pub(crate) fades: bool,
    /// Who Noon Commander runs as, which local panels set apart the mode and owner of.
    pub(crate) identity: Option<&'a Identity>,
}

/// What a directory is sorted by. Directories always come first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortKey {
    Name,
    Extension,
    Time,
    Size,
}

/// How a panel orders names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameOrder {
    /// As the language of the formats orders them, with the numbers in them by value.
    Natural,
    /// By their characters, ignoring case.
    Characters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sort {
    key: SortKey,
    descending: bool,
}

impl Sort {
    /// Sorting by `key`: a new key starts as Far does, newest and largest first, names A to
    /// Z; the same key again reverses the order.
    fn by(self, key: SortKey) -> Self {
        let descending = if key == self.key {
            !self.descending
        } else {
            matches!(key, SortKey::Time | SortKey::Size)
        };
        Self { key, descending }
    }

    fn arrow(self) -> char {
        if self.descending {
            glyphs::DESCENDING
        } else {
            glyphs::ASCENDING
        }
    }
}

/// Which row gets the cursor once a listing arrives.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Focus {
    /// The first row: `..`, or the first entry in a `/`.
    First,
    /// The entry with this name, or the first row if it is gone.
    Name(Vec<u8>),
    /// The entry with this name, or, if it is gone, the row it was on (or the last one), so
    /// that the cursor stays where it was when an entry is deleted.
    Near { name: Vec<u8>, row: usize },
}

impl Focus {
    fn matches(&self, row: Row<'_>) -> bool {
        match (self, row) {
            (Self::Name(name) | Self::Near { name, .. }, Row::Entry(entry)) => entry.name == *name,
            _ => false,
        }
    }
}

#[derive(Debug)]
struct Pending {
    generation: u64,
    location: Location,
    focus: Focus,
    /// Where the panel was, put in the jump list on the way: a listing that fails takes it
    /// out again, as vim keeps no jump that did not happen.
    jumped: Option<Destination>,
    /// The panel goes up to the nearest directory that is there.
    climbing: bool,
    /// It reads the directory shown again as it changed, which the user did not ask for: the
    /// title turns no dots, and the cursor stays on the entry it is on when the rows come.
    quiet: bool,
    /// The incoming rows may already be stale. Until they arrive, the rows on screen keep
    /// their own refresh request in case the change of directory fails.
    changed: bool,
}

/// Where a panel can go: a location, and the row to put the cursor on there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Destination {
    location: Location,
    focus: Focus,
}

impl Destination {
    /// `location`, with the cursor on its first row.
    pub(crate) fn to(location: Location) -> Self {
        Self {
            location,
            focus: Focus::First,
        }
    }

    /// `location`, with the cursor on the entry `name`; on the first row if it is not there.
    pub(crate) fn onto(location: Location, name: &str) -> Self {
        Self::onto_entry(location, name.as_bytes())
    }

    /// The same, for a name as the directory lists it, which need not be UTF-8.
    pub(crate) fn onto_entry(location: Location, name: &[u8]) -> Self {
        Self {
            location,
            focus: Focus::Name(name.to_vec()),
        }
    }

    pub(crate) fn location(&self) -> &Location {
        &self.location
    }

    /// The parent directory of `location`, with the cursor on its name; `None` for a `/` and
    /// for the home directory of a host, which has no path.
    fn parent_of(location: &Location) -> Option<Self> {
        let parent = location.parent()?;
        let focus = match location {
            Location::Local(path) => path
                .file_name()
                .map_or(Focus::First, |name| Focus::Name(name.as_bytes().to_vec())),
            Location::Remote { path, .. } => path
                .file_name()
                .map_or(Focus::First, |name| Focus::Name(name.to_vec())),
        };
        Some(Self {
            location: parent,
            focus,
        })
    }
}

/// A row of the listing.
#[derive(Debug, Clone, Copy)]
enum Row<'a> {
    /// `..`: the parent directory, which a `/` has none of; and the directory shown, as its
    /// parent lists it, which the commands of files act on there, where it is known.
    Parent(Option<&'a DirEntry>),
    Entry(&'a DirEntry),
}

/// An entry renamed in its row: its name, or `None` for the directory shown, renamed in the row
/// of `..`; and the field with the new one.
#[derive(Debug)]
struct Renaming {
    name: Option<Vec<u8>>,
    field: Field,
}

/// One listing with a cursor.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent states of a panel, not one state machine"
)]
pub(crate) struct Panel {
    /// What is shown; a requested location replaces it once its listing arrives.
    location: Location,
    /// Directories first, then as `sort` says.
    listing: Listing,
    /// The directory itself, as its parent lists it, which `..` stands for.
    this: Option<DirEntry>,
    /// The space of the file system that holds the directory shown, on the bottom of the frame.
    space: Option<Space>,
    /// The names of the owners of its entries and of their groups that its listing came with.
    owners: Names,
    /// The entries of the listing that are shown, in order: hidden files may be left out.
    shown: Vec<usize>,
    /// The panel is on a host that is not connected, and shows the entries it kept toned down
    /// until it reads the directory again.
    disconnected: bool,
    sort: Sort,
    show_hidden: bool,
    names_by: NameOrder,
    /// Names of the marked entries; only shown ones, and never `..`.
    marked: HashSet<Vec<u8>>,
    /// The home directory, which `~` in dialogs stands for.
    home: PathBuf,
    /// Row under the cursor; row 0 is `..`, if there is one.
    cursor: usize,
    /// The rows on screen, as vim's window scrolls them.
    window: Window,
    /// Rows on screen at the last render.
    page: usize,
    /// Where the rows were at the last render, for the mouse.
    list: Rect,
    /// The scroll bar of the last render, on the right of the frame.
    bar: Option<Bar>,
    generation: u64,
    pending: Option<Pending>,
    /// The directory changed since it was read, which [`refresh`](Self::refresh) reads again.
    changed: bool,
    /// The panel already reported that its directory is missing.
    missing: bool,
    /// Whether reading the directory shown again lights what changed in it, as
    /// `ui.highlight_changes` says.
    lights: bool,
    /// What changed in it, while it shows.
    changes: Changes,
    /// Listings that came; none until the first, as the panel has no rows of its own before.
    listings: u64,
    /// What the user does in the panel, such as F7, by what it makes, until it is done: its
    /// result reads the directory again.
    working: Vec<Location>,
    /// Since when the panel waits, for a listing or for its work: one wait from the first to
    /// the last, so that the dots go on from one to the next.
    wait: Wait,
    /// Quick search, while it runs.
    search: Option<Search>,
    /// The entry under the cursor, while its name is edited in its row.
    renaming: Option<Renaming>,
    /// The row where Visual mode started, while it selects the rows from there to the cursor.
    visual: Option<usize>,
    /// The rows Visual mode selected last, for `g v`: where it started, and the cursor.
    last_visual: Option<(usize, usize)>,
    /// Visual mode, or the last one for `g v`, goes by lines, as vim's `V`, rather than by
    /// characters, as `v`: only the mode line tells them apart, as rows are lines either way.
    visual_line: bool,
    /// How many rows the last command of Visual mode took, for a count before `v`.
    reselect: Option<usize>,
    /// Where the panel was before its jumps, oldest first, as vim's jump list keeps them, and
    /// the place in it after Ctrl+o: its length while no jump went back.
    jumps: Vec<Destination>,
    jump: usize,
    /// Where the lines between columns ran at the last render, so that they can be joined to
    /// a top of the frame drawn again over the panel's.
    column_lines: Vec<u16>,
    /// How far the names are scrolled left, in cells, as vim's `zl` scrolls lines that do not
    /// wrap, their icons or markers staying in front; from their start again in another
    /// directory.
    shift: usize,
    /// The icons and the width of the names at the last render, which the scrolling of the
    /// names goes by.
    names: (Decor, usize),
    /// What the rows and the status line show beside the names.
    layout: Layout,
}

impl Panel {
    /// A panel for `location`, and the request for its first listing. `~` in dialogs stands for
    /// `home`; `show_hidden` shows names that start with a dot.
    pub(crate) fn new(location: Location, home: PathBuf, show_hidden: bool) -> (Self, ListRequest) {
        Self::at(Destination::to(location), home, show_hidden)
    }

    /// A panel for `destination`, with the cursor where it says once the listing arrives, and
    /// the request for that listing.
    pub(crate) fn at(
        destination: Destination,
        home: PathBuf,
        show_hidden: bool,
    ) -> (Self, ListRequest) {
        let Destination { location, focus } = destination;
        let mut panel = Self {
            location: location.clone(),
            listing: Listing::Dir(Vec::new()),
            this: None,
            space: None,
            owners: Names::default(),
            shown: Vec::new(),
            disconnected: false,
            sort: Sort {
                key: SortKey::Name,
                descending: false,
            },
            show_hidden,
            names_by: NameOrder::Natural,
            marked: HashSet::new(),
            home,
            cursor: 0,
            window: Window::default(),
            page: 1,
            list: Rect::default(),
            bar: None,
            generation: 0,
            pending: None,
            changed: false,
            missing: false,
            lights: false,
            changes: Changes::default(),
            listings: 0,
            working: Vec::new(),
            wait: Wait::default(),
            search: None,
            renaming: None,
            visual: None,
            last_visual: None,
            visual_line: false,
            reselect: None,
            jumps: Vec::new(),
            jump: 0,
            column_lines: Vec::new(),
            shift: 0,
            names: (Decor::new(false), 0),
            layout: Layout::default(),
        };
        let request = panel.open(location, focus);
        (panel, request)
    }

    /// A panel that shows what this one shows, sorted the same way and with the cursor on
    /// the same row, but without marks; and the request it waits for, if this one waits.
    pub(crate) fn duplicate(&self) -> (Self, Option<ListRequest>) {
        let mut panel = Self {
            location: self.location.clone(),
            listing: self.listing.clone(),
            this: self.this.clone(),
            space: self.space,
            owners: self.owners.clone(),
            shown: self.shown.clone(),
            disconnected: self.disconnected,
            sort: self.sort,
            show_hidden: self.show_hidden,
            names_by: self.names_by,
            marked: HashSet::new(),
            home: self.home.clone(),
            cursor: self.cursor,
            window: self.window,
            page: self.page,
            list: Rect::default(),
            bar: None,
            generation: 0,
            pending: None,
            changed: self.changed,
            missing: self.missing,
            lights: self.lights,
            changes: Changes::default(),
            listings: self.listings,
            working: Vec::new(),
            wait: Wait::default(),
            search: None,
            renaming: None,
            visual: None,
            last_visual: None,
            visual_line: false,
            reselect: None,
            jumps: Vec::new(),
            jump: 0,
            column_lines: Vec::new(),
            shift: 0,
            names: (Decor::new(false), 0),
            layout: self.layout.clone(),
        };
        // A listing the user did not ask for is asked again as quietly, once the tab shows.
        let quiet = self.pending.as_ref().is_some_and(|pending| pending.quiet);
        let request = self
            .pending
            .as_ref()
            .filter(|_| !quiet)
            .map(|pending| panel.open(pending.location.clone(), pending.focus.clone()));
        (panel, request)
    }

    fn open(&mut self, location: Location, focus: Focus) -> ListRequest {
        self.generation += 1;
        self.search = None;
        if location != self.location {
            self.renaming = None;
            self.visual = None;
            self.last_visual = None;
        }
        if !self.waits() {
            self.wait = Wait::default();
        }
        self.pending = Some(Pending {
            generation: self.generation,
            location: location.clone(),
            focus,
            jumped: None,
            climbing: false,
            quiet: false,
            changed: false,
        });
        ListRequest {
            generation: self.generation,
            location,
            resume: None,
        }
    }

    /// Takes the reply to a [`ListRequest`]; replies to older requests are dropped. On error the
    /// panel keeps its rows and returns the failure, except when a background listing finds the
    /// same directory still missing.
    pub(crate) fn listed(
        &mut self,
        generation: u64,
        result: Result<Listed, ListError>,
    ) -> Option<Failure> {
        let pending = self
            .pending
            .take_if(|pending| pending.generation == generation)?;
        // Even a listing set aside during quick search proves the directory came back.
        if result.is_ok() {
            self.missing = false;
        }
        match result {
            // Quick search goes by rows; it reads the directory again once it ends.
            Ok(_) if pending.quiet && self.search.is_some() => {
                self.changed = true;
                None
            }
            Ok(Listed {
                location,
                listing,
                this,
                space,
                owners,
            }) => {
                let focus = if pending.quiet {
                    self.focus()
                } else {
                    pending.focus
                };
                let again = location == self.location && self.listings > 0;
                // Reading the same directory again keeps the rows on screen and the marks on
                // names still there.
                if location != self.location {
                    self.window.reset();
                    self.shift = 0;
                    self.marked.clear();
                    self.renaming = None;
                    self.visual = None;
                    self.last_visual = None;
                }
                let visual = self.visual_focus();
                self.location = location;
                self.changed = pending.changed;
                let before = std::mem::replace(&mut self.listing, listing);
                let shown = std::mem::take(&mut self.shown);
                self.this = this;
                self.space = space;
                self.owners = owners;
                self.disconnected = false;
                self.listings += 1;
                self.arrange();
                if self.lights && again {
                    self.compare(&before, &shown);
                } else {
                    self.changes = Changes::default();
                }
                self.cursor = self.row_of(&focus);
                self.restore_visual(visual);
                self.keep_renaming();
                None
            }
            Err(mut error) => {
                if pending.jumped.is_some()
                    && self.jump == self.jumps.len()
                    && self.jumps.last() == pending.jumped.as_ref()
                {
                    self.jumps.pop();
                    self.jump = self.jumps.len();
                }
                let stranded = pending.location == self.location;
                // Leave a failed reload to the error dialog instead of starting another one.
                self.changed &= !stranded;
                // A climb skips missing directories without showing a dialog.
                if stranded && !pending.climbing && error.kind == ListErrorKind::NotFound {
                    if pending.quiet && self.missing {
                        return None;
                    }
                    self.missing = true;
                }
                // Even for a bare host name, the error and its recovery options need a path.
                let location = error.location.take().unwrap_or(pending.location);
                let shown = match (&location, &self.location) {
                    // The title shows the directory, so a subdirectory needs only its name.
                    (Location::Local(path), Location::Local(current)) => path
                        .strip_prefix(current)
                        .ok()
                        .filter(|relative| !relative.is_empty())
                        .map(|relative| cells::sanitize(relative.as_os_str().as_bytes())),
                    _ => None,
                };
                let shown = shown.unwrap_or_else(|| place_text(&location, &self.home));
                // The reason may quote ssh, which may quote the server.
                let reason = cells::sanitize_lines(&error.reason);
                Some(Failure {
                    parent: Destination::parent_of(&location),
                    stranded,
                    climbing: pending.climbing,
                    destination: Destination {
                        location,
                        focus: pending.focus,
                    },
                    shown,
                    error: ListError { reason, ..error },
                })
            }
        }
    }

    /// Takes what changed since `before`, the listing the panel showed, of which it showed the
    /// entries `shown`.
    fn compare(&mut self, before: &Listing, shown: &[usize]) {
        let first = usize::from(self.has_parent());
        let rows = self.rows();
        let Listing::Dir(old) = before;
        let before: Vec<(usize, &DirEntry)> = (shown.iter().enumerate())
            .map(|(row, &index)| (first + row, &old[index]))
            .collect();
        let Listing::Dir(entries) = &self.listing;
        let after = (self.shown.iter().enumerate())
            .map(|(row, &index)| {
                let entry = &entries[index];
                (entry.name.as_slice(), (first + row, entry))
            })
            .collect();
        self.changes.read_again(&before, &after, rows);
    }

    /// Lights what changed as the panel reads its directory again from the next listing on, if
    /// `on`; otherwise it forgets what it lit.
    pub(crate) fn light_changes(&mut self, on: bool) {
        self.lights = on;
        if !on {
            self.changes = Changes::default();
        }
    }

    /// The row that `focus` puts the cursor on.
    fn row_of(&self, focus: &Focus) -> usize {
        let rows = self.rows();
        (0..rows)
            .find(|&index| self.row(index).is_some_and(|row| focus.matches(row)))
            .unwrap_or(match focus {
                Focus::Near { row, .. } => (*row).min(rows.saturating_sub(1)),
                _ => 0,
            })
    }

    /// The request the panel waits for, if any.
    pub(crate) fn pending_request(&self) -> Option<ListRequest> {
        self.pending.as_ref().map(|pending| ListRequest {
            generation: pending.generation,
            location: pending.location.clone(),
            resume: None,
        })
    }

    /// Whether the panel shows `location` and waits for no listing elsewhere, which reading it
    /// again would cancel.
    pub(crate) fn stays_on(&self, location: &Location) -> bool {
        self.location == *location
            && self
                .pending
                .as_ref()
                .is_none_or(|pending| pending.location == *location)
    }

    /// The wait for a listing or for work, whose dots the title shows.
    pub(crate) fn wait(&self) -> Option<&Wait> {
        self.waits().then_some(&self.wait)
    }

    fn waits(&self) -> bool {
        self.waits_for_listing() || !self.working.is_empty()
    }

    /// Whether the panel waits for a listing that the user asked for, not one of
    /// [`refresh`](Self::refresh).
    pub(crate) fn waits_for_listing(&self) -> bool {
        self.pending.as_ref().is_some_and(|pending| !pending.quiet)
    }

    /// A restored tab has no rows of its own to show before its skeleton appears.
    pub(crate) fn needs_previous_rows(&self, spin: &Spin) -> bool {
        self.listings == 0 && self.waits_for_listing() && spin.wait_dots(&self.wait).is_none()
    }

    /// The rows between the column headings and the status line, at the last render.
    pub(crate) fn list_area(&self) -> Rect {
        self.list
    }

    /// Takes a change of `dir`, if the panel shows it or goes to it: a listing on its way may
    /// have read it before, so [`refresh`](Self::refresh) reads it again once it is shown.
    pub(crate) fn mark_changed(&mut self, dir: &Location) {
        self.changed |= self.location == *dir;
        if let Some(pending) = &mut self.pending {
            pending.changed |= pending.location == *dir;
        }
    }

    /// When the panel drawn at `drawn` must draw again for what changed in it to show as it
    /// should, fading if `fades`.
    pub(crate) fn changes_due(&self, drawn: Instant, fades: bool) -> Option<Instant> {
        self.changes.due(drawn, fades)
    }

    /// Whether the directory shown changed since it was read.
    pub(crate) fn changed(&self) -> bool {
        self.changed
    }

    /// Reads the directory shown again as it changed, once nothing holds it back: a listing it
    /// waits for, which may have read it before the change, quick search, which goes by rows,
    /// or a host not connected. The title turns no dots, and the cursor stays on the entry it
    /// is on when the rows come.
    pub(crate) fn refresh(&mut self) -> Option<ListRequest> {
        if !self.changed || self.pending.is_some() || self.search.is_some() || self.disconnected {
            return None;
        }
        // Where the cursor is, for Retry should it fail; the rows put it where it is then.
        let request = self.open(self.location.clone(), self.focus());
        if let Some(pending) = &mut self.pending {
            pending.quiet = true;
        }
        Some(request)
    }

    /// Whether the panel waits for rows that are not those it shows: those of another
    /// location, or its first. Until they come, its rows take no keys, and once its wait shows
    /// a skeleton stands in their place; a listing that fails shows them again.
    pub(crate) fn veiled(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| self.listings == 0 || pending.location != self.location)
    }

    /// Starts work that makes `location`, such as a directory of F7, which the title waits for.
    pub(crate) fn begin_work(&mut self, location: Location) {
        if !self.waits() {
            self.wait = Wait::default();
        }
        self.working.push(location);
    }

    /// Ends the work that made `location`, once its result has asked for the directory again.
    pub(crate) fn end_work(&mut self, location: &Location) {
        if let Some(index) = self.working.iter().position(|work| work == location) {
            self.working.swap_remove(index);
        }
    }

    /// Stops waiting for work on `host`, whose connection took its result away.
    fn forget_work(&mut self, host: &str) {
        self.working
            .retain(|work| !matches!(work, Location::Remote { host: on, .. } if on == host));
    }

    /// Stops waiting for a listing; its reply will be dropped.
    pub(crate) fn cancel(&mut self) {
        self.pending = None;
    }

    /// Whether the panel shows a directory on `host`.
    fn on_host(&self, host: &str) -> bool {
        matches!(&self.location, Location::Remote { host: shown, .. } if shown == host)
    }

    /// Keeps the entries of its host, which is not connected, toned down, with the cursor and the
    /// marks: they may be gone by now. A rename, which needs the host, ends.
    fn go_offline(&mut self) {
        self.renaming = None;
        self.disconnected = true;
    }

    /// Keep a pending change of directory through a disconnect. Otherwise read the directory on
    /// `host` again once it is back, with the cursor where it was.
    pub(crate) fn lose_host(&mut self, host: &str) {
        self.forget_work(host);
        if self.on_host(host) {
            self.go_offline();
            if self.stays_on(&self.location) {
                let here = self.here();
                self.open(here.location, here.focus);
                return;
            }
        }
        if let Some(pending) = &mut self.pending
            && matches!(&pending.location, Location::Remote { host: on, .. } if on == host)
        {
            // A reply from the old connection cannot finish the new listing.
            self.generation += 1;
            pending.generation = self.generation;
        }
    }

    /// Takes the end of the connection to `host`: on it, the panel keeps its entries, toned
    /// down, until it reads its directory again; a panel that waits for the host stops waiting.
    pub(crate) fn drop_host(&mut self, host: &str) {
        self.forget_work(host);
        let waits = matches!(
            &self.pending,
            Some(Pending { location: Location::Remote { host: wanted, .. }, .. }) if wanted == host
        );
        if waits {
            self.pending = None;
        }
        if self.on_host(host) {
            self.go_offline();
        }
    }

    /// The host the panel is on, if it is not connected, and the panel does not wait to read its
    /// directory either.
    pub(crate) fn not_connected(&self) -> Option<&str> {
        match &self.location {
            Location::Remote { host, .. } if self.disconnected && self.pending.is_none() => {
                Some(host)
            }
            _ => None,
        }
    }

    /// Whether the panel holds entries, if only those it kept from a host not connected.
    pub(crate) fn has_entries(&self) -> bool {
        let Listing::Dir(entries) = &self.listing;
        !entries.is_empty()
    }

    /// Other names of a changed file and `..` in a changed directory need a refresh too.
    /// A local listing on its way may already have read them with their old modes.
    pub(crate) fn permissions_changed(&mut self, dirs: &[Location], inodes: &HashSet<(u64, u64)>) {
        if let Some(pending) = &mut self.pending {
            pending.changed |= matches!(pending.location, Location::Local(_));
        }
        if !matches!(self.location, Location::Local(_)) {
            return;
        }
        let Listing::Dir(entries) = &self.listing;
        self.changed |= dirs.contains(&self.location)
            || self
                .this
                .iter()
                .chain(entries)
                .filter_map(|entry| entry.metadata.inode)
                .any(|inode| inodes.contains(&inode));
    }

    /// The last local directory in the jump list, with the cursor where it was.
    pub(crate) fn last_local(&self) -> Option<Destination> {
        self.jumps
            .iter()
            .rev()
            .find(|jump| matches!(jump.location, Location::Local(_)))
            .cloned()
    }

    /// Shows or hides names that start with a dot; the cursor stays on its entry if it can.
    pub(crate) fn set_show_hidden(&mut self, show: bool) {
        if self.show_hidden != show {
            self.show_hidden = show;
            self.rearrange();
        }
    }

    /// Sorts names as the language of the formats orders them, with the numbers in them by
    /// value, or by their characters.
    pub(crate) fn set_natural_sort(&mut self, natural: bool) {
        let names_by = if natural {
            NameOrder::Natural
        } else {
            NameOrder::Characters
        };
        if self.names_by != names_by {
            self.names_by = names_by;
            self.rearrange();
        }
    }

    /// Sorts the listing again, after the formats, and so the order of names, changed.
    pub(crate) fn sort_again(&mut self) {
        self.rearrange();
    }

    /// Sorts and filters a listing again, keeping the cursor on its entry, or on its row if the
    /// entry is no longer shown.
    fn rearrange(&mut self) {
        self.changes.forget_gone();
        let focus = self.focus();
        let visual = self.visual_focus();
        self.arrange();
        self.restore_visual(visual);
        let rows = self.rows();
        self.cursor = (0..rows)
            .find(|&row| self.row(row).is_some_and(|row| focus.matches(row)))
            .unwrap_or_else(|| self.cursor.min(rows.saturating_sub(1)));
        self.keep_renaming();
    }

    /// Sorts a directory listing and picks the entries to show; entries that are not shown
    /// lose their marks.
    fn arrange(&mut self) {
        let Listing::Dir(entries) = &mut self.listing;
        let formats = noc_locale::current();
        let natural = (self.names_by == NameOrder::Natural).then_some(&*formats);
        sort(entries, self.sort, natural);
        let show_hidden = self.show_hidden;
        self.shown = (0..entries.len())
            .filter(|&index| show_hidden || !entries[index].name.starts_with(b"."))
            .collect();
        if !self.marked.is_empty() {
            let shown: HashSet<&[u8]> = self
                .shown
                .iter()
                .map(|&index| entries[index].name.as_slice())
                .collect();
            self.marked.retain(|name| shown.contains(name.as_slice()));
        }
    }

    /// Scrolls the names `to` cells left, but no further than [`Self::shift_limit`].
    fn shift_names(&mut self, to: usize) {
        self.shift = to.min(self.shift_limit());
    }

    /// How far the names can scroll left: until the end of the longest name on screen is at the
    /// right edge, as `ze` puts it, so that scrolling never leaves the column empty. The cursor's
    /// row counts even before a render brings it on screen.
    fn shift_limit(&self) -> usize {
        let on_screen = (self.window.top()..self.lines())
            .take(self.page)
            .filter_map(|line| match self.changes.at_line(line) {
                OnLine::Row(row) => Some(row),
                OnLine::Gone(_) => None,
            });
        on_screen
            .chain([self.cursor])
            .filter_map(|index| self.row(index))
            .map(|row| self.shift_to_end(row))
            .max()
            .unwrap_or(0)
    }

    /// How far the names scroll for the end of `row`'s name to be at the right edge, as the
    /// last render drew them: its icon or marker stays in front, and only the name scrolls.
    fn shift_to_end(&self, row: Row<'_>) -> usize {
        let (decor, column) = self.names;
        let [prefix, name] = shown_name(row, decor);
        let room = column.saturating_sub(cells::width(&prefix));
        cells::width(&name).saturating_sub(room)
    }

    /// How far the names are scrolled left, in cells.
    #[cfg(test)]
    pub(crate) fn shift(&self) -> usize {
        self.shift
    }

    /// What the panel shows.
    pub(crate) fn location(&self) -> &Location {
        &self.location
    }

    /// The entry under the cursor; `None` on `..`, and while the panel is veiled.
    pub(crate) fn entry_under_cursor(&self) -> Option<&DirEntry> {
        if self.veiled() {
            return None;
        }
        match self.row(self.cursor)? {
            Row::Entry(entry) => Some(entry),
            Row::Parent(_) => None,
        }
    }

    /// The name of the entry under the cursor; `None` on `..`.
    #[cfg(test)]
    pub(crate) fn name_under_cursor(&self) -> Option<&[u8]> {
        self.entry_under_cursor().map(|entry| entry.name.as_slice())
    }

    /// Where `text`, typed in a dialog, points from this directory, as [`resolve`] reads it.
    pub(crate) fn resolve(&self, text: &str) -> Location {
        resolve(&self.location, &self.home, text)
    }

    /// What an operation acts on, and the directory it is in: the marked entries in the order
    /// shown, or else what is [`under_cursor`](Self::under_cursor).
    pub(crate) fn chosen(&self) -> (Location, Vec<&DirEntry>) {
        let Listing::Dir(entries) = &self.listing;
        let here = self.location.clone();
        if self.veiled() {
            return (here, Vec::new());
        }
        if !self.marked.is_empty() {
            let marked = (self.shown.iter())
                .map(|&index| &entries[index])
                .filter(|entry| self.marked.contains(&entry.name))
                .collect();
            return (here, marked);
        }
        match self.under_cursor() {
            Some((dir, entry)) => (dir, vec![entry]),
            None => (here, Vec::new()),
        }
    }

    /// The entry under the cursor and the directory it is in; on `..`, the directory shown, in
    /// its parent, as in Far. `None` where that is not known, and while the panel is veiled.
    pub(crate) fn under_cursor(&self) -> Option<(Location, &DirEntry)> {
        if self.veiled() {
            return None;
        }
        match self.row(self.cursor)? {
            Row::Entry(entry) => Some((self.location.clone(), entry)),
            Row::Parent(this) => Some((self.location.parent()?, this?)),
        }
    }

    /// The names of the files shown, in their order: not the directories.
    fn files(&self) -> Vec<Vec<u8>> {
        let Listing::Dir(entries) = &self.listing;
        self.shown
            .iter()
            .map(|&index| &entries[index])
            .filter(|entry| !entry.is_dir_like())
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// The name of the file shown `count` files after the file `name`, or before it, as
    /// [`beside`] finds it.
    pub(crate) fn file_beside(&self, name: &[u8], forward: bool, count: usize) -> Option<Vec<u8>> {
        beside(&self.files(), name, forward, count)
    }

    /// Puts the cursor on the entry `name`, if it is shown.
    pub(crate) fn put_cursor_on(&mut self, name: &[u8]) {
        let focus = Focus::Name(name.to_vec());
        if let Some(row) =
            (0..self.rows()).find(|&row| self.row(row).is_some_and(|row| focus.matches(row)))
        {
            self.cursor = row;
            // A listing requested on reconnect may arrive after a step in the viewer.
            if let Some(pending) = &mut self.pending
                && pending.location == self.location
            {
                pending.focus = focus;
            }
        }
    }

    /// Reads the directory again with the cursor on `name`, such as a directory just made.
    pub(crate) fn reload_onto(&mut self, name: Vec<u8>) -> ListRequest {
        self.open(self.location.clone(), Focus::Name(name))
    }

    /// Moves the cursor or opens a directory. Returns the listing to request, if any.
    pub(crate) fn handle(&mut self, action: Action) -> Option<ListRequest> {
        let keeps = matches!(
            action,
            Action::SortByName
                | Action::SortByExtension
                | Action::SortByTime
                | Action::SortBySize
                | Action::Reload
        );
        if self.veiled() && !keeps {
            return None;
        }
        let rows = self.rows();
        let last = rows.saturating_sub(1);
        let page = self.page.max(1);
        match action {
            Action::Up => self.cursor = self.cursor.saturating_sub(1),
            Action::Down => self.cursor = (self.cursor + 1).min(last),
            // As vim's Ctrl+b, Ctrl+f, Ctrl+u, and Ctrl+d, which scroll the rows.
            Action::PageUp | Action::PageDown => self.page_by(action == Action::PageDown, 1),
            Action::HalfPageUp | Action::HalfPageDown => {
                let down = action == Action::HalfPageDown;
                self.scroll_lines(|window, line, lines| window.half_page(down, line, lines, page));
            }
            Action::Home | Action::End => {
                self.remember();
                self.cursor = if action == Action::Home { 0 } else { last };
            }
            // As in mc, the cursor moves on even from `..`, which cannot be marked.
            Action::Mark => {
                self.toggle_mark();
                self.cursor = (self.cursor + 1).min(last);
            }
            Action::MarkUp => {
                self.toggle_mark();
                self.cursor = self.cursor.saturating_sub(1);
            }
            Action::ScrollLeft => self.shift = self.shift.saturating_sub(1),
            Action::ScrollRight => self.shift_names(self.shift + 1),
            Action::ScrollHalfLeft => self.shift = self.shift.saturating_sub(self.names.1 / 2),
            Action::ScrollHalfRight => self.shift_names(self.shift + self.names.1 / 2),
            Action::ScrollStart => self.shift = 0,
            Action::ScrollEnd => {
                self.shift = self
                    .row(self.cursor)
                    .map_or(0, |row| self.shift_to_end(row));
            }
            Action::InvertMarks => self.invert_marks(),
            Action::Enter => return self.row_destination().map(|to| self.go(to)),
            Action::Parent => return self.parent_destination().map(|to| self.go(to)),
            Action::SortByName => self.sort_by(SortKey::Name),
            Action::SortByExtension => self.sort_by(SortKey::Extension),
            Action::SortByTime => self.sort_by(SortKey::Time),
            Action::SortBySize => self.sort_by(SortKey::Size),
            Action::Reload => return Some(self.go(self.here())),
            _ => {}
        }
        None
    }

    /// Scrolls `pages` windows down or up at once, as vim's Ctrl+f and Ctrl+b with a count.
    pub(crate) fn page_by(&mut self, down: bool, pages: usize) {
        let page = self.page.max(1);
        self.scroll_lines(|window, line, lines| window.page(down, pages, line, lines, page));
    }

    /// The action that sorts as the panel is sorted, for the mark in the pull-down menu.
    pub(crate) fn sort_action(&self) -> Action {
        match self.sort.key {
            SortKey::Name => Action::SortByName,
            SortKey::Extension => Action::SortByExtension,
            SortKey::Time => Action::SortByTime,
            SortKey::Size => Action::SortBySize,
        }
    }

    fn sort_by(&mut self, key: SortKey) {
        self.sort = self.sort.by(key);
        self.rearrange();
    }

    /// What the panel is sorted by, and whether the order is reversed.
    pub(crate) fn sort_order(&self) -> (SortKey, bool) {
        (self.sort.key, self.sort.descending)
    }

    /// Sorts by `key`, reversed if `descending`.
    pub(crate) fn set_sort_order(&mut self, key: SortKey, descending: bool) {
        self.sort = Sort { key, descending };
        self.rearrange();
    }

    /// Goes to `destination`; returns the listing to request. Where the panel was goes to the
    /// jump list, if it is another location.
    pub(crate) fn go(&mut self, destination: Destination) -> ListRequest {
        let jumped = (destination.location != self.location).then(|| {
            self.remember();
            self.here()
        });
        let request = self.open(destination.location, destination.focus);
        if let Some(pending) = &mut self.pending {
            pending.jumped = jumped;
        }
        request
    }

    /// Goes to `destination` as [`go`](Self::go) does, on the way up to the nearest directory
    /// that is there: the failure it may return says so.
    pub(crate) fn climb(&mut self, destination: Destination) -> ListRequest {
        let request = self.go(destination);
        if let Some(pending) = &mut self.pending {
            pending.climbing = true;
        }
        request
    }

    /// Puts the cursor on row `number`, counted from 1, as vim's `G` with a count does; where
    /// it was goes to the jump list.
    pub(crate) fn go_to_row(&mut self, number: usize) {
        self.remember();
        self.cursor = number.saturating_sub(1).min(self.rows().saturating_sub(1));
    }

    /// The row under the cursor, counted from 1 as `go_to_row` counts, and the rows.
    pub(crate) fn position(&self) -> (usize, usize) {
        (self.cursor + 1, self.rows())
    }

    /// This location, with the cursor on the row it is on.
    pub(crate) fn here(&self) -> Destination {
        Destination {
            location: self.location.clone(),
            focus: self.focus(),
        }
    }

    /// Where the panel is going, as a workspace saves it: the location it waits for, else the
    /// one it shows; and the name of the entry the cursor is on, or goes to, there.
    pub(crate) fn heading(&self) -> (Location, Option<Vec<u8>>) {
        let (location, focus) = match &self.pending {
            Some(pending) if !pending.quiet => (pending.location.clone(), pending.focus.clone()),
            _ => (self.location.clone(), self.focus()),
        };
        let name = match focus {
            Focus::Name(name) | Focus::Near { name, .. } => Some(name),
            Focus::First => None,
        };
        (location, name)
    }

    /// `location`, with the cursor on the directory the panel shows if `location` is its
    /// parent, as `..` puts it; else on its first row.
    pub(crate) fn destination(&self, location: Location) -> Destination {
        match self.parent_destination() {
            Some(parent) if parent.location == location => parent,
            _ => Destination::to(location),
        }
    }

    /// What the cursor is on.
    fn focus(&self) -> Focus {
        match self.row(self.cursor) {
            Some(Row::Entry(entry)) => Focus::Near {
                name: entry.name.clone(),
                row: self.cursor,
            },
            Some(Row::Parent(_)) | None => Focus::First,
        }
    }

    /// What Ctrl+w f opens in the other panel, as mc's Alt+o: the directory under the cursor,
    /// or, for a file, the parent directory with the cursor on this one. The cursor moves on to
    /// the next row.
    pub(crate) fn for_other_panel(&mut self) -> Option<Destination> {
        let destination = match self.row(self.cursor)? {
            Row::Entry(entry) if !entry.is_dir_like() => self.parent_destination(),
            _ => self.row_destination(),
        };
        self.cursor = (self.cursor + 1).min(self.rows().saturating_sub(1));
        destination
    }

    /// Where Enter on the row under the cursor leads: into a directory, or up from `..`;
    /// nowhere from a file.
    fn row_destination(&self) -> Option<Destination> {
        let location = match self.row(self.cursor)? {
            Row::Parent(_) => return self.parent_destination(),
            Row::Entry(entry) if entry.is_dir_like() => child(&self.location, &entry.name),
            Row::Entry(_) => return None,
        };
        Some(Destination {
            location,
            focus: Focus::First,
        })
    }

    /// The parent, with the cursor on the directory this is; `None` in a `/`.
    fn parent_destination(&self) -> Option<Destination> {
        Destination::parent_of(&self.location)
    }

    /// Whether the first row is `..`: everywhere but in a `/`.
    fn has_parent(&self) -> bool {
        self.location.has_parent()
    }

    /// The rows: `..`, if there is one, and the entries shown.
    fn rows(&self) -> usize {
        usize::from(self.has_parent()) + self.shown.len()
    }

    /// The lines on screen: the rows, and the rows of the files that went among them.
    fn lines(&self) -> usize {
        self.changes.lines(self.rows())
    }

    /// Has `scroll` move the window over the lines, with the cursor on its line; the cursor then
    /// goes to the row on the line where it is left, or else the next one the way it went.
    fn scroll_lines(&mut self, scroll: impl FnOnce(&mut Window, &mut usize, usize)) {
        let was = self.changes.line_of(self.cursor);
        let mut line = was;
        let lines = self.lines();
        scroll(&mut self.window, &mut line, lines);
        self.cursor = self.changes.row_near(line, self.rows(), line < was);
    }

    fn row(&self, index: usize) -> Option<Row<'_>> {
        let Listing::Dir(entries) = &self.listing;
        let index = if self.has_parent() {
            match index.checked_sub(1) {
                None => return Some(Row::Parent(self.this.as_ref())),
                Some(index) => index,
            }
        } else {
            index
        };
        entries.get(*self.shown.get(index)?).map(Row::Entry)
    }
}

/// A row's name, as its row shows it: the icon or marker in front, and the name.
fn shown_name(row: Row<'_>, decor: Decor) -> [String; 2] {
    match row {
        Row::Parent(_) => [decor.parent().to_owned(), "..".to_owned()],
        Row::Entry(entry) => [decor.entry(entry), cells::sanitize(&entry.name)],
    }
}

/// `bytes` with its unit, as [`cells::short_size`] writes sizes on the frame.
pub(crate) fn short_size(bytes: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "sizes stay far below 2^52, where `f64` would round them"
    )]
    cells::short_size(bytes as f64, &noc_locale::current())
}

/// Sorts a directory: directories first, then by `sort`; ties by name, then by the bytes of
/// the name. Names and extensions compare as the language of `natural` orders them, with the
/// numbers in them by value; without it, by their characters, ignoring case.
fn sort(entries: &mut Vec<DirEntry>, sort: Sort, natural: Option<&Formats>) {
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Value {
        Name,
        Extension(Vec<u8>),
        Time(Option<SystemTime>),
        Size(u64),
    }
    let key = |text: &str| name_key(text, natural);
    let mut keyed: Vec<(bool, Value, Vec<u8>, DirEntry)> = std::mem::take(entries)
        .into_iter()
        .map(|entry| {
            let name = String::from_utf8_lossy(&entry.name);
            let value = match sort.key {
                SortKey::Name => Value::Name,
                SortKey::Extension => Value::Extension(key(extension(&name))),
                SortKey::Time => Value::Time(entry.metadata.modified),
                SortKey::Size => Value::Size(entry.metadata.size.unwrap_or(0)),
            };
            (!entry.is_dir_like(), value, key(&name), entry)
        })
        .collect();
    keyed.sort_by(|a, b| {
        let order = (&a.1, &a.2, &a.3.name).cmp(&(&b.1, &b.2, &b.3.name));
        a.0.cmp(&b.0).then(if sort.descending {
            order.reverse()
        } else {
            order
        })
    });
    *entries = keyed.into_iter().map(|(.., entry)| entry).collect();
}

/// The names of the files among `entries`, a directory, in the order `panel` shows its own:
/// sorted as it sorts, without the names that start with a dot unless it shows them, and
/// without the directories.
pub(crate) fn files_in_order(mut entries: Vec<DirEntry>, panel: &Panel) -> Vec<Vec<u8>> {
    let formats = noc_locale::current();
    let natural = (panel.names_by == NameOrder::Natural).then_some(&*formats);
    sort(&mut entries, panel.sort, natural);
    entries
        .into_iter()
        .filter(|entry| panel.show_hidden || !entry.name.starts_with(b"."))
        .filter(|entry| !entry.is_dir_like())
        .map(|entry| entry.name)
        .collect()
}

/// The name `count` names after `name` among `names`, or before it: no further than the last or
/// the first, and `None` from there, or if `name` is not among them.
pub(crate) fn beside(
    names: &[Vec<u8>],
    name: &[u8],
    forward: bool,
    count: usize,
) -> Option<Vec<u8>> {
    let at = names.iter().position(|each| each == name)?;
    let to = if forward {
        at.saturating_add(count).min(names.len() - 1)
    } else {
        at.saturating_sub(count)
    };
    (to != at).then(|| names[to].clone())
}

/// The bytes that order `text` as names order: as the language of `natural` orders them, with
/// the numbers in them by value; without it, by their characters, ignoring case.
pub(crate) fn name_key(text: &str, natural: Option<&Formats>) -> Vec<u8> {
    match natural {
        Some(formats) => formats.sort_key(text),
        None => text.to_lowercase().into_bytes(),
    }
}

/// What follows the last dot of a name, unless the dot starts it.
fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[dot + 1..],
        _ => "",
    }
}

/// The entry `name` in `location`; `name` may be a path, relative or absolute.
pub(crate) fn child(location: &Location, name: &[u8]) -> Location {
    match location {
        Location::Local(path) => Location::Local(path.join(OsStr::from_bytes(name))),
        Location::Remote { host, path } => Location::Remote {
            host: host.clone(),
            path: path.join(name),
        },
    }
}

/// Where `text`, typed in a dialog, points from `dir`: a name or a relative path, an absolute
/// path, or `~` or `~/…` for the home directory, `home` here and the remote one on a host;
/// `\~` stands for a name that starts with `~`, as in mc. `.` and `..` are resolved by name,
/// as Go to does, and trailing slashes dropped. It stays on the host of `dir`.
pub(crate) fn resolve(dir: &Location, home: &Path, text: &str) -> Location {
    let trimmed = text.trim_end_matches('/');
    let text = if trimmed.is_empty() { text } else { trimmed };
    let home_relative = match text.strip_prefix('~') {
        Some("") => Some(""),
        Some(rest) => rest.strip_prefix('/'),
        None => None,
    };
    let text = text.strip_prefix("\\~").map_or(text, |_| &text[1..]);
    cd::normalize(match (dir, home_relative) {
        (Location::Local(_), Some(rest)) => Location::Local(home.join(rest)),
        (Location::Remote { host, .. }, Some(rest)) => Location::Remote {
            host: host.clone(),
            // Relative remote paths start at the remote home directory.
            path: RemotePath::from(rest),
        },
        (location, None) => child(location, text.as_bytes()),
    })
}

/// A location whole, as a field, the clipboard, stderr, or Ctrl+g after a count takes it: a
/// local path, `host:path`, or only `host` for the remote home directory. Titles and messages
/// show [`place_text`].
pub(crate) fn location_text(location: &Location) -> String {
    match location {
        Location::Local(path) => cells::sanitize(path.as_os_str().as_bytes()),
        Location::Remote { host, path } => {
            let mut text = host.as_bytes().to_vec();
            if !path.as_bytes().is_empty() {
                text.push(b':');
                text.extend_from_slice(path.as_bytes());
            }
            cells::sanitize(&text)
        }
    }
}

/// A location as titles and messages show it: as [`location_text`] does, a local path with `~`
/// for the home directory `home`.
pub(crate) fn place_text(location: &Location, home: &Path) -> String {
    match location {
        Location::Local(path) => home_text(path, home),
        Location::Remote { .. } => location_text(location),
    }
}

/// A local path as titles and messages show it: with `~` for the home directory `home`.
pub(crate) fn home_text(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        // A home directory of `/` would put `~` before every path.
        _ if home.parent().is_none() => cells::sanitize(path.as_os_str().as_bytes()),
        Ok(rest) if rest.is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", cells::sanitize(rest.as_os_str().as_bytes())),
        Err(_) => cells::sanitize(path.as_os_str().as_bytes()),
    }
}

/// Characters of `name` that renaming selects: a directory's whole name; a file's name
/// without its last extension, unless that would leave nothing, as for `.profile`, or the name
/// ends with the dot.
pub(crate) fn stem_chars(name: &str, dir: bool) -> usize {
    let whole = name.graphemes(true).count();
    if dir {
        return whole;
    }
    match name.rfind('.') {
        Some(dot) if !name[..dot].trim_start_matches('.').is_empty() && dot + 1 < name.len() => {
            name[..dot].graphemes(true).count()
        }
        _ => whole,
    }
}

/// The text of `field` as it would be with `c` typed at its cursor.
fn typed_at_cursor(field: &Field, c: char) -> String {
    let (before, after) = field.editor().around_cursor();
    format!("{before}{c}{after}")
}
