//! The local selection of `f E`. A link's own mode is for display only.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use noc_ops::{ChmodTarget, Ownership};
use noc_vfs::{FileKind, Location, Metadata};
use tokio_util::sync::{CancellationToken, DropGuard};

use super::{App, Effect, Job, JobKind, Message, Open, Purpose, files_and_dirs};
use crate::i18n::fl;
use crate::tui::cells;
use crate::tui::describe::Reason;
use crate::tui::dialog::{Chmod, Dialog, Links};
use crate::tui::machine::{Account, Names};
use crate::tui::panel::home_text;
use crate::tui::symlink::Name;
use crate::tui::window::Callout;

#[derive(Debug)]
pub(super) struct Attributes {
    dir: Location,
    tab: usize,
    single_link: bool,
    targets: Vec<ChmodTarget>,
    links: Vec<(PathBuf, Metadata)>,
    unsupported: usize,
    /// Dropping this check or its dialog cancels the lookup, including a reply on its way.
    following: Option<DropGuard>,
}

impl Attributes {
    fn modes(&self) -> Vec<(FileKind, u32)> {
        if self.targets.is_empty() && self.following.is_none() {
            return self
                .links
                .iter()
                .filter_map(|(_, link)| Some((FileKind::Symlink, link.permissions?)))
                .collect();
        }
        self.targets
            .iter()
            .filter_map(|target| Some((target.metadata.kind, target.metadata.permissions?)))
            .collect()
    }

    fn owner_hints(&self, names: &Names) -> [Option<String>; 2] {
        let links = self.links.iter().filter_map(|(_, link)| {
            (self.following.is_none() && link.permissions.is_some()).then_some(link)
        });
        let entries = self
            .targets
            .iter()
            .map(|target| &target.metadata)
            .chain(links);
        let hint = |id: fn(&Metadata) -> Option<u32>,
                    names: &std::collections::HashMap<u32, String>| {
            let mut ids = entries.clone().map(id);
            let first = ids.next()??;
            Some(if ids.any(|next| next != Some(first)) {
                fl!("permissions-mixed-placeholder")
            } else if let Some(name) = names.get(&first) {
                fl!(
                    "permissions-identity",
                    name = name.clone(),
                    id = first.to_string()
                )
            } else {
                first.to_string()
            })
        };
        [
            hint(|m| m.uid, &names.users),
            hint(|m| m.gid, &names.groups),
        ]
    }

    fn show_exclusions(&self, dialog: &mut Dialog) {
        if self.following.is_none() {
            let available = self
                .links
                .iter()
                .filter(|(_, link)| link.permissions.is_some())
                .count();
            let skipped = self.links.len() - available;
            if skipped > 0 {
                let mut reason = fl!("attributes-link-unavailable");
                if !self.single_link {
                    reason = fl!("attributes-unresolved", count = skipped, reason = reason);
                }
                dialog.permission_notice(Callout::Warning, reason);
            }
            if !self.single_link && available > 0 {
                let text = fl!("attributes-link-owners", count = available);
                dialog.permission_notice(Callout::Info, text);
            }
        }
        if self.unsupported > 0 {
            let text = fl!("attributes-skip-other", count = self.unsupported);
            dialog.permission_notice(Callout::Warning, text);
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
        let mut single_link = None;
        let summary = match chosen.as_slice() {
            [] => return,
            [entry] if entry.metadata.kind == FileKind::Symlink => {
                let name = cells::sanitize(&entry.name);
                single_link = Some(if let Some(target) = &entry.link_target {
                    let path = home_text(Path::new(OsStr::from_bytes(target)), &self.home);
                    Name::linked(&name, &path, &self.theme)
                } else {
                    Name::plain(name)
                });
                String::new()
            }
            [entry] => cells::sanitize(&entry.name),
            many => {
                let (files, dirs) = files_and_dirs(many);
                fl!("marked-entries", files = files, dirs = dirs)
            }
        };
        let mut targets = Vec::new();
        let mut links = Vec::new();
        let mut unsupported = 0;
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
                        resolved: None,
                    });
                }
                _ => unsupported += 1,
            }
        }
        let selection = Attributes {
            dir,
            tab: 0,
            single_link: single_link.is_some(),
            targets,
            links,
            unsupported,
            following: None,
        };
        let links =
            (!selection.links.is_empty()).then(|| single_link.map_or(Links::Group, Links::Single));
        let mut dialog = Dialog::permissions(&summary, &selection.modes(), links);
        dialog.selection_owners(selection.owner_hints(&self.panel(self.active).owners));
        selection.show_exclusions(&mut dialog);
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
        let switched = selection.tab != dialog.tab();
        selection.tab = dialog.tab();
        let follow = dialog.checked(0) && !selection.links.is_empty();
        if follow == selection.following.is_some() {
            return Vec::new();
        }
        let effects = if follow {
            let cancel = CancellationToken::new();
            selection.following = Some(cancel.clone().drop_guard());
            dialog.reading_permissions();
            dialog.selection_owners([None, None]);
            vec![Effect::ReadPermissions {
                id: dialog.id(),
                links: selection.links.clone(),
                cancel,
            }]
        } else {
            selection.following = None;
            selection.targets.retain(|target| target.link.is_none());
            dialog.set_permissions(&selection.modes());
            Vec::new()
        };
        selection.show_exclusions(dialog);
        if switched {
            // Cancelling the other tab's lookup can make more controls available.
            dialog.focus_first();
        }
        if !follow {
            self.show_owner_hints(0);
        }
        effects
    }

    fn show_owner_hints(&mut self, index: usize) {
        if let Purpose::Attributes(selection) = &self.dialogs[index].purpose {
            let hints = selection.owner_hints(&self.panel(self.active).owners);
            self.dialogs[index].dialog.selection_owners(hints);
        }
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
        let Some(index) = self.dialogs.iter().position(|open| open.dialog.id() == id) else {
            return;
        };
        let Open {
            dialog,
            purpose: Purpose::Attributes(selection),
        } = &mut self.dialogs[index]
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
        dialog.set_permissions(&selection.modes());
        if let Some(reason) = first {
            let reason = reason.sanitized().one_line();
            if selection.single_link {
                dialog.permission_notice(Callout::Error, reason);
            } else {
                let text = fl!("attributes-unresolved", count = skipped, reason = reason);
                dialog.permission_notice(Callout::Warning, text);
            }
        }
        let included = selection.links.len() - skipped;
        if !selection.single_link && included > 0 {
            let text = fl!("attributes-follow-links", count = included);
            dialog.permission_notice(Callout::Info, text);
        }
        selection.show_exclusions(dialog);
        self.show_owner_hints(index);
    }

    pub(crate) fn owner_checked(
        &mut self,
        id: u64,
        result: Result<Ownership, (Account, String)>,
        cancel: &CancellationToken,
    ) -> Vec<Effect> {
        if cancel.is_cancelled() {
            return Vec::new();
        }
        let Some(index) = self.dialogs.iter().position(|open| open.dialog.id() == id) else {
            return Vec::new();
        };
        match result {
            Err((field, message)) => self.dialogs[index].dialog.owner_error(field, message),
            Ok(owner) => {
                if let Some(Open {
                    dialog,
                    purpose: Purpose::Attributes(selection),
                }) = self.dialogs.remove(index)
                {
                    return self.start_chmod(&dialog, selection, owner);
                }
            }
        }
        Vec::new()
    }

    pub(super) fn start_chmod(
        &mut self,
        dialog: &Dialog,
        mut selection: Attributes,
        owner: Ownership,
    ) -> Vec<Effect> {
        let Some(change) = dialog.chmod() else {
            return Vec::new();
        };
        if owner != Ownership::default() && selection.following.is_none() {
            for (path, metadata) in selection.links {
                if metadata.permissions.is_some() {
                    selection.targets.push(ChmodTarget {
                        path,
                        metadata,
                        link: None,
                        resolved: None,
                    });
                }
            }
        }
        let noted = self.note(&selection.dir);
        let inodes = selection
            .targets
            .iter()
            .filter_map(|target| target.metadata.inode)
            .collect();
        self.last_job += 1;
        let id = self.last_job;
        let cancel = CancellationToken::new();
        let kind = JobKind::Attributes {
            inodes,
            recursive: matches!(change, Chmod::Recursive(_)),
        };
        let job = Job::new(id, kind, vec![selection.dir], cancel.clone(), &self.home);
        let effect = Effect::Chmod {
            id,
            targets: selection.targets,
            change,
            owner,
            cancel,
            pause: job.pause.subscribe(),
        };
        let mut effects = self.launch(job, effect);
        effects.extend(noted);
        effects
    }
}
