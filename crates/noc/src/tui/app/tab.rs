//! The tabs of a panel and the tab menu.

use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use noc_vfs::Location;

use crate::tui::find::FindEvent;
use crate::tui::keymap::{Action, Resolved};
use crate::tui::panel::{Destination, Panel, place_text};
use crate::tui::search::Slot;
use crate::tui::tab_menu::{TabMenu, TabMenuEvent};
use crate::tui::tabs::{PanelId, Tab};

use super::{App, Effect, Front, Side, Source};

impl App {
    /// Does what a tab action does on `side`.
    pub(super) fn tab_action(&mut self, side: Side, action: Action) -> Vec<Effect> {
        match action {
            Action::NewTab => return self.new_tab(side),
            Action::CloseTab => {
                if self.tabs_mut(side).close().is_some() {
                    return self.revealed(side);
                }
            }
            Action::NextTab | Action::PrevTab => {
                self.end_search(side);
                if self.tabs_mut(side).step(action == Action::NextTab) {
                    return self.revealed(side);
                }
            }
            Action::GoToTab | Action::LastTab => {
                let index = if action == Action::LastTab {
                    self.tabs(side).len().checked_sub(1)
                } else {
                    let digit = self.extra.char.and_then(|c| c.to_digit(10));
                    digit.and_then(|digit| usize::try_from(digit).ok()?.checked_sub(1))
                };
                // A number past the last tab does nothing, as `g t` after such a count.
                self.end_search(side);
                if let Some(index) = index
                    && self.tabs_mut(side).select(index)
                {
                    return self.revealed(side);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Opens a tab on `side` after the one that shows, on the same location, and shows it.
    fn new_tab(&mut self, side: Side) -> Vec<Effect> {
        self.end_search(side);
        let (panel, request) = self.panel(side).duplicate();
        let id = self.push_tab(side, panel);
        request.map_or_else(Vec::new, |request| self.route(id, request))
    }

    /// Shows the copy F4 kept in a new local tab opposite the panel that started the edit.
    pub(super) fn show_edit_copy(&mut self, origin: PanelId, copy: &Path) -> Vec<Effect> {
        let (Some(dir), Some(name)) = (copy.parent(), copy.file_name()) else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        // Closing the log may uncover another file. Stop if a question comes back in front.
        while matches!(self.front(), Front::Viewer | Front::Reading)
            && self
                .viewing
                .as_ref()
                .is_some_and(|v| matches!(v.source, Source::File(_)))
        {
            effects.extend(self.close_viewer());
        }
        // A viewer uncovered for a moment may have resumed a read or a poll.
        effects.retain(|effect| match effect {
            Effect::Read(read) => !read.cancel.is_cancelled(),
            Effect::Poll(poll) => !poll.cancel.is_cancelled(),
            _ => true,
        });
        if self.front() == Front::Find {
            effects.extend(self.find_event(FindEvent::Closed));
        }

        let side = origin.side.other();
        self.end_search(side);
        self.active = side;
        let name = name.as_bytes();
        let show_hidden = self.config.ui.show_hidden || name.starts_with(b".");
        let destination = Destination::onto_entry(Location::Local(dir.to_path_buf()), name);
        let (mut panel, request) = Panel::at(destination, self.home.clone(), show_hidden);
        panel.set_natural_sort(self.config.ui.natural_sort);
        let id = self.push_tab(side, panel);
        effects.extend(self.route(id, request));
        effects
    }

    fn push_tab(&mut self, side: Side, panel: Panel) -> PanelId {
        self.last_tab += 1;
        let id = PanelId {
            side,
            tab: self.last_tab,
        };
        self.tabs_mut(side).push(Tab::new(id, panel));
        id
    }

    /// The tab that shows on `side` now asks for its first listing if a workspace restored it
    /// hidden, or reads its location again if it changed while hidden.
    pub(super) fn revealed(&mut self, side: Side) -> Vec<Effect> {
        let tab = self.tabs_mut(side).active_mut();
        let id = tab.id;
        if let Some(request) = tab.deferred.take()
            && tab
                .panel
                .pending_request()
                .is_some_and(|pending| pending.generation == request.generation)
        {
            tab.stale = false;
            return self.route(id, request);
        }
        // A host given up connects again only once asked, as in a panel that shows.
        if !std::mem::take(&mut tab.stale) || tab.panel.not_connected().is_some() {
            return Vec::new();
        }
        // A change the watcher saw while the tab was hidden still calls for a quiet listing.
        let request = tab.panel.refresh().unwrap_or_else(|| {
            let here = tab.panel.here();
            tab.panel.go(here)
        });
        self.route(id, request)
    }

    /// Opens the tab menu for the panel on `side`, which lists where its tabs are.
    pub(super) fn open_tab_menu(&mut self, side: Side) {
        let titles = self.tab_titles(side);
        let input = self.search_opens(Slot::TabMenu);
        let current = self.tabs(side).index();
        self.tab_menu = Some(TabMenu::new(side, titles, current, input));
    }

    /// Where the tabs on `side` are, as the tab menu lists them.
    fn tab_titles(&self, side: Side) -> Vec<String> {
        self.tabs(side)
            .iter()
            .map(|tab| place_text(tab.panel.location(), &self.home))
            .collect()
    }

    /// Gives a key to the tab menu: the tab it shows is its panel's, and the keys stay with the
    /// active one, as after the location menu. A tab it closes goes as `t c` closes it; the menu
    /// stays.
    pub(super) fn handle_tab_menu(&mut self, input: Resolved) -> Vec<Effect> {
        let Some(menu) = &mut self.tab_menu else {
            return Vec::new();
        };
        match menu.handle(input) {
            TabMenuEvent::Pending => Vec::new(),
            TabMenuEvent::Closed => {
                self.tab_menu = None;
                Vec::new()
            }
            TabMenuEvent::Show(index) => {
                let side = menu.side();
                self.tab_menu = None;
                self.end_search(side);
                if self.tabs_mut(side).select(index) {
                    return self.revealed(side);
                }
                Vec::new()
            }
            TabMenuEvent::Close(index) => {
                let side = menu.side();
                let shown = index == self.tabs(side).index();
                if shown {
                    self.end_search(side);
                }
                if self.tabs_mut(side).close_at(index).is_none() {
                    return Vec::new();
                }
                let titles = self.tab_titles(side);
                if let Some(menu) = &mut self.tab_menu {
                    menu.set_titles(titles);
                }
                if shown {
                    return self.revealed(side);
                }
                Vec::new()
            }
        }
    }

    /// Whether the tab menu is open on a panel with more than one tab, of which F8 closes one.
    pub(super) fn tab_menu_closes(&self) -> bool {
        self.tab_menu
            .as_ref()
            .is_some_and(|menu| self.tabs(menu.side()).len() > 1)
    }
}
