//! Tabs: each side has panels of its own, of which one shows. A side with more than one tab
//! shows them on a line above its panel, or in the top of the panel's frame (`ui.tab_bar`).

use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use noc_vfs::Location;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::app::Side;
use super::cells::{self, Align, Cut, Fitted};
use super::glyphs;
use super::panel::{ListRequest, Panel, home_text, location_text};
use super::theme::Theme;

/// A panel, by its side and its tab there. Tabs never move between sides and their numbers
/// are never used again, so a reply for a closed tab finds no panel and is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PanelId {
    pub(crate) side: Side,
    pub(crate) tab: u64,
}

#[derive(Debug)]
pub(crate) struct Tab {
    pub(crate) id: PanelId,
    pub(crate) panel: Panel,
    /// What the tab shows changed while it was hidden; it is read again when it shows, so
    /// that hidden tabs cost no listings.
    pub(crate) stale: bool,
    /// The first listing of a tab that a workspace restored hidden, which it asks for when it
    /// shows, unless it got it meanwhile.
    pub(crate) deferred: Option<ListRequest>,
    /// The directory the tab shows went to zoxide since the tab came there, so that it counts
    /// once a visit.
    pub(crate) noted: bool,
    /// A directory the tab jumps to through zoxide, which already counted it.
    pub(crate) arriving: Option<PathBuf>,
    /// What the tab showed before it went where it is, for `cd -`.
    pub(crate) previous: Option<Location>,
}

impl Tab {
    pub(crate) fn new(id: PanelId, panel: Panel) -> Self {
        Self {
            id,
            panel,
            stale: false,
            deferred: None,
            noted: false,
            arriving: None,
            previous: None,
        }
    }
}

/// The tabs of one side, never empty, and the one that shows.
#[derive(Debug)]
pub(crate) struct Tabs {
    tabs: Vec<Tab>,
    active: usize,
}

impl Tabs {
    pub(crate) fn new(tab: Tab) -> Self {
        Self {
            tabs: vec![tab],
            active: 0,
        }
    }

    /// `tabs`, of which the one at `active` shows, or the last if there are fewer; `None`
    /// without tabs.
    pub(crate) fn of(tabs: Vec<Tab>, active: usize) -> Option<Self> {
        let last = tabs.len().checked_sub(1)?;
        Some(Self {
            tabs,
            active: active.min(last),
        })
    }

    pub(crate) fn active(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub(crate) fn active_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    /// The position of the tab that shows.
    pub(crate) fn index(&self) -> usize {
        self.active
    }

    pub(crate) fn len(&self) -> usize {
        self.tabs.len()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter()
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.tabs.iter_mut()
    }

    pub(crate) fn get(&self, tab: u64) -> Option<&Tab> {
        self.tabs.iter().find(|shown| shown.id.tab == tab)
    }

    pub(crate) fn get_mut(&mut self, tab: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|shown| shown.id.tab == tab)
    }

    /// Adds `tab` after the one that shows, and shows it.
    pub(crate) fn push(&mut self, tab: Tab) {
        self.active += 1;
        self.tabs.insert(self.active, tab);
    }

    /// Closes the tab that shows, unless it is the last; the one after it shows, or the one
    /// before if it was the last.
    pub(crate) fn close(&mut self) -> Option<Tab> {
        self.close_at(self.active)
    }

    /// Closes the tab at `index`, unless it is the last. The tab that showed still does; if it
    /// was the one closed, the one after it shows, or the one before if it was the last.
    pub(crate) fn close_at(&mut self, index: usize) -> Option<Tab> {
        if self.tabs.len() < 2 || index >= self.tabs.len() {
            return None;
        }
        let tab = self.tabs.remove(index);
        if index < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        Some(tab)
    }

    /// Shows the tab at `index`; whether that changed which one shows.
    pub(crate) fn select(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || index == self.active {
            return false;
        }
        self.active = index;
        true
    }

    /// Shows the next tab, or the previous one, round.
    pub(crate) fn step(&mut self, forward: bool) -> bool {
        let count = self.tabs.len();
        let index = if forward {
            (self.active + 1) % count
        } else {
            (self.active + count - 1) % count
        };
        self.select(index)
    }

    /// Where each tab is, as the tab bar names it: the tab that shows, if `full`, as the
    /// panel's title does; the others briefly.
    pub(crate) fn names(&self, home: &Path, full: bool) -> Vec<String> {
        self.tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let location = tab.panel.location();
                if full && index == self.active {
                    title(location, home)
                } else {
                    short_name(location, home)
                }
            })
            .collect()
    }
}

/// Where a panel is, as its title shows it, with `~` for the home directory `home`.
pub(crate) fn title(location: &Location, home: &Path) -> String {
    match location {
        Location::Local(path) => home_text(path, home),
        Location::Remote { .. } => location_text(location),
    }
}

/// Where a panel is, briefly: the last component of a directory, `~` for the home directory,
/// `host:name` on a host, or the host alone in its start directory.
fn short_name(location: &Location, home: &Path) -> String {
    match location {
        Location::Local(path) if path == home => "~".to_owned(),
        Location::Local(path) => path.file_name().map_or_else(
            || cells::sanitize(path.as_os_str().as_bytes()),
            |name| cells::sanitize(name.as_bytes()),
        ),
        Location::Remote { host, path } => {
            let mut text = host.as_bytes().to_vec();
            if !path.as_bytes().is_empty() {
                text.push(b':');
                text.extend_from_slice(path.file_name().unwrap_or(path.as_bytes()));
            }
            cells::sanitize(&text)
        }
    }
}

/// How a tab bar looks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bar<'a> {
    /// Where each tab is.
    pub(crate) names: &'a [String],
    pub(crate) active: usize,
    /// The side has the keys.
    pub(crate) focused: bool,
    pub(crate) theme: &'a Theme,
}

/// The styles of a tab and of its number, of the panels' and of those in the title of a dialog,
/// which has the keys: the one that shows in the panel's colors, as if it grew out of it,
/// plainer on the side without the keys; the others as the line of tabs. Where the keys are,
/// every number is in an accent, as the key Alt and it make there.
pub(crate) fn tab_styles(theme: &Theme, shows: bool, focused: bool) -> (Style, Style) {
    let style = match (shows, focused) {
        (true, true) => theme.tab_active,
        (true, false) => theme.tab_active_idle,
        (false, _) => theme.tab,
    };
    let number = if focused {
        style.patch(theme.tab_number)
    } else {
        style
    };
    (style, number)
}

/// The tab `index` as ` 1 name `, in the styles of [`tab_styles`], with `name` after its number.
pub(crate) fn tab_spans(
    index: usize,
    (style, number): (Style, Style),
    name: Vec<Span<'static>>,
) -> Vec<Span<'static>> {
    let mut spans = vec![
        Span::styled(" ", style),
        Span::styled((index + 1).to_string(), number),
        Span::styled(" ", style),
    ];
    spans.extend(name);
    spans.push(Span::styled(" ", style));
    spans
}

impl Bar<'_> {
    /// Draws the tab `index` as ` label ` at `x` in `area`'s line, as [`tab_styles`] says.
    /// Returns where it ends.
    fn draw_tab(
        &self,
        frame: &mut Frame<'_>,
        x: u16,
        area: Rect,
        (index, name): (usize, Fitted),
    ) -> u16 {
        let theme = self.theme;
        let shows = index == self.active;
        let styles = tab_styles(theme, shows, self.focused);
        // The tab that shows takes the panel's colors, and the panel's mark with them.
        let mark = if shows {
            theme.truncated
        } else {
            theme.truncated_bar
        };
        let name = cells::spans(name, (styles.0, mark), theme.glyphs.marks);
        let line = Line::from(tab_spans(index, styles, name));
        let width = u16::try_from(line.width()).unwrap_or(u16::MAX);
        let width = width.min(area.right().saturating_sub(x));
        frame.render_widget(line, Rect::new(x, area.y, width, 1));
        x + width
    }

    /// The tabs on a line of their own, `area`, with a bar between them, between the frame's
    /// verticals above its corners; `‹` and `›` say that tabs are left out before or after the
    /// ones shown. Returns where each tab shown is, by its index, for the mouse.
    pub(crate) fn render_line(&self, frame: &mut Frame<'_>, area: Rect) -> Vec<(usize, Rect)> {
        let theme = self.theme;
        frame.render_widget(
            Line::styled(" ".repeat(usize::from(area.width)), theme.tab),
            area,
        );
        let mut spots = Vec::new();
        if area.width < 2 {
            return spots;
        }
        let edge = area.right() - 1;
        let vertical = theme.lines().vertical.to_string();
        for x in [area.x, edge] {
            frame.render_widget(
                Line::styled(vertical.clone(), theme.panel_border),
                Rect::new(x, area.y, 1, 1),
            );
        }
        let inside = Rect::new(area.x + 1, area.y, area.width - 2, 1);
        let room = usize::from(inside.width);
        let mut shown = fit(self.names, self.active, room);
        let more = |shown: &[(usize, Fitted)]| {
            let before = shown.first().is_some_and(|(index, _)| *index > 0);
            let after = shown
                .last()
                .is_some_and(|(index, _)| index + 1 < self.names.len());
            (before, after)
        };
        if more(&shown) != (false, false) {
            shown = fit(self.names, self.active, room.saturating_sub(2));
        }
        let (before, after) = more(&shown);
        let cell = |frame: &mut Frame<'_>, x: u16, text: &str, style| {
            frame.render_widget(
                Line::styled(text.to_owned(), style),
                Rect::new(x, area.y, 1, 1),
            );
        };
        let mark = theme.tab.patch(theme.truncated_bar);
        let mut x = inside.x;
        if before {
            cell(frame, x, self.theme.glyphs.marks.before, mark);
            x += 1;
        }
        for (position, (index, name)) in shown.into_iter().enumerate() {
            if position > 0 {
                cell(frame, x, &glyphs::COLUMN.to_string(), theme.tab);
                x += 1;
            }
            let start = x;
            x = self.draw_tab(frame, x, inside, (index, name));
            spots.push((index, Rect::new(start, area.y, x - start, 1)));
        }
        if after && inside.width > 0 {
            cell(
                frame,
                inside.right() - 1,
                self.theme.glyphs.marks.after,
                mark,
            );
        }
        spots
    }

    /// The tabs in the top line of a panel's frame, `area`, over its title; the frame's line
    /// runs between them. Returns where each tab shown is, by its index, for the mouse.
    pub(crate) fn render_frame(&self, frame: &mut Frame<'_>, area: Rect) -> Vec<(usize, Rect)> {
        // Where the title goes: after the left corner, before a line and the right corner.
        let room = usize::from(area.width.saturating_sub(3));
        let mut spots = Vec::new();
        if room == 0 || area.height == 0 {
            return spots;
        }
        let line = Rect::new(area.x + 1, area.y, area.width - 3, 1);
        // The title of the panel's frame goes, and the line comes back in its place.
        let horizontal = self.theme.lines().horizontal.to_string();
        frame.render_widget(
            Line::styled(horizontal.repeat(room), self.theme.panel_border),
            line,
        );
        let mut x = line.x;
        for (position, (index, name)) in fit(self.names, self.active, room).into_iter().enumerate()
        {
            if position > 0 {
                x += 1;
            }
            let start = x;
            x = self.draw_tab(frame, x, line, (index, name));
            spots.push((index, Rect::new(start, area.y, x - start, 1)));
        }
        spots
    }
}

/// Joins the top corners of a panel's frame, `area`, to the verticals of the line of tabs
/// above it: `╠` and `╣`, or `├` and `┤`.
pub(crate) fn join_frame(frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
    if area.width < 2 || area.height == 0 {
        return;
    }
    let (left, right) = theme.lines().corner_tees;
    for (x, tee) in [(area.x, left), (area.right() - 1, right)] {
        frame.render_widget(
            Line::styled(tee.to_string(), theme.panel_border),
            Rect::new(x, area.y, 1, 1),
        );
    }
}

/// Names of tabs shrink to no fewer cells, so that they still say where the tabs are.
const LEAST: usize = 8;

/// The tabs that fit in `room` cells, by index, each as ` number name ` with a cell between
/// them, with their names as they fit: the names of hidden tabs shrink first, the widest
/// first, then the name of the tab that shows, but none below [`LEAST`] cells; then tabs far
/// from it are left out.
fn fit(names: &[String], active: usize, room: usize) -> Vec<(usize, Fitted)> {
    if names.is_empty() {
        return Vec::new();
    }
    let active = active.min(names.len() - 1);
    let whole: Vec<usize> = names.iter().map(|name| cells::width(name)).collect();
    // ` number name `.
    let segment =
        |widths: &[usize], index: usize| (index + 1).to_string().len() + widths[index] + 3;
    let width = |widths: &[usize], shown: &[usize]| -> usize {
        shown
            .iter()
            .map(|&index| segment(widths, index))
            .sum::<usize>()
            + shown.len().saturating_sub(1)
    };
    // Shrinks the names of `shown` from their whole widths until they fit, or cannot shrink.
    let shrink = |shown: &[usize]| {
        let mut widths = whole.clone();
        while width(&widths, shown) > room {
            let widest = shown
                .iter()
                .copied()
                .filter(|&index| widths[index] > LEAST)
                .max_by_key(|&index| (index != active, widths[index]));
            let Some(widest) = widest else { break };
            widths[widest] -= 1;
        }
        widths
    };
    let all: Vec<usize> = (0..names.len()).collect();
    let mut widths = shrink(&all);
    let mut shown = vec![active];
    let (mut before, mut after) = (active, active + 1);
    loop {
        let mut grew = false;
        if after < names.len() {
            let mut wider = shown.clone();
            wider.push(after);
            if width(&widths, &wider) <= room {
                shown = wider;
                after += 1;
                grew = true;
            }
        }
        if before > 0 {
            let mut wider = shown.clone();
            wider.insert(0, before - 1);
            if width(&widths, &wider) <= room {
                shown = wider;
                before -= 1;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    // Names that shrank so that every tab might fit get back what the tabs left out leave.
    if shown.len() < names.len() {
        widths = shrink(&shown);
    }
    shown
        .into_iter()
        .map(|index| {
            let name = cells::fit_cut(&names[index], widths[index], Align::Left, Cut::Middle);
            (index, name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use noc_vfs::RemotePath;

    use super::*;
    use crate::tui::glyphs::Glyphs;

    fn labels(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| (*text).to_owned()).collect()
    }

    #[test]
    fn names_tabs_briefly() {
        let home = Path::new("/home/me");
        let local = |path: &str| Location::Local(PathBuf::from(path));
        let remote = |path: &str| Location::Remote {
            host: "web".to_owned(),
            path: RemotePath::from(path),
        };
        let name = |location: &Location| short_name(location, home);
        assert_eq!(name(&local("/home/me/src")), "src");
        assert_eq!(name(&local("/home/me")), "~");
        assert_eq!(name(&local("/")), "/");
        assert_eq!(name(&remote("")), "web");
        assert_eq!(name(&remote("/var/log")), "web:log");
        assert_eq!(name(&remote("/")), "web:/");
    }

    #[test]
    fn fits_hidden_tabs_first_then_drops_far_tabs() {
        let names = labels(&["projects", "documents-archive", "/Users/me/projects/noon"]);
        let texts = |fitted: Vec<(usize, Fitted)>| -> Vec<String> {
            let text = |(index, name): (usize, Fitted)| {
                format!("{} {}", index + 1, name.text(Glyphs::PLAIN.marks))
            };
            fitted.into_iter().map(text).collect()
        };
        assert_eq!(
            texts(fit(&names, 2, 62)),
            [
                "1 projects",
                "2 documents-archive",
                "3 /Users/me/projects/noon"
            ]
        );
        assert_eq!(
            texts(fit(&names, 2, 55)),
            ["1 projects", "2 docum»hive", "3 /Users/me/projects/noon"],
            "a hidden tab first"
        );
        assert_eq!(
            texts(fit(&names, 2, 45)),
            ["1 projects", "2 docu»ive", "3 /Users/»ts/noon"],
            "then the one that shows, but no name below eight cells"
        );
        assert_eq!(
            texts(fit(&names, 2, 30)),
            ["2 docu»ive", "3 /Users»s/noon"],
            "then tabs far from the one that shows go"
        );
        assert_eq!(texts(fit(&labels(&["~", "srv"]), 0, 4)), ["1 ~"]);
    }

    #[test]
    fn the_tab_that_shows_takes_the_panel_colors_on_a_dark_line() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::style::Color;

        let theme = Theme::mc_classic();
        let names = labels(&["src", "noon"]);
        let draw = |focused: bool, in_frame: bool| {
            let mut terminal = Terminal::new(TestBackend::new(30, 1)).unwrap();
            let bar = Bar {
                names: &names,
                active: 1,
                focused,
                theme: &theme,
            };
            terminal
                .draw(|frame| {
                    let _ = if in_frame {
                        bar.render_frame(frame, frame.area())
                    } else {
                        bar.render_line(frame, frame.area())
                    };
                })
                .unwrap();
            terminal.backend().buffer().clone()
        };
        let line = draw(true, false);
        let cell = |x: u16| line.cell((x, 0)).unwrap().clone();
        // `║ 1 src │ 2 noon             ║`
        assert_eq!(cell(0).symbol(), "║");
        assert_eq!(cell(0).bg, Color::Blue, "the frame's vertical");
        assert_eq!((cell(2).symbol(), cell(2).bg), ("1", Color::Black));
        assert_eq!(
            cell(2).fg,
            Color::LightYellow,
            "the numbers of the others too"
        );
        assert_eq!((cell(4).symbol(), cell(4).fg), ("s", Color::Gray));
        assert_eq!((cell(8).symbol(), cell(8).fg), ("│", Color::Gray));
        assert_eq!((cell(10).symbol(), cell(10).fg), ("2", Color::LightYellow));
        assert_eq!((cell(12).symbol(), cell(12).bg), ("n", Color::Blue));
        assert_eq!(cell(20).bg, Color::Black, "the rest of the line");
        let idle = draw(false, false);
        assert_eq!(idle.cell((10, 0)).unwrap().fg, Color::Gray, "no accent");
        assert_eq!(idle.cell((2, 0)).unwrap().fg, Color::Gray, "on none");
        // In the frame, the line of the frame runs between them.
        let framed = draw(true, true);
        assert_eq!(framed.cell((2, 0)).unwrap().bg, Color::Black);
        assert_eq!(framed.cell((10, 0)).unwrap().bg, Color::Blue);
    }

    #[test]
    fn closing_keeps_one_tab_and_shows_a_neighbour() {
        let id = |tab| PanelId {
            side: Side::Left,
            tab,
        };
        let panel = || {
            let home = PathBuf::from("/home/me");
            Panel::new(Location::Local(home.clone()), home, true).0
        };
        let mut tabs = Tabs::new(Tab::new(id(1), panel()));
        assert!(tabs.close().is_none(), "the last tab stays");
        tabs.push(Tab::new(id(2), panel()));
        tabs.push(Tab::new(id(3), panel()));
        assert_eq!((tabs.index(), tabs.active().id.tab), (2, 3));
        assert!(tabs.step(true));
        assert_eq!(tabs.active().id.tab, 1, "round");
        assert!(tabs.step(false));
        assert_eq!(tabs.active().id.tab, 3);
        assert_eq!(tabs.close().map(|tab| tab.id.tab), Some(3));
        assert_eq!(tabs.active().id.tab, 2, "the one before the last");
        assert!(tabs.select(0));
        assert!(!tabs.select(0));
        assert_eq!(tabs.close().map(|tab| tab.id.tab), Some(1));
        assert_eq!(tabs.active().id.tab, 2, "the one after");
        assert_eq!(tabs.len(), 1);
    }

    #[test]
    fn closing_another_tab_keeps_the_one_that_shows() {
        let panel = || {
            let home = PathBuf::from("/home/me");
            Panel::new(Location::Local(home.clone()), home, true).0
        };
        let tab = |tab| {
            let id = PanelId {
                side: Side::Left,
                tab,
            };
            Tab::new(id, panel())
        };
        let mut tabs = Tabs::new(tab(1));
        tabs.push(tab(2));
        tabs.push(tab(3));
        tabs.push(tab(4));
        assert!(tabs.select(2));
        let numbers = |tabs: &Tabs| -> Vec<u64> { tabs.iter().map(|tab| tab.id.tab).collect() };
        assert_eq!(tabs.close_at(0).map(|tab| tab.id.tab), Some(1));
        assert_eq!(tabs.active().id.tab, 3, "before it");
        assert_eq!(tabs.close_at(2).map(|tab| tab.id.tab), Some(4));
        assert_eq!(tabs.active().id.tab, 3, "after it");
        assert!(tabs.close_at(5).is_none());
        assert_eq!(tabs.close_at(1).map(|tab| tab.id.tab), Some(3));
        assert_eq!(
            tabs.active().id.tab,
            2,
            "the one before the last, which it was"
        );
        assert!(tabs.close_at(0).is_none(), "the last tab stays");
        assert_eq!(numbers(&tabs), [2]);
    }
}
