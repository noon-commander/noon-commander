//! Dialogs: their keys, their answers, and the errors they show.

use std::io;
use std::path::Path;

use noc_config::{HostConfig, SftpHost};
use noc_ops::{Decision, Later, Resolution};
use noc_vfs::Location;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::i18n::fl;
use crate::tui::command::CommandLine;
use crate::tui::complete::{self, ChoicesEvent};
use crate::tui::configuration::run_of;
use crate::tui::describe;
use crate::tui::dialog::{Button, Dialog, DialogEvent, Problem};
use crate::tui::keymap::{Action, Context, Resolved, Typed};
use crate::tui::panel::{self, home_text, place_text};
use crate::tui::search::{Slot, Switch};
use crate::tui::transfer::{self};

use super::{
    Again, App, Change, Completes, Completing, Effect, HOST_OTHER_DIR, HOST_RUN, HOST_START_DIR,
    Handover, Host, Open, Pick, Purpose, Way, choices_for, pick_of,
};

impl App {
    /// The walk can ask between frames. Even a drawn button can still be covered by a
    /// shrinking window, which the stage adds at the end of the frame.
    pub(super) fn opening_diff_copy(&self) -> bool {
        let Some(Purpose::DiffCopy { id, .. }) = self.dialog_in_front().map(|open| &open.purpose)
        else {
            return false;
        };
        self.diffing
            .as_ref()
            .is_some_and(|tree| tree.id == *id && tree.permission.is_some())
            && (self.spots.diff_copy != Some(*id) || self.frame_due().is_some())
    }

    /// Gives a key to the dialog in front, and does what it was for once it closes. In a path
    /// field, Tab or Shift+Tab completes, Ctrl+d lists the matches, and the list of completions
    /// takes the keys while it shows; edits of the field filter it.
    pub(super) fn handle_dialog(&mut self, input: Resolved) -> Vec<Effect> {
        // Enter on Cancel during a check must not confirm a Yes that has yet to appear.
        if matches!(input, Resolved::Action(Action::Confirm | Action::Toggle))
            && let Some(open) = self.dialog_in_front()
            && let Purpose::Quit {
                copies: Some(copies),
            } = &open.purpose
            && copies.is_empty()
            && (!open.dialog.shows_default() || self.frame_due().is_some())
        {
            return Vec::new();
        }
        if self.switch_completion(Completes::Field, input) {
            return Vec::new();
        }
        if let Some(effects) = self.change_dir(Completes::Field, input) {
            return effects;
        }
        if self.choose(Completes::Field, input) {
            // Ctrl+d put back what was typed, which it lists again, the list staying meanwhile.
            if input == Resolved::Action(Action::ListCompletions) {
                return self.complete(Pick::None, None);
            }
            return Vec::new();
        }
        if let Some(pick) = pick_of(input) {
            return self.complete(pick, None);
        }
        let filtering = self.take_completion(Completes::Field);
        let Some(open) = self.dialogs.front_mut() else {
            return Vec::new();
        };
        let typed = Typed {
            resolved: input,
            extra: self.extra,
        };
        let event = open.dialog.handle_typed(typed, &mut self.registers);
        let edited = matches!(event, DialogEvent::Pending)
            && filtering
                .as_ref()
                .is_some_and(|(_, text)| open.dialog.text() != text);
        let mut effects = self.dialog_event(event);
        if edited && let Some((old, _)) = filtering {
            effects.extend(self.complete(Pick::None, Some(old)));
        }
        effects
    }

    /// Takes the completion for `target` away, as any key that is not the list's and starts
    /// none does; with the text of `target` now, if its list shows, or its names are on their
    /// way, for an edit to filter it.
    pub(super) fn take_completion(&mut self, target: Completes) -> Option<(Completing, String)> {
        let completing = self
            .completion
            .take()
            .filter(|completing| completing.target == target && completing.choices.is_some())?;
        let text = match target {
            Completes::Field => self.dialogs.front()?.dialog.text(),
            Completes::CommandLine => self.command_line.as_ref()?.text(),
        };
        Some((completing, text.to_owned()))
    }

    /// Gives a key to the list of completions for `target`, if it shows; whether the key was
    /// the list's. Any other key goes on to the field. While its names are on their way, the
    /// keys that move in it or keep a match do nothing.
    pub(super) fn choose(&mut self, target: Completes, input: Resolved) -> bool {
        let waits = self.completion.as_ref().is_some_and(Completing::waits);
        let Some(choices) = choices_for(&mut self.completion, target) else {
            return false;
        };
        let event = match input {
            Resolved::Action(
                Action::Complete
                | Action::Down
                | Action::Up
                | Action::PageDown
                | Action::PageUp
                | Action::AcceptCompletion,
            ) if waits => return true,
            Resolved::Action(action) => choices.handle(action),
            Resolved::Insert(_) | Resolved::Hotkey(_) => ChoicesEvent::Passed,
        };
        self.take_choices(event)
    }

    /// The keys after Ctrl+s in the list of completions for `target`, if it shows: they switch
    /// how it matches, or its case, and it matches again what was typed, which goes back in the
    /// field, with none chosen, as after Ctrl+d; where nothing matches, it stays and says so, for
    /// the next switch (ADR 0161). Whether the key was one of them.
    pub(super) fn switch_completion(&mut self, target: Completes, input: Resolved) -> bool {
        let Resolved::Action(action) = input else {
            return false;
        };
        let Some(switch) = Switch::of(action) else {
            return false;
        };
        let Some(completing) = self
            .completion
            .as_mut()
            .filter(|completing| completing.target == target && completing.choices.is_some())
        else {
            return false;
        };
        if completing.input.switch(switch) {
            completing.pick = Pick::None;
            completing.switched = true;
            let before = completing.before.clone();
            self.searches.keep(Slot::Completion, completing.input);
            self.put_before_cursor(target, &before);
            self.offer();
        }
        true
    }

    /// Left and Right in the list of completions for `target`, as in vim's pop-up menu of the
    /// command line: Left completes again in the parent of the directory listed, and Right in
    /// the directory chosen, as Tab does there; with none to go into, Right closes the list and
    /// goes to the field.
    /// `None` where the key is not one of them.
    pub(super) fn change_dir(&mut self, target: Completes, input: Resolved) -> Option<Vec<Effect>> {
        let up = match input {
            Resolved::Action(Action::CompleteParent) => true,
            Resolved::Action(Action::CompleteInto) => false,
            _ => return None,
        };
        let completing = self
            .completion
            .as_ref()
            .filter(|completing| completing.target == target && completing.choices.is_some())?;
        let before = self.before_cursor(target)?;
        let (lead, word) = before.split_at(completing.word.min(before.len()));
        let word = if up {
            complete::up_dir(word)
        } else if let Some(word) = complete::down_dir(word) {
            word
        } else {
            self.completion = None;
            let right = Resolved::Action(Action::Right);
            return Some(match target {
                Completes::Field => self.handle_dialog(right),
                Completes::CommandLine => self.handle_command_line(right),
            });
        };
        let before = format!("{lead}{word}");
        // It stays until the names of the directory come.
        let old = self.completion.take();
        self.put_before_cursor(target, &before);
        Some(match target {
            Completes::Field => self.complete(Pick::Common, old),
            Completes::CommandLine => self.complete_command(Pick::Common, old),
        })
    }

    /// Does what a key or a press did to the list of completions: puts a match in, or what
    /// was typed, and closes the list if it is done. Whether it was the list's.
    pub(super) fn take_choices(&mut self, event: ChoicesEvent) -> bool {
        let Some(completing) = &self.completion else {
            return false;
        };
        let (text, close) = match event {
            ChoicesEvent::Show { text, close } => (text, close),
            ChoicesEvent::Closed => {
                self.completion = None;
                return true;
            }
            ChoicesEvent::Passed => return false,
        };
        let target = completing.target;
        let before = match text {
            Some(text) => format!("{}{text}", completing.keep),
            None => completing.before.clone(),
        };
        if close {
            self.completion = None;
        }
        self.put_before_cursor(target, &before);
        true
    }

    /// The text before the cursor where a completion for `target` goes, if it can go there
    /// now: the path field of the dialog in front, or the command line with the keys.
    pub(super) fn before_cursor(&self, target: Completes) -> Option<&str> {
        match target {
            Completes::Field => self
                .dialogs
                .front()
                .filter(|open| open.dialog.completes())
                .map(|open| open.dialog.around_cursor().0),
            Completes::CommandLine => self
                .command_line
                .as_ref()
                .filter(|_| {
                    matches!(
                        self.context(),
                        Context::CommandLine | Context::CommandCompletion
                    )
                })
                .map(CommandLine::before_cursor),
        }
    }

    /// Replaces the text before the cursor where a completion for `target` goes with `before`.
    pub(super) fn put_before_cursor(&mut self, target: Completes, before: &str) {
        match target {
            Completes::Field => {
                if let Some(open) = self.dialogs.front_mut() {
                    open.dialog.replace_before_cursor(before);
                }
            }
            Completes::CommandLine => {
                if let Some(line) = &mut self.command_line {
                    line.replace_before_cursor(before);
                }
            }
        }
    }

    /// Does what the dialog in front was for, if `event` closes it.
    pub(super) fn dialog_event(&mut self, event: DialogEvent) -> Vec<Effect> {
        if let Some(effects) = self.set_question_aside(event) {
            return effects;
        }
        if event == DialogEvent::Pending {
            return self.follow_attributes();
        }
        if matches!(event, DialogEvent::Opened(_)) || self.keeps_open(event) {
            return Vec::new();
        }
        if event == DialogEvent::Pressed(Button::Ok)
            && let Some(Open {
                dialog,
                purpose: Purpose::Attributes(_),
            }) = self.dialogs.front_mut()
            && let Some((input, cancel)) = dialog.check_owner()
        {
            return vec![Effect::CheckOwner {
                id: dialog.id(),
                input,
                cancel,
            }];
        }
        let Some(open) = self.dialogs.pop_front() else {
            return Vec::new();
        };
        if let Some(host) = self.stops_jobs(&open, event) {
            self.ask_stop_jobs(&host, Some((Box::new(open), event)));
            return Vec::new();
        }
        self.dialog_closed(&open.dialog, open.purpose, event)
    }

    /// Yes delivers the held answer or disconnects directly. No restores the original prompt.
    fn disconnect_closed(
        &mut self,
        host: &str,
        held: Option<(Box<Open>, DialogEvent)>,
        yes: bool,
    ) -> Vec<Effect> {
        match (held, yes) {
            (Some((open, event)), true) => self.dialog_closed(&open.dialog, open.purpose, event),
            (Some((open, _)), false) => {
                self.dialogs.push_front(*open);
                Vec::new()
            }
            (None, true) => self.disconnect(host),
            (None, false) => Vec::new(),
        }
    }

    /// Does what a dialog was for, once `event` closed it.
    #[expect(clippy::too_many_lines, reason = "an arm for each purpose")]
    fn dialog_closed(
        &mut self,
        dialog: &Dialog,
        purpose: Purpose,
        event: DialogEvent,
    ) -> Vec<Effect> {
        let ok = event == DialogEvent::Pressed(Button::Ok);
        let yes = event == DialogEvent::Pressed(Button::Yes);
        let edit = event == DialogEvent::Pressed(Button::Edit);
        match purpose {
            Purpose::Ssh {
                host, stops, reply, ..
            } => self.answer_ssh(&host, stops, reply, dialog.answer(event)),
            Purpose::Pattern { panel, mark } if ok => self.mark_matching(panel, mark, dialog),
            Purpose::Mkdir { panel } if ok => {
                let resolved = self.panel_of(panel).map(|p| p.resolve(dialog.text()));
                if let Some(location) = resolved {
                    return self.create_dir(panel, self.absolute(location));
                }
            }
            Purpose::Delete { dir, names } if yes => return self.start_delete(dir, &names),
            Purpose::Attributes(selection) if ok => {
                return self.start_chmod(dialog, selection, noc_ops::Ownership::default());
            }
            Purpose::Transfer {
                kind,
                panel,
                dir,
                names,
                sources,
                offered,
            } if ok => {
                if kind.link().is_none() {
                    self.copy_choices.preserve = transfer::preserve(dialog);
                }
                let target = match offered {
                    Some((text, location)) if text == dialog.text() => location,
                    _ => self.resolve_target(&dir, dialog.text()),
                };
                let typed = Change::Transfer {
                    kind,
                    panel,
                    dir: dir.clone(),
                    names: names.clone(),
                    sources,
                    text: dialog.text().to_owned(),
                };
                return self.start_transfer(kind, dir, &names, target, typed);
            }
            Purpose::Failure { job, reply, .. } => {
                self.answered(job);
                let _ = reply.send(resolution_of(event, dialog));
            }
            Purpose::Conflict { answer, target, .. } => {
                return self.conflict_answered(answer, target, event, dialog);
            }
            Purpose::ConflictRename { question } if ok => {
                return self.rename_conflict(*question, dialog.text());
            }
            Purpose::ConflictRename { question } => self.restore_conflict(*question),
            Purpose::EditHost { name, old, .. } if ok => {
                return save_host(name, old.as_ref(), dialog);
            }
            Purpose::Checksum {
                dir,
                names,
                other,
                expect,
            } if ok => return self.start_checksum(dialog, dir, &names, other, expect),
            Purpose::SaveFile { dir, bytes } if ok => {
                let location = self.absolute(panel::resolve(&dir, &self.home, dialog.text()));
                return self.write_file(location, bytes, false);
            }
            Purpose::RecoverEdit { edit, recovery } => match event {
                DialogEvent::Pressed(Button::Edit) => self.review_edit(edit),
                DialogEvent::Pressed(
                    Button::Upload | Button::RetryUpload | Button::ConnectAndUpload,
                ) => return self.connect_and_do(Again::SendBack(edit)),
                DialogEvent::Pressed(Button::SaveAs) => self.ask_save_edit(edit, recovery),
                DialogEvent::Pressed(Button::ShowInTab(_)) => {
                    let listing = self.show_edit_copy(edit.origin, &edit.copy);
                    self.after_recovery(&edit, false);
                    let mut effects = self.keep_edit(edit.copy);
                    effects.extend(listing);
                    return effects;
                }
                _ => {
                    self.after_recovery(&edit, false);
                    return self.keep_edit(edit.copy);
                }
            },
            Purpose::SaveEdit {
                dir,
                edit,
                recovery,
            } => {
                if ok {
                    let target = panel::resolve(&dir, &self.home, dialog.text());
                    return self.send_back(edit, Some((target, recovery)));
                }
                self.recover_edit(edit, recovery, None);
            }
            Purpose::GoToDir { panel } if ok => return self.cd(panel, dialog.text()),
            Purpose::Retarget { panel, link } if ok => {
                return self.retarget(panel, link, dialog.text().as_bytes().to_vec());
            }
            Purpose::Workspace(question) => {
                return self.workspace_dialog_closed(dialog.text(), question, event);
            }
            Purpose::Reconnect { host, reason } => {
                return self.reconnect_closed(&host, &reason, event);
            }
            Purpose::Silent(silence) => return self.silent_closed(&silence, event),
            Purpose::ListFailed { panel, failure } => {
                return self.list_failed_closed(panel, failure, event);
            }
            Purpose::NotConnected { panel } => return self.not_connected_closed(panel, event),
            Purpose::Quit { copies } => {
                if matches!(event, DialogEvent::Pressed(Button::ShowInTab(_))) {
                    // The first tab changes which panel is active.
                    let origin = self.shown(self.active);
                    return copies
                        .into_iter()
                        .flatten()
                        .flat_map(|path| self.show_edit_copy(origin, &path))
                        .collect();
                }
                self.quit = yes;
            }
            Purpose::Abort { job } if yes => return self.abort_job(job),
            Purpose::Disconnect { host, held } => return self.disconnect_closed(&host, held, yes),
            Purpose::EditAnyway {
                origin,
                dir,
                name,
                line,
                real,
            } if edit => return self.edit_file(origin, dir, &name, line, real),
            Purpose::EditAnyway { .. }
            | Purpose::Abort { .. }
            | Purpose::EditHost { .. }
            | Purpose::GoToDir { .. }
            | Purpose::Retarget { .. }
            | Purpose::Attributes(_)
            | Purpose::Checksum { .. }
            | Purpose::SaveFile { .. }
            | Purpose::Pattern { .. }
            | Purpose::Mkdir { .. }
            | Purpose::Delete { .. }
            | Purpose::Transfer { .. }
            | Purpose::Info
            | Purpose::InfoOver => {}
            Purpose::Problem { way } => return self.problem_closed(way, event),
            Purpose::DiffFailed(id) => return self.close_diff(id),
            Purpose::DiffCopy { id, hosts } => {
                let copy = event == DialogEvent::Pressed(Button::Copy);
                return self.diff_copy_answered(id, hosts, copy, dialog.checked(0));
            }
        }
        Vec::new()
    }

    /// Shows `message` after any visible dialog, ahead of those covered by the log.
    pub(super) fn show_error(&mut self, message: &str) {
        self.queue_over_log(Open {
            dialog: Dialog::error(message),
            purpose: Purpose::Info,
        });
    }

    /// Shows `message` in an error dialog over the dialog in front, which stays open, and in
    /// sight, under it.
    pub(super) fn show_error_over(&mut self, message: &str) {
        self.dialogs.push_front(Open {
            dialog: Dialog::error(message),
            purpose: Purpose::InfoOver,
        });
    }

    /// Shows `problem` after any visible dialogs, ahead of those covered by the log.
    pub(super) fn show_problem(&mut self, problem: &Problem) {
        self.queue_over_log(Open {
            dialog: Dialog::problem(problem),
            purpose: Purpose::Info,
        });
    }

    /// Says that the log of this run cannot be written, as `error` at `path` failed.
    pub(crate) fn cannot_log(&mut self, path: &Path, error: &io::Error) {
        let problem = Problem::new(fl!("log-open-error"), describe::reason(error).sanitized())
            .at(home_text(path, &self.home));
        self.show_problem(&problem);
    }

    /// Shows `problem` with `way` as the default and Cancel last (ADR 0063). Connecting can
    /// start a destructive operation without a second prompt.
    pub(super) fn show_problem_way(&mut self, problem: &Problem, way: Way) {
        let first = match &way {
            Way::Again(again) if self.host_away(again).is_some() => match again {
                Again::Delete { .. } => Button::ConnectAndDelete,
                Again::RunIn { .. } => Button::ConnectAndRun,
                _ => Button::ConnectAndRetry,
            },
            Way::Again(_) => Button::Retry,
            Way::Change(Change::Transfer { .. }) => Button::ChangeDestination,
            Way::Change(Change::Rename { .. } | Change::Mkdir { .. }) => Button::ChangeName,
        };
        // A preview can outlive its question while the log still covers earlier dialogs.
        let above = matches!(
            way,
            Way::Again(
                Again::Read { .. }
                    | Again::Diff { .. }
                    | Again::EditFile { .. }
                    | Again::Edit(_)
                    | Again::RunIn { .. }
                    | Again::Run(_)
            )
        );
        let open = Open {
            dialog: Dialog::failure(problem, vec![first, Button::Cancel], 0),
            purpose: Purpose::Problem { way },
        };
        if above {
            self.queue_over_log(open);
        } else {
            self.dialogs.push_back(open);
        }
    }

    /// Offers to connect and do `again` when the host of `location` is offline.
    pub(super) fn show_not_connected(&mut self, head: String, location: &Location, again: Again) {
        let problem =
            Problem::new(head, fl!("error-connection-closed")).at(place_text(location, &self.home));
        self.show_problem_way(&problem, Way::Again(again));
    }

    /// A host that `again` needs and that is not connected.
    fn host_away(&self, again: &Again) -> Option<String> {
        again
            .hosts()
            .into_iter()
            .find(|host| !matches!(self.hosts.get(*host), Some(Host::Connected { .. })))
            .map(str::to_owned)
    }

    /// Whether `host` is connected, or on its way.
    fn reachable(&self, host: &str) -> bool {
        matches!(
            self.hosts.get(host),
            Some(Host::Connected { .. } | Host::Connecting { .. })
        )
    }

    /// Connects to `host` unless it is connected or on its way; a host that waits for an
    /// answer to whether to try again tries again.
    fn connect_to(&mut self, host: &str) -> Vec<Effect> {
        if self.reachable(host) {
            return Vec::new();
        }
        self.hosts.remove(host);
        let effects = self.connect(host);
        self.sync_connected();
        effects
    }

    /// Does `again` once the hosts it needs are connected: at once if they are, else after
    /// connecting to them.
    fn connect_and_do(&mut self, again: Again) -> Vec<Effect> {
        let away: Vec<String> = again
            .hosts()
            .into_iter()
            .filter(|host| !matches!(self.hosts.get(*host), Some(Host::Connected { .. })))
            .map(str::to_owned)
            .collect();
        if away.is_empty() {
            return self.again(again);
        }
        if matches!(
            again,
            Again::Read { .. } | Again::Diff { .. } | Again::SendBack(_)
        ) {
            for panel in self.panels_mut() {
                if panel
                    .not_connected()
                    .is_some_and(|host| away.iter().any(|name| name == host))
                {
                    panel.handle(Action::Reload);
                }
            }
        }
        self.pending.push(again);
        away.iter().flat_map(|host| self.connect_to(host)).collect()
    }

    /// Does what waited for `host`, and for no other host that is not connected yet.
    pub(super) fn do_pending(&mut self, host: &str) -> Vec<Effect> {
        let (ready, waiting): (Vec<Again>, Vec<Again>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|again| again.hosts().contains(&host) && self.host_away(again).is_none());
        self.pending = waiting;
        ready
            .into_iter()
            .flat_map(|again| self.again(again))
            .collect()
    }

    /// Forgets what waited for `host`, which will not connect.
    pub(super) fn forget_pending(&mut self, host: &str) -> Vec<Effect> {
        let mut effects = Vec::new();
        for again in std::mem::take(&mut self.pending) {
            if again.hosts().contains(&host) {
                effects.extend(self.cancel_again(again));
            } else {
                self.pending.push(again);
            }
        }
        effects
    }

    fn cancel_again(&mut self, again: Again) -> Vec<Effect> {
        match again {
            Again::Edit(editing) => self.finish_edit(editing, None),
            Again::SendBack(edit) => {
                self.lost_edit(edit);
                Vec::new()
            }
            Again::Read { id, .. } => self.answer_read(id, false),
            Again::Diff { id, .. } => self.close_diff(id),
            _ => Vec::new(),
        }
    }

    /// Follows the offered `way` out of an error. Cancel ends an edit or gives up what the
    /// viewer waited for.
    fn problem_closed(&mut self, way: Way, event: DialogEvent) -> Vec<Effect> {
        match (way, event) {
            (Way::Again(again), DialogEvent::Pressed(Button::Retry)) => self.again(again),
            (
                Way::Again(again),
                DialogEvent::Pressed(
                    Button::ConnectAndRetry | Button::ConnectAndDelete | Button::ConnectAndRun,
                ),
            ) => self.connect_and_do(again),
            (
                Way::Change(change),
                DialogEvent::Pressed(Button::ChangeName | Button::ChangeDestination),
            ) => {
                self.change(change);
                Vec::new()
            }
            (Way::Again(again), _) => self.cancel_again(again),
            _ => Vec::new(),
        }
    }

    /// Does `again` again.
    fn again(&mut self, again: Again) -> Vec<Effect> {
        match again {
            Again::Delete { dir, names } => self.start_delete(dir, &names),
            Again::Transfer {
                kind,
                dir,
                names,
                target,
                typed,
            } => self.start_transfer(kind, dir, &names, target, typed),
            Again::Checksum {
                dir,
                groups,
                algorithm,
                expected,
                compare,
            } => self.hash(dir, groups, (algorithm, expected), compare),
            Again::EditFile {
                origin,
                dir,
                name,
                line,
            } => self.ask_edit(origin, dir, &name, line),
            Again::RunIn {
                dir,
                command,
                prompt,
            } => self.run_in(&dir, command, prompt),
            Again::CreateDir { panel, location } => self.create_dir(panel, location),
            Again::Rename { panel, from, to } => self.rename_entry(panel, from, to, false),
            Again::Retarget { panel, link, text } => self.retarget(panel, link, text),
            Again::Follow { panel, link } => self.follow(panel, link),
            Again::Write { location, bytes } => self.write_file(location, bytes, false),
            Again::Read { id, .. } => self.answer_read(id, true),
            Again::Diff { id, .. } => self.diff_on(id),
            Again::Edit(editing) => {
                self.open_editor(editing);
                Vec::new()
            }
            Again::SendBack(edit) => self.send_back(edit, None),
            Again::Run(run) => {
                self.handovers.push_back(Handover::Run(run));
                Vec::new()
            }
            Again::SaveConfig { old, new } => vec![Effect::SaveConfig {
                old,
                new,
                config: Box::new(self.config.clone()),
            }],
            Again::SaveHost { name, host } => vec![Effect::SaveHost { name, host }],
            Again::Workspaces(change) => vec![Effect::Workspaces(change)],
            Again::History(change) => vec![Effect::History(change)],
        }
    }

    /// Opens the dialog of `change` again, with what was typed in it.
    fn change(&mut self, change: Change) {
        match change {
            Change::Rename { panel, from, text } => {
                if self.shown(panel.side) != panel {
                    return;
                }
                self.active = panel.side;
                self.panel_mut(panel.side).rename_again(&from, &text);
            }
            Change::Transfer {
                kind,
                panel,
                dir,
                names,
                sources,
                text,
            } => {
                let field = (text.clone(), text.graphemes(true).count());
                self.open_transfer_in((panel, dir), kind, &sources, names, field, None);
            }
            Change::Mkdir { panel, text } => self.ask_mkdir_in(panel, &text),
        }
    }
}

/// What a job does after a failure, `dialog`, closed by `event`: about this one by the button
/// pressed, about the later ones by its combo box, if it has one.
fn resolution_of(event: DialogEvent, dialog: &Dialog) -> Resolution {
    const LATER: [Later; 3] = [Later::Ask, Later::SkipAll, Later::SkipSame];
    let this = match event {
        DialogEvent::Pressed(Button::Skip) => Decision::Skip,
        DialogEvent::Pressed(Button::Retry) => Decision::Retry,
        _ => Decision::Abort,
    };
    Resolution {
        this,
        rest: LATER.get(dialog.chosen(0)).copied().unwrap_or(Later::Ask),
    }
}

/// Saves what the dialog of F4 on the host `name` holds, if it changed anything.
fn save_host(name: String, old: Option<&HostConfig>, dialog: &Dialog) -> Vec<Effect> {
    let text = |index: usize| {
        let text = dialog.text_of(index).trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    let host = HostConfig::Sftp(SftpHost {
        start_dir: text(HOST_START_DIR),
        other_dir: text(HOST_OTHER_DIR),
        remember_dir: dialog.checked(0),
        // OK checked it.
        run: text(HOST_RUN).and_then(|run| run_of(&run).ok()),
    });
    let unchanged = match old {
        Some(old) => *old == host,
        None => host.is_default(),
    };
    if unchanged {
        return Vec::new();
    }
    let host = (!host.is_default()).then_some(host);
    vec![Effect::SaveHost { name, host }]
}
