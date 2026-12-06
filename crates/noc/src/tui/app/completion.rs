//! Completing paths, hosts, and commands in fields.

use std::path::PathBuf;

use noc_vfs::{DirEntry, Location};
use ratatui::style::Style;

use crate::tui::cd;
use crate::tui::complete::{self, Candidate, Choices, Kind, Offer, Outcome, Quote};
use crate::tui::panel::{Destination, Panel};

use super::{App, Completes, Completing, Effect, FieldCompletion, FieldHosts, Host, Pick, Purpose};

impl App {
    /// What the path field of a dialog for `purpose` completes: from which directory, what it
    /// takes, and which hosts; and where `:` starts, for Go to directory only.
    fn completion_of(&self, purpose: &Purpose) -> Option<FieldCompletion> {
        let (panel, offer, hosts) = match purpose {
            Purpose::GoToDir { panel } => (*panel, Offer::Dirs, FieldHosts::All),
            // From where the sources are, as the field is read.
            Purpose::Transfer { dir, .. } => {
                return Some(FieldCompletion {
                    here: dir.clone(),
                    last_local: None,
                    offer: Offer::Any,
                    hosts: FieldHosts::Connected,
                });
            }
            Purpose::Mkdir { panel } => (*panel, Offer::Dirs, FieldHosts::None),
            Purpose::SaveFile { dir, .. } => {
                return Some(FieldCompletion {
                    here: dir.clone(),
                    last_local: None,
                    offer: Offer::Any,
                    hosts: FieldHosts::None,
                });
            }
            _ => return None,
        };
        let shown = self.panel_of(panel)?;
        let last_local =
            matches!(purpose, Purpose::GoToDir { .. }).then(|| self.last_local(shown).0);
        Some(FieldCompletion {
            here: shown.location().clone(),
            last_local,
            offer,
            hosts,
        })
    }

    /// Where `:` leads in Go to directory of `panel`: its directory if it is local, else the
    /// last local one it showed, else the home directory; as a path, and as where to go with
    /// the cursor where it was.
    pub(super) fn last_local(&self, panel: &Panel) -> (PathBuf, Destination) {
        let destination = match panel.location() {
            Location::Local(_) => panel.here(),
            Location::Remote { .. } => panel
                .last_local()
                .unwrap_or_else(|| Destination::to(Location::Local(self.home.clone()))),
        };
        let dir = match destination.location() {
            Location::Local(dir) => dir.clone(),
            Location::Remote { .. } => self.home.clone(),
        };
        (dir, destination)
    }

    /// Completes the path before the cursor in the field of the dialog in front: lists the
    /// directory it is in, read as that dialog reads its text, and the hosts it may name. `pick`
    /// says which match goes in first, if any; after an edit, `old` is the completion whose
    /// list showed, or was on its way.
    pub(super) fn complete(&mut self, pick: Pick, old: Option<Completing>) -> Vec<Effect> {
        let Some(open) = self.dialogs.front() else {
            return Vec::new();
        };
        if !open.dialog.completes() {
            return Vec::new();
        }
        let Some(FieldCompletion {
            here,
            last_local,
            offer,
            hosts,
        }) = self.completion_of(&open.purpose)
        else {
            return Vec::new();
        };
        let Some(open) = self.dialogs.front_mut() else {
            return Vec::new();
        };
        let before = open.dialog.around_cursor().0.to_owned();
        if before == "~" && pick != Pick::None {
            open.dialog.replace_before_cursor("~/");
            return Vec::new();
        }
        let connected: Vec<String> = self
            .hosts
            .iter()
            .filter(|(_, state)| matches!(state, Host::Connected { .. }))
            .map(|(host, _)| host.clone())
            .collect();
        let is_host = |host: &str| match hosts {
            FieldHosts::All => true,
            FieldHosts::Connected => connected.iter().any(|known| known == host),
            FieldHosts::None => false,
        };
        let split = complete::split(&before, last_local.is_some(), is_host);
        let word = match before.split_once(':') {
            Some(("", _)) if last_local.is_some() => 1,
            Some((host, _)) if !host.is_empty() && !host.contains('/') && is_host(host) => {
                host.len() + 1
            }
            _ => 0,
        };
        let dir = cd::directory(
            &split.dir,
            &here,
            &self.home,
            last_local.as_deref(),
            is_host,
        );
        // A host that is not connected has nothing to list.
        let host = self.handle_for(&dir).unwrap_or(None);
        let list_hosts = split.hosts && hosts == FieldHosts::All;
        let completing = Completing {
            generation: 0,
            target: Completes::Field,
            pick,
            before,
            keep: split.dir,
            word,
            prefix: split.prefix,
            offer,
            quote: Quote::Plain,
            hosts: if split.hosts { hosts } else { FieldHosts::None },
            connected,
            cursor: None,
            names: None,
            choices: None,
        };
        let Some(generation) = self.begin(completing, old) else {
            return Vec::new();
        };
        vec![Effect::ListNames {
            generation,
            dir: Some(dir),
            host,
            hosts: list_hosts,
        }]
    }

    /// Starts `completing` under a new generation, which it returns for the listing of its
    /// names; or, after an edit that leaves the directory as `old` had it, with the names of
    /// `old`, which it filters at once or still waits for, with no listing. The list that shows
    /// for the same directory, as Ctrl+d lists it again, stays until the names come, so that it
    /// does not blink.
    fn begin(&mut self, completing: Completing, old: Option<Completing>) -> Option<u64> {
        if let Some(old) = old.filter(|old| old.keep == completing.keep) {
            self.completion = Some(Completing {
                generation: old.generation,
                names: old.names,
                ..completing
            });
            self.offer();
            return None;
        }
        let shown = self
            .completion
            .take()
            .filter(|now| now.target == completing.target && now.keep == completing.keep)
            .and_then(|now| now.choices);
        self.completions += 1;
        self.completion = Some(Completing {
            generation: self.completions,
            choices: shown,
            ..completing
        });
        Some(self.completions)
    }

    /// Completes the word before the cursor on the command line, as vim's `:!` does: in a
    /// local panel, the first word as a command of `$PATH`, unless it names a directory, and
    /// the others as files from the panel's directory, where the command runs; on a host, every
    /// word as files there, through its session. Names go in escaped for the shell. With
    /// `pick` and `old`, as [`App::complete`]; an edit into another word closes the list,
    /// as a blank ends vim's completion.
    pub(super) fn complete_command(&mut self, pick: Pick, old: Option<Completing>) -> Vec<Effect> {
        let Some(line) = &mut self.command_line else {
            return Vec::new();
        };
        let Some((lead, command)) = line.command_before_cursor() else {
            return Vec::new();
        };
        let word = complete::word(command);
        let keep = format!("{lead}{}", word.keep);
        let start = lead.len() + word.start;
        if old.as_ref().is_some_and(|old| old.word != start) {
            return Vec::new();
        }
        let before = line.before_cursor().to_owned();
        if pick != Pick::None && word.dir.is_empty() && &before[keep.len()..] == "~" {
            line.replace_before_cursor(&format!("{keep}~/"));
            return Vec::new();
        }
        let here = self.panel(self.active).location().clone();
        let commands = word.first && word.dir.is_empty() && matches!(here, Location::Local(_));
        let dir = cd::directory(&word.dir, &here, &self.home, None, |_| false);
        // Commands are listed by their prefix: a shorter one lists them again.
        let by_prefix = word.first && matches!(dir, Location::Local(_));
        let old = old.filter(|old| !by_prefix || word.prefix.starts_with(&old.prefix));
        // `~` on a host is relative, where the panels' paths are absolute.
        let listed = self.absolute(dir.clone());
        let cursor = self
            .panel(self.active)
            .under_cursor()
            .filter(|(at, _)| !commands && *at == listed)
            .map(|(_, entry)| entry.name.clone());
        let completing = Completing {
            generation: 0,
            target: Completes::CommandLine,
            pick,
            before,
            keep,
            word: start,
            prefix: word.prefix.clone(),
            offer: Offer::Any,
            quote: Quote::Shell,
            hosts: FieldHosts::None,
            connected: Vec::new(),
            cursor,
            names: None,
            choices: None,
        };
        let Some(generation) = self.begin(completing, old) else {
            return Vec::new();
        };
        if commands {
            return vec![Effect::ListCommands {
                generation,
                dirs: self.command_dirs.clone(),
                prefix: word.prefix,
                with_dirs: false,
            }];
        }
        // A command named by its path, as vim's `:!` completes it: directories and programs.
        if word.first
            && let Location::Local(path) = &dir
        {
            return vec![Effect::ListCommands {
                generation,
                dirs: vec![path.clone()],
                prefix: word.prefix,
                with_dirs: true,
            }];
        }
        // The line opens on a host only while it is connected.
        let host = self.handle_for(&dir).unwrap_or(None);
        vec![Effect::ListNames {
            generation,
            dir: Some(dir),
            host,
            hosts: false,
        }]
    }

    /// Takes the result of an [`Effect::ListNames`] or [`Effect::ListCommands`], and offers
    /// the names that match.
    pub(crate) fn names(
        &mut self,
        generation: u64,
        entries: Result<Vec<DirEntry>, String>,
        hosts: &[String],
    ) {
        let Some(completing) = &self.completion else {
            return;
        };
        if completing.generation != generation || completing.names.is_some() {
            return;
        }
        // A list that stayed while it was listed again keeps what was chosen in it meanwhile,
        // and its next edit filters these names.
        let moved = self.before_cursor(completing.target) != Some(completing.before.as_str());
        if moved && completing.choices.is_none() {
            self.completion = None;
            return;
        }
        let entries = entries.unwrap_or_else(|reason| {
            tracing::debug!(%reason, "cannot list names to complete");
            Vec::new()
        });
        let looks = (self.decor, &self.theme);
        let mut candidates = complete::from_names(entries, completing.offer, looks);
        let aliases = match completing.hosts {
            FieldHosts::All => hosts,
            FieldHosts::Connected => &completing.connected[..],
            FieldHosts::None => &[],
        };
        let server = self.decor.icons().then_some(self.theme.glyphs.hosts.idle);
        candidates.extend(aliases.iter().map(|alias| Candidate {
            name: alias.clone(),
            kind: Kind::Host,
            icon: server,
            style: Style::new(),
        }));
        if let Some(completing) = &mut self.completion {
            completing.names = Some(candidates);
        }
        if !moved {
            self.offer();
        }
    }

    /// Matches the names listed against the part typed: one goes in the field; of several, the
    /// one `pick` says goes in, and a list of them shows. With `Pick::None`, a list shows even
    /// one, with none put in. With none, it closes.
    fn offer(&mut self) {
        let hidden = self.config.ui.show_hidden;
        let Some(completing) = &mut self.completion else {
            return;
        };
        let Some(names) = &completing.names else {
            return;
        };
        let (target, quote, pick) = (completing.target, completing.quote, completing.pick);
        let keep = completing.keep.clone();
        let text = match complete::complete(&completing.prefix, names, hidden) {
            Outcome::Nothing => {
                completing.choices = None;
                None
            }
            Outcome::One(candidate) if pick != Pick::None => Some(candidate.typed(quote)),
            Outcome::One(candidate) => {
                completing.choices = Some(Choices::new(vec![candidate], quote, None));
                None
            }
            Outcome::List(items) => {
                let chosen = match pick {
                    Pick::First => Some(
                        completing
                            .cursor
                            .as_deref()
                            .and_then(|name| {
                                items.iter().position(|item| item.name.as_bytes() == name)
                            })
                            .unwrap_or(0),
                    ),
                    Pick::Last => items.len().checked_sub(1),
                    Pick::None => None,
                };
                let choices = Choices::new(items, quote, chosen);
                let text = choices.current();
                completing.choices = Some(choices);
                text
            }
        };
        if !self.lists(target) {
            self.completion = None;
        }
        if let Some(text) = text {
            self.put_before_cursor(target, &format!("{keep}{text}"));
        }
    }
}
