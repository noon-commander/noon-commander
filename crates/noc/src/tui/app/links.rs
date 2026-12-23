//! Symlinks: changing where one points, `f S`, and going where one leads, `g s`. Making links
//! goes through the dialog of F5 (`copying.rs`).

use noc_vfs::{FileKind, Location};

use crate::i18n::fl;
use crate::tui::cells::{self};
use crate::tui::describe::Reason;
use crate::tui::dialog::{Dialog, Problem, Requirement};
use crate::tui::panel::{Destination, child, place_text};
use crate::tui::tabs::PanelId;

use super::copying::prompt_name;
use super::{Again, App, Effect, Open, Purpose, Way, file_name};

impl App {
    /// Opens the dialog of `f S` for the symlink under the cursor of the active panel, or on
    /// `..` the directory shown if it is one, as mc's Ctrl+x Ctrl+s: its field holds what the
    /// symlink holds, which a text that is not UTF-8 cannot be edited as.
    pub(super) fn ask_retarget(&mut self) {
        let panel = self.shown(self.active);
        let Some((link, name, text)) = self.symlink_under_cursor() else {
            return;
        };
        let Ok(text) = String::from_utf8(text.unwrap_or_default()) else {
            let name = cells::sanitize(&name);
            self.show_error(&fl!("symlink-edit-not-utf8", name = name));
            return;
        };
        let prompt = fl!("symlink-edit-prompt", name = prompt_name(&name));
        let dialog = Dialog::form(&fl!("symlink-edit-title"), &prompt, &text, &[])
            .with_requirement(Requirement::NonEmpty)
            .with_completion();
        self.dialogs.push_back(Open {
            dialog,
            purpose: Purpose::Retarget { panel, link },
        });
    }

    /// The symlink under the cursor of the active panel, or on `..` the directory shown if it is
    /// one, with its name and what it holds, if it was read; anything else says it is none.
    fn symlink_under_cursor(&mut self) -> Option<(Location, Vec<u8>, Option<Vec<u8>>)> {
        let (dir, entry) = self.panel(self.active).under_cursor()?;
        let (kind, name, text) = (
            entry.metadata.kind,
            entry.name.clone(),
            entry.link_target.clone(),
        );
        if kind != FileKind::Symlink {
            let name = cells::sanitize(&name);
            self.show_error(&fl!("symlink-not", name = name));
            return None;
        }
        Some((child(&dir, &name), name, text))
    }

    /// Makes the symlink `link` hold `text` for `panel`, in the background; that counts as work
    /// in its directory.
    pub(super) fn retarget(
        &mut self,
        panel: PanelId,
        link: Location,
        text: Vec<u8>,
    ) -> Vec<Effect> {
        let Ok(host) = self.handle_for(&link) else {
            let at = link.clone();
            let again = Again::Retarget { panel, link, text };
            self.show_not_connected(fl!("symlink-edit-error"), &at, again);
            return Vec::new();
        };
        let noted = link.parent().map_or_else(Vec::new, |dir| self.note(&dir));
        self.begin_work(panel, &link);
        let mut effects = vec![Effect::Retarget {
            panel,
            link,
            text,
            host,
        }];
        effects.extend(noted);
        effects
    }

    /// Takes the result of an [`Effect::Retarget`] of `text`: panels on the directory of `link`
    /// read it again, `panel` with the cursor on it, and so do panels on `link` itself, a
    /// directory shown that leads elsewhere now; an error shows in a dialog, with Retry.
    pub(crate) fn retargeted(
        &mut self,
        panel: PanelId,
        link: &Location,
        text: Vec<u8>,
        result: Result<(), Reason>,
    ) -> Vec<Effect> {
        let effects = match result {
            Ok(()) => {
                let mut effects = self.show_new(panel, link);
                effects.extend(self.reload(link));
                effects
            }
            Err(reason) => {
                let problem = Problem::new(fl!("symlink-edit-error"), reason.sanitized())
                    .at(place_text(link, &self.home));
                let link = link.clone();
                self.show_problem_way(&problem, Way::Again(Again::Retarget { panel, link, text }));
                Vec::new()
            }
        };
        self.end_work(panel, link);
        effects
    }

    /// `g s`: goes where the symlink under the cursor of the active panel leads, or on `..`
    /// where the directory shown does, if it is a symlink.
    pub(super) fn follow_symlink(&mut self) -> Vec<Effect> {
        let panel = self.shown(self.active);
        match self.symlink_under_cursor() {
            Some((link, ..)) => self.follow(panel, link),
            None => Vec::new(),
        }
    }

    /// Finds where the symlink `link` leads for `panel`, in the background, with dots on its
    /// title meanwhile.
    pub(super) fn follow(&mut self, panel: PanelId, link: Location) -> Vec<Effect> {
        let Ok(host) = self.handle_for(&link) else {
            let at = link.clone();
            self.show_not_connected(
                fl!("symlink-follow-error"),
                &at,
                Again::Follow { panel, link },
            );
            return Vec::new();
        };
        self.begin_work(panel, &link);
        vec![Effect::Follow { panel, link, host }]
    }

    /// Takes the result of an [`Effect::Follow`]: `panel` goes to the directory of where the
    /// symlink `link` leads, with the cursor on it there, as a jump, unless it went elsewhere
    /// meanwhile; an error shows in a dialog, with Retry.
    pub(crate) fn followed(
        &mut self,
        panel: PanelId,
        link: &Location,
        result: Result<Location, Reason>,
    ) -> Vec<Effect> {
        let dir = link.parent();
        let stays = self.panel_of(panel).is_some_and(|shown| {
            shown.stays_on(link) || dir.as_ref().is_some_and(|dir| shown.stays_on(dir))
        });
        let effects = match result {
            Ok(_) if !stays => Vec::new(),
            Ok(real) => {
                let destination = match (real.parent(), file_name(&real)) {
                    (Some(dir), Some(name)) => Destination::onto_entry(dir, &name),
                    _ => Destination::to(real),
                };
                // Another directory goes in the jump list on the way; so does a row of this one.
                if let Some(shown) = self.panel_of_mut(panel)
                    && shown.location() == destination.location()
                {
                    shown.remember();
                }
                self.go(panel, destination)
            }
            Err(reason) => {
                let problem = Problem::new(fl!("symlink-follow-error"), reason.sanitized())
                    .at(place_text(link, &self.home));
                let link = link.clone();
                self.show_problem_way(&problem, Way::Again(Again::Follow { panel, link }));
                Vec::new()
            }
        };
        self.end_work(panel, link);
        effects
    }
}
