//! The local selection of `f E`, including symlink targets only on request.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use noc_ops::ChmodTarget;
use noc_vfs::{FileKind, Location, Metadata};
use tokio_util::sync::{CancellationToken, DropGuard};

use super::{App, Effect, Job, JobKind, Message, Open, Purpose, files_and_dirs};
use crate::i18n::fl;
use crate::tui::cells;
use crate::tui::describe::Reason;
use crate::tui::dialog::Dialog;
use crate::tui::panel::home_text;
use crate::tui::window::Callout;

#[derive(Debug)]
pub(super) struct Attributes {
    dir: Location,
    single_link: Option<String>,
    targets: Vec<ChmodTarget>,
    links: Vec<(PathBuf, Metadata)>,
    /// Dropping this check or its dialog cancels the lookup, including a reply on its way.
    following: Option<DropGuard>,
}

impl Attributes {
    fn modes(&self) -> Vec<(FileKind, u32)> {
        self.targets
            .iter()
            .filter_map(|target| Some((target.metadata.kind, target.metadata.permissions?)))
            .collect()
    }

    fn skipped_links(&self) -> Option<(Callout, String)> {
        let count = self.links.len();
        if count == 0 {
            return None;
        }
        let text = match &self.single_link {
            Some(link) => format!("{link}\n{}", fl!("attributes-one-link")),
            None => fl!("attributes-skip-links", count = count),
        };
        Some((Callout::Info, text))
    }

    fn following_links(&self, status: Option<(Callout, String)>) -> Option<(Callout, String)> {
        match (&self.single_link, status) {
            (Some(link), Some((kind, text))) => Some((kind, format!("{text}\n{link}"))),
            (Some(link), None) => Some((Callout::Info, link.clone())),
            (None, status) => status,
        }
    }
}

impl App {
    pub(super) fn ask_attributes(&mut self) {
        let (dir, chosen) = self.panel(self.active).chosen();
        let Location::Local(here) = &dir else {
            self.message = Some(Message::Warning(fl!("message-attributes-remote")));
            return;
        };
        let single = chosen.len() == 1;
        let mut summary = match chosen.as_slice() {
            [] => return,
            [entry] => {
                let name = cells::sanitize(&entry.name);
                if let Some(target) = &entry.link_target {
                    let path = home_text(Path::new(OsStr::from_bytes(target)), &self.home);
                    fl!("attributes-link", name = name, path = path)
                } else {
                    name
                }
            }
            many => {
                let (files, dirs) = files_and_dirs(many);
                fl!("marked-entries", files = files, dirs = dirs)
            }
        };
        let mut targets = Vec::new();
        let mut links = Vec::new();
        let mut skipped = 0;
        for entry in chosen {
            let path = here.join(OsStr::from_bytes(&entry.name));
            let metadata = &entry.metadata;
            match metadata.kind {
                FileKind::Symlink => links.push((path, metadata.clone())),
                FileKind::File | FileKind::Dir if metadata.permissions.is_some() => {
                    targets.push(ChmodTarget {
                        path,
                        metadata: metadata.clone(),
                        link: None,
                    });
                }
                _ => skipped += 1,
            }
        }
        if skipped > 0 {
            summary = format!(
                "{}\n{summary}",
                fl!("attributes-skip-other", count = skipped)
            );
        }
        let selection = Attributes {
            dir,
            single_link: (single && !links.is_empty()).then(|| std::mem::take(&mut summary)),
            targets,
            links,
            following: None,
        };
        let dialog = Dialog::permissions(&summary, &selection.modes(), selection.skipped_links());
        self.dialogs.push_back(Open {
            dialog,
            purpose: Purpose::Attributes(selection),
        });
    }

    /// Keyboard, hot letters and mouse presses all come through the same dialog event.
    pub(super) fn follow_attributes(&mut self) -> Vec<Effect> {
        let Some(Open {
            dialog,
            purpose: Purpose::Attributes(selection),
        }) = self.dialogs.front_mut()
        else {
            return Vec::new();
        };
        let follow = dialog.checked(0);
        if follow == selection.following.is_some() {
            return Vec::new();
        }
        if !follow {
            selection.following = None;
            selection.targets.retain(|target| target.link.is_none());
            dialog.set_permissions(selection.skipped_links(), &selection.modes());
            return Vec::new();
        }
        let cancel = CancellationToken::new();
        selection.following = Some(cancel.clone().drop_guard());
        let reading = (Callout::Info, fl!("attributes-reading"));
        dialog.set_permissions(selection.following_links(Some(reading)), &[]);
        vec![Effect::ReadPermissions {
            id: dialog.id(),
            links: selection.links.clone(),
            cancel,
        }]
    }

    pub(crate) fn permissions_read(
        &mut self,
        id: u64,
        results: Vec<Result<ChmodTarget, Reason>>,
        cancel: &CancellationToken,
    ) {
        if cancel.is_cancelled() {
            return;
        }
        let Some(Open {
            dialog,
            purpose: Purpose::Attributes(selection),
        }) = self.dialogs.iter_mut().find(|open| open.dialog.id() == id)
        else {
            return;
        };
        let mut skipped = 0;
        let mut first = None;
        for result in results {
            match result {
                Ok(target) => selection.targets.push(target),
                Err(reason) => {
                    skipped += 1;
                    first.get_or_insert(reason);
                }
            }
        }
        let warning = first.map(|reason| {
            let reason = reason.sanitized().one_line();
            let warning = fl!("attributes-unresolved", count = skipped, reason = reason);
            (Callout::Warning, warning)
        });
        dialog.set_permissions(selection.following_links(warning), &selection.modes());
    }

    pub(super) fn start_chmod(&mut self, dialog: &Dialog, selection: Attributes) -> Vec<Effect> {
        let Some(change) = dialog.mode_change() else {
            return Vec::new();
        };
        let noted = self.note(&selection.dir);
        let inodes = selection
            .targets
            .iter()
            .filter_map(|target| target.metadata.inode)
            .collect();
        self.last_job += 1;
        let id = self.last_job;
        let cancel = CancellationToken::new();
        let kind = JobKind::Attributes { inodes };
        let job = Job::new(id, kind, vec![selection.dir], cancel.clone(), &self.home);
        let effect = Effect::Chmod {
            id,
            targets: selection.targets,
            change,
            cancel,
            pause: job.pause.subscribe(),
        };
        let mut effects = self.launch(job, effect);
        effects.extend(noted);
        effects
    }
}
