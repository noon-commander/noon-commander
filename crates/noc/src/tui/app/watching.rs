//! The directories that the panels show are watched, and read again once they change
//! (ADR 0170).

use std::path::PathBuf;

use noc_vfs::{Location, VolumeKind};

use super::{App, Effect, Host, within};
use crate::tui::places::volume_of;
use crate::tui::tasks::{HostHandle, Wanted, Watched};

impl App {
    /// The directories that the panels show or go to, in every tab, local ones and those on
    /// connected hosts, if they changed since the last call: what the tasks are to watch.
    pub(crate) fn take_watched(&mut self) -> Option<Wanted> {
        let mut wanted: Wanted = Vec::new();
        for tab in self.left.iter().chain(self.right.iter()) {
            let going = tab.panel.pending_request().map(|request| request.location);
            for location in [Some(tab.panel.location().clone()), going]
                .into_iter()
                .flatten()
            {
                if let Some(watch) = self.watch_of(location)
                    && !wanted.iter().any(|(watched, _)| *watched == watch.0)
                {
                    wanted.push(watch);
                }
            }
        }
        let watched: Vec<Watched> = wanted.iter().map(|(watched, _)| watched.clone()).collect();
        if watched == self.watched {
            return None;
        }
        self.unwatched.retain(|dir| {
            let here = |it: &Watched| matches!(it, Watched::Local { dir: at, .. } if at == dir);
            watched.iter().any(here)
        });
        self.watched = watched;
        Some(wanted)
    }

    /// Takes word of whether the changes of the local directory `dir` are seen; whether that
    /// changes what the panels show.
    pub(crate) fn dir_watched(&mut self, dir: PathBuf, seen: bool) -> bool {
        if seen {
            self.unwatched.remove(&dir)
        } else {
            self.unwatched.insert(dir)
        }
    }

    /// How to watch `location`: through the connection of its host, if it is connected.
    fn watch_of(&self, location: Location) -> Option<(Watched, Option<HostHandle>)> {
        match &location {
            Location::Local(dir) => {
                let network = volume_of(&self.volumes, dir)
                    .is_some_and(|volume| volume.kind == VolumeKind::Network);
                let dir = dir.clone();
                Some((Watched::Local { dir, network }, None))
            }
            // The home directory of a host, before the listing tells its path.
            Location::Remote { path, .. } if path.as_bytes().is_empty() => None,
            Location::Remote { host, .. } => match self.hosts.get(host) {
                Some(Host::Connected {
                    connection, handle, ..
                }) => {
                    let connection = *connection;
                    let handle = Some(handle.clone());
                    Some((
                        Watched::Remote {
                            location,
                            connection,
                        },
                        handle,
                    ))
                }
                _ => None,
            },
        }
    }

    /// Takes a change of `dir`: the panels that show it or go to it read it again, once nothing
    /// holds them back, and hidden tabs once they show. Not those on or in what a job moves or
    /// deletes, which follow it once the job ends.
    pub(crate) fn dir_changed(&mut self, dir: &Location) {
        let followed = self
            .jobs
            .iter()
            .any(|job| job.followed.iter().any(|(source, _)| within(source, dir)));
        if followed {
            return;
        }
        for tab in self.left.iter_mut().chain(self.right.iter_mut()) {
            tab.panel.mark_changed(dir);
        }
    }

    /// The listings of the directories that changed in the panels that show them, as far as
    /// nothing holds them back; a hidden tab reads its directory once it shows.
    pub(crate) fn take_refreshes(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        for id in self.panel_ids() {
            let shown = self.is_shown(id);
            let reachable = self
                .panel_of(id)
                .is_some_and(|panel| self.handle_for(panel.location()).is_ok());
            let Some(tab) = self.tab_mut(id) else {
                continue;
            };
            if !tab.panel.changed() {
                continue;
            }
            // Not while it waits for a listing: reading where it is would send it back there.
            if !shown {
                tab.stale |= reachable && tab.panel.pending_request().is_none();
                continue;
            }
            // shortcut: a directory that keeps changing is read again as soon as its last
            // listing came, which a listing that takes longer than a second keeps busy; upgrade
            // to a gap as long as the listing took if users hit it.
            if reachable && let Some(request) = tab.panel.refresh() {
                effects.extend(self.route(id, request));
            }
        }
        effects
    }
}
