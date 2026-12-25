//! Drawing the screen.

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use jiff::tz::TimeZone;
use noc_config::{MenuBar, TabBar};
use ratatui::Frame;
use ratatui::buffer::{Buffer, Cell, CellWidth as _};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::i18n::fl;
use crate::tui::cells::{self, Align};
use crate::tui::edit::Editor;
use crate::tui::find::FindWindow;
use crate::tui::glyphs::{self};
use crate::tui::jump::JumpMenu;
use crate::tui::keymap::{Action, Context, Mode};
use crate::tui::menu::LocationMenu;
use crate::tui::panel::{HostState, Panel, View};
use crate::tui::pop_up_list::PAD;
use crate::tui::progress::Awaits;
use crate::tui::pulldown::{self};
use crate::tui::reading::Reading;
use crate::tui::spinner::{self, Spin, Wait};
use crate::tui::tabs::{self, Bar, Tabs};
use crate::tui::theme::Theme;
use crate::tui::which_key;
use crate::tui::window::{self, Colors};
use crate::tui::zoom::{self, Grows, Stage};

use super::{
    App, Completes, Completing, Host, Job, JobKind, Message, Purpose, SHOWCMD_WIDTH, Side, Sight,
    Spots, Whole, fkey_label, waits_for,
};

impl App {
    /// When the screen needs drawing again, after the frame drawn at `drawn`, for what changes
    /// as time passes: a spinner that is due to show, or that turns; a host that connects in the
    /// location menu; the second that the time of a working job shows, with its speed and time
    /// left, in its window or in the list of jobs; what changed in a panel, as it fades or goes.
    pub(crate) fn spin_due(&self, drawn: Instant) -> Option<Instant> {
        let turns = self.config.animations.spinners;
        let mut due: Option<Instant> = None;
        let mut at = |time: Instant| due = Some(due.map_or(time, |due| due.min(time)));
        // The shine over the sizes of volumes still to come stops once they are given up for.
        let sizes = self.menu.as_ref().and_then(|menu| menu.sizes_wait(drawn));
        // And the one over the address of the host under the cursor, until ssh -G tells it.
        let told = |host: &str| {
            self.ssh_g.addresses.contains_key(host) || self.ssh_g.unresolved.contains(host)
        };
        let address = (self.menu.as_ref()).and_then(|menu| menu.address_wait(&told));
        for wait in self.waits().into_iter().chain(sizes).chain(address) {
            match wait.shows() {
                Some(shows) if shows > drawn => at(shows),
                Some(_) if turns => at(wait.moves_after(drawn)),
                _ => {}
            }
        }
        if let Some(gives_up) = self.menu.as_ref().and_then(|menu| menu.gives_up(drawn)) {
            at(gives_up);
        }
        let connecting = self
            .hosts
            .values()
            .any(|host| matches!(host, Host::Connecting { .. }));
        // The dots of a host that connects turn in the location menu and in the titles of panels.
        if turns && connecting && self.viewing.is_none() {
            at(drawn + spinner::DOTS_FRAME);
        }
        if self.viewing.is_none() {
            let fades = self.config.animations.changes;
            for side in [Side::Left, Side::Right] {
                if let Some(due) = self.panel(side).changes_due(drawn, fades) {
                    at(due);
                }
            }
        }
        let ticks = self
            .jobs
            .iter()
            .filter(|job| match self.sight(job) {
                Sight::Window => true,
                Sight::Row => job.view.moves_data(),
                Sight::Corner => false,
            })
            .filter_map(|job| job.view.next_tick(drawn));
        for tick in ticks {
            at(tick);
        }
        let finished = self
            .viewing
            .as_ref()
            .and_then(|viewing| viewing.finished.as_ref());
        if let Some(goes) = finished.and_then(Reading::goes) {
            at(goes);
        }
        due
    }

    /// The state of every host whose state is not the default, which the others get.
    fn host_states(&self) -> HashMap<String, HostState> {
        let known = &self.ssh_g;
        (self.hosts.keys())
            .chain(self.failed.keys())
            .chain(known.addresses.keys())
            .chain(self.host_settings.hosts.keys())
            .chain(self.last_dirs.keys())
            .chain(&known.resolving)
            .chain(&known.unresolved)
            .map(|host| (host.clone(), self.host_state(host)))
            .collect()
    }

    /// What waits on screen, each with a spinner.
    fn waits(&self) -> Vec<&Wait> {
        let dialog = self.dialog_in_front().and_then(|open| open.dialog.wait());
        let completion = (self.completion.as_ref())
            .filter(|completing| completing.waits())
            .filter(|completing| match completing.target {
                Completes::Field => self.dialog_in_front().is_some(),
                Completes::CommandLine => self.command_in_front().is_some(),
            })
            .map(|completing| &completing.wait);
        if let Some(viewing) = &self.viewing {
            return viewing
                .title_wait()
                .into_iter()
                .chain(viewing.reading.as_ref().and_then(Reading::wait))
                .chain(self.in_front().and_then(|job| job.view.shining()))
                .chain(dialog)
                .chain(completion)
                .collect();
        }
        let panels = [Side::Left, Side::Right].map(|side| {
            let panel = self.panel(side);
            panel.wait().filter(|_| !self.stalls(panel))
        });
        panels
            .into_iter()
            .flatten()
            .chain(self.menu.as_ref().and_then(LocationMenu::wait))
            .chain(self.jump.as_ref().and_then(JumpMenu::wait))
            .chain(self.find.as_ref().and_then(FindWindow::wait))
            .chain(self.in_front().and_then(|job| job.view.shining()))
            .chain(dialog)
            .chain(completion)
            .collect()
    }

    /// Whether `panel` waits to read a directory on a host that does not answer, whose dialog
    /// asks what to do: a question, not a wait, so nothing turns until the answer.
    fn stalls(&self, panel: &Panel) -> bool {
        self.hosts
            .iter()
            .any(|(host, state)| matches!(state, Host::Stalled { .. }) && waits_for(panel, host))
    }

    /// Two panels side by side above the F-key bar; the menu bar of F9 above them with
    /// `ui.menu_bar`, else over their top line while a menu is open. Dates are as of `now`;
    /// windows that open or close grow or shrink as of `at`, with `animations.windows`, and
    /// spinners turn.
    pub(crate) fn render(&mut self, frame: &mut Frame<'_>, at: Instant, tz: &TimeZone) {
        self.spots = Spots::default();
        let always = self.config.ui.menu_bar == MenuBar::Always;
        let screen = frame.area();
        let mut stage = std::mem::take(&mut self.frames.stage);
        let scene = (screen, self.viewing.is_some());
        let on = (self.config.animations.windows, self.frames.for_time);
        stage.begin(on, scene, &self.theme, at);
        let line = self.line_space(screen);
        let prompt = self.command_prompt(screen.width);
        let prompt_text = cells::text_of(&prompt);
        let [menu_bar, panels, mut command_line, key_bar] = Layout::vertical([
            Constraint::Length(u16::from(always)),
            Constraint::Fill(1),
            Constraint::Length(self.line_height(&prompt_text, line)),
            Constraint::Length(1),
        ])
        .areas(screen);
        let menu_bar = Rect {
            height: 1.min(frame.area().height),
            ..menu_bar
        };
        let [(left_bar, left), (right_bar, right)] = self.panel_areas(panels);
        self.sync_connected();
        self.sync_quiet();
        let active = self.active;
        let states = self.host_states();
        let hosts = |host: &str| states.get(host).cloned().unwrap_or_default();
        let formats = noc_locale::current();
        let spin = self.spin(at);
        let view = View {
            hosts: &hosts,
            unwatched: &self.unwatched,
            decor: self.decor,
            theme: &self.theme,
            spin,
            tz,
            formats: &formats,
            whole: self.whole == Whole::Shown,
            fades: self.config.animations.changes,
            identity: self.machine.identity.as_ref(),
        };
        let root_theme = self.theme.for_root();
        let root_view = View {
            theme: &root_theme,
            ..view
        };
        let roots = [Side::Left, Side::Right].map(|side| self.root_at(self.panel(side).location()));
        if let Some(viewing) = &mut self.viewing {
            // Shrinking the page can hide its longest line and reset the horizontal scroll.
            let mut area = panels;
            area.height += command_line.height.saturating_sub(1);
            viewing.render(frame, area, (&self.theme, self.decor), &spin);
            if command_line.height > 1 {
                frame.render_widget(Clear, command_line);
            }
        } else {
            let sides = [
                (Side::Left, &mut self.left, left_bar, left),
                (Side::Right, &mut self.right, right_bar, right),
            ];
            for ((side, tabs, line, area), root) in sides.into_iter().zip(roots) {
                let focused = active == side;
                let view = if root { &root_view } else { &view };
                let whole = line.map_or(area, |line| line.union(area));
                let shown = (focused, view, self.home.as_path());
                let spots = self.frames.side(frame, (side, tabs), (line, area), shown);
                self.spots.sides.push((side, whole));
                let tabs = spots.into_iter().map(|(index, spot)| (side, index, spot));
                self.spots.tabs.extend(tabs);
            }
        }
        self.spots.fkeys = self.render_fkeys(frame, key_bar);
        command_line.width = line.width;
        self.render_command_line(frame, command_line, &prompt);
        if always {
            self.spots.menu_bar = pulldown::render_idle(frame, menu_bar, &self.theme);
        }
        if !self.viewer_over() {
            self.render_pulldown(frame, menu_bar, &mut stage);
        }
        if self.viewing.is_none() {
            // On the menu bar, or on the top line of the panels without it.
            self.spots.jobs = self.render_jobs(frame, menu_bar);
            self.render_menus(frame, panels, (&hosts, &spin), &mut stage);
        }
        self.render_windows(frame, panels, &spin, &mut stage);
        self.render_command_choices(frame, command_line, &prompt_text, &spin);
        if let Some(window) = &mut self.key_hints {
            stage.show(
                frame,
                (zoom::Window::KeyHints, Grows::FromMiddle),
                |frame| {
                    window.render(frame, panels, &self.theme);
                },
            );
        }
        stage.end(frame);
        self.frames.stage = stage;
        self.frames.for_time = false;
        if let Some(hints) = &self.hints {
            which_key::render(frame, panels, hints, &self.theme);
        }
    }

    /// Where the last render leaves the cursor if it hides it: after the mode, where macOS then
    /// shows the indicator of the input source.
    pub(crate) fn park(&self) -> Position {
        self.park
    }

    /// The spinners as of `at`, counted from the first frame drawn.
    fn spin(&self, at: Instant) -> Spin {
        Spin::new(
            at,
            self.epoch.since(at),
            self.config.animations.spinners,
            self.theme.glyphs.dots,
        )
    }

    /// The windows of a panel, centered over `panels` as every window is: the location menu,
    /// the tab menu, and the zoxide window, which is the active panel's; they grow and shrink
    /// on `stage`.
    fn render_menus(
        &mut self,
        frame: &mut Frame<'_>,
        panels: Rect,
        (hosts, spin): (&dyn Fn(&str) -> HostState, &Spin),
        stage: &mut Stage,
    ) {
        let (theme, decor) = (&self.theme, self.decor);
        if let Some(menu) = &mut self.menu {
            let side = menu.side();
            stage.show(
                frame,
                (zoom::Window::Menu(side), Grows::FromMiddle),
                |frame| {
                    menu.render(frame, panels, theme, decor, hosts, spin);
                },
            );
        }
        if let Some(menu) = &mut self.tab_menu {
            let side = menu.side();
            stage.show(
                frame,
                (zoom::Window::TabMenu(side), Grows::FromMiddle),
                |frame| {
                    menu.render(frame, panels, theme);
                },
            );
        }
        if let Some(jump) = &mut self.jump {
            let side = self.active;
            stage.show(
                frame,
                (zoom::Window::Jump(side), Grows::FromMiddle),
                |frame| {
                    jump.render(frame, panels, theme, spin);
                },
            );
        }
    }

    /// The pull-down menu of F9, if it is open: its bar at `menu_bar`, its menu below, which
    /// drops from it on `stage`.
    fn render_pulldown(&self, frame: &mut Frame<'_>, menu_bar: Rect, stage: &mut Stage) {
        if let Some(pulldown) = &self.pulldown {
            let screen = Rect {
                height: frame.area().height.saturating_sub(1),
                ..frame.area()
            };
            stage.show(frame, (zoom::Window::PullDown, Grows::Down), |frame| {
                pulldown.render(frame, (menu_bar, screen), &self.theme, &|command| {
                    self.command_status(command)
                });
            });
        }
    }

    /// The windows centered over `panels`, those in front last: the workspaces, the
    /// Configuration dialog, the help, the jobs, the checksums, the command history, and the
    /// dialogs, those for one panel too; they grow and shrink on `stage`.
    fn render_windows(
        &mut self,
        frame: &mut Frame<'_>,
        panels: Rect,
        spin: &Spin,
        stage: &mut Stage,
    ) {
        if self.viewer_over() {
            if self.front_edit_index().is_some() {
                self.render_job(frame, panels, spin, stage);
            }
            self.render_dialogs(frame, panels, spin, stage);
            return;
        }
        let middle = |window| (window, Grows::FromMiddle);
        let theme = &self.theme;
        if let Some(window) = &mut self.workspaces_window {
            let last = self.workspace.as_deref();
            stage.show(frame, middle(zoom::Window::Workspaces), |frame| {
                window.render(frame, panels, theme, last);
            });
        }
        if let Some(window) = &mut self.find
            && self.viewing.is_none()
        {
            stage.show(frame, middle(zoom::Window::Find), |frame| {
                window.render(frame, panels, theme, spin);
            });
        }
        if let Some(configuration) = &mut self.configuration {
            stage.show(frame, middle(zoom::Window::Configuration), |frame| {
                configuration.render(frame, panels, theme);
            });
        }
        if let Some(help) = &mut self.help {
            stage.show(frame, middle(zoom::Window::Help), |frame| {
                help.render(frame, panels, theme);
            });
        }
        let rows = self.jobs_list.as_ref().map(|_| self.job_rows());
        if let (Some(list), Some(rows)) = (&mut self.jobs_list, rows) {
            stage.show(frame, middle(zoom::Window::JobsList), |frame| {
                list.render(frame, panels, theme, &rows);
            });
        }
        self.render_job(frame, panels, spin, stage);
        if let Some(results) = self.results.front_mut() {
            stage.show(frame, middle(zoom::Window::Results(results.id)), |frame| {
                results
                    .window
                    .render(frame, panels, (&self.theme, self.decor));
            });
        }
        self.render_dialogs(frame, panels, spin, stage);
    }

    fn render_job(&mut self, frame: &mut Frame<'_>, panels: Rect, spin: &Spin, stage: &mut Stage) {
        if let Some(index) = self.front_job_index() {
            let job = &mut self.jobs[index];
            let key = (zoom::Window::Job(job.id), Grows::FromMiddle);
            stage.show(frame, key, |frame| {
                job.view
                    .render(frame, panels, &self.theme, (spin.at(), spin));
            });
        }
    }

    /// The command history and the dialog in front, over the one it is about if it is an error
    /// about it, and the list of completions of its field.
    fn render_dialogs(
        &mut self,
        frame: &mut Frame<'_>,
        panels: Rect,
        spin: &Spin,
        stage: &mut Stage,
    ) {
        let middle = |window| (window, Grows::FromMiddle);
        let theme = &self.theme;
        if let Some(window) = &mut self.history_window {
            let formats = noc_locale::current();
            stage.show(frame, middle(zoom::Window::History), |frame| {
                window.render(frame, panels, theme, (&self.tz, &formats));
            });
        }
        if let Some(open) = self.dialog_in_front() {
            if matches!(open.purpose, Purpose::InfoOver)
                && let Some(under) = self.dialogs.get(1)
            {
                stage.show(
                    frame,
                    middle(zoom::Window::Dialog(under.dialog.id())),
                    |frame| under.dialog.render_under(frame, panels, theme),
                );
            }
            stage.show(
                frame,
                middle(zoom::Window::Dialog(open.dialog.id())),
                |frame| {
                    open.dialog.render_spun(frame, panels, theme, spin);
                },
            );
            if let Some(completing) = &self.completion
                && completing.target == Completes::Field
                && let Some(field) = open.dialog.field_area()
            {
                let colors = Colors::of(theme, open.dialog.tone());
                render_choices(frame, completing, (field, panels), (colors, theme), spin);
            }
            if let Purpose::DiffCopy { id, .. } = open.purpose
                && self.key_hints.is_none()
                && open.dialog.shows_default()
            {
                self.spots.diff_copy = Some(id);
            }
        }
    }

    /// The list of completions over the command line in `line`, after `prompt`, if it shows:
    /// its names start where the names completed start on the line.
    fn render_command_choices(
        &mut self,
        frame: &mut Frame<'_>,
        line: Rect,
        prompt: &str,
        spin: &Spin,
    ) {
        let Some(command_line) = self.command_in_front() else {
            return;
        };
        let Some(completing) = self
            .completion
            .as_ref()
            .filter(|completing| completing.target == Completes::CommandLine)
        else {
            return;
        };
        let index = completing.keep.graphemes(true).count();
        let column = command_line.column_of(prompt, line.width, index);
        let Some(choices) = &completing.choices else {
            return;
        };
        // On the screen, with room for the frame and the blank on both sides.
        let side = 1 + PAD;
        let width = choices.width().min(line.width.saturating_sub(2 * side));
        let x = line
            .x
            .saturating_add(column)
            .saturating_sub(choices.lead())
            .min(line.right().saturating_sub(width + side))
            .max(line.x + side);
        // The names start under the word, their icons and blanks around them.
        let field = Rect::new(x - PAD, line.y, width + 2 * PAD, 1);
        // Above the first row of the line.
        let screen = frame.area();
        let above = Rect::new(screen.x, screen.y, screen.width, field.bottom() - screen.y);
        let looks = (Colors::plain(&self.theme), &self.theme);
        render_choices(frame, completing, (field, above), looks, spin);
    }

    /// Where the panels go in `area`, left side first, each with the line of its tabs if
    /// `ui.tab_bar` puts them on one. Both sides keep their panels level: a line of tabs above
    /// one goes above the other too.
    fn panel_areas(&self, area: Rect) -> [(Option<Rect>, Rect); 2] {
        let [mut left, mut right] = Layout::horizontal([Constraint::Fill(1); 2]).areas(area);
        if self.swapped {
            std::mem::swap(&mut left, &mut right);
        }
        let lines =
            self.config.ui.tab_bar == TabBar::Line && (self.left.len() > 1 || self.right.len() > 1);
        [left, right].map(|area| {
            if !lines || area.height < 2 {
                return (None, area);
            }
            let line = Rect { height: 1, ..area };
            let below = Rect {
                y: area.y + 1,
                height: area.height - 1,
                ..area
            };
            (Some(line), below)
        })
    }

    /// What the corner shows of the jobs in the background: how many, how far they are
    /// together, in percent, and what the most pressing of those that wait for the user or a
    /// host waits for; nothing without any, or while the viewer covers the panels.
    pub(super) fn corner(&self) -> Option<Corner> {
        if self.viewing.is_some() {
            return None;
        }
        let behind: Vec<&Job> = self.jobs.iter().filter(|job| job.background).collect();
        if behind.is_empty() {
            return None;
        }
        let unknown = behind.iter().any(|job| {
            matches!(
                job.kind,
                JobKind::Attributes {
                    recursive: true,
                    ..
                }
            )
        });
        let tenths = (!unknown).then(|| {
            let ratio = behind.iter().map(|job| job.view.ratio()).sum::<f64>();
            #[expect(clippy::cast_precision_loss, reason = "a few jobs")]
            window::tenths(ratio / behind.len() as f64)
        });
        let now = Instant::now();
        let waits: Vec<Awaits> = behind
            .iter()
            .filter_map(|job| job.view.awaits(now))
            .collect();
        let awaits = waits.iter().min().map(|&most| {
            let count = waits.iter().filter(|&&awaits| awaits == most).count();
            (most, count)
        });
        Some(Corner {
            count: behind.len(),
            tenths,
            awaits,
        })
    }

    /// The jobs in the background at the top right of `area`, where Far has its clock: how
    /// many, and how far they are together; and how many wait for the user or a host, and for
    /// what, in bold and the colors of warnings. Returns where it drew them.
    fn render_jobs(&self, frame: &mut Frame<'_>, area: Rect) -> Option<Rect> {
        let corner = self.corner()?;
        let running = match corner.tenths {
            Some(tenths) => fl!(
                "jobs-running",
                count = corner.count,
                percent = window::in_percent(tenths)
            ),
            None => fl!("jobs-count", count = corner.count),
        };
        let (text, styles) = match corner.awaits {
            None => {
                let styles = (self.theme.panel_title_active, self.theme.truncated_cursor);
                (running, styles)
            }
            Some((awaits, count)) => {
                let awaits = fl!("jobs-awaits", state = awaits.key(), count = count);
                let text = fl!("jobs-running-awaits", running = running, awaits = awaits);
                let styles = (
                    self.theme.warning_title.bold(),
                    self.theme.truncated_warning,
                );
                (text, styles)
            }
        };
        let text = format!(" {text} ");
        // Inside the corner of the right panel's frame.
        let room = usize::from(area.width.saturating_sub(2));
        let width = cells::width(&text).min(room);
        let text = cells::fit(&text, width, Align::Left, styles, self.theme.glyphs.marks);
        let width = u16::try_from(width).unwrap_or(0);
        let x = area.right().saturating_sub(width + 1);
        let row = Rect::new(x, area.y, width, 1.min(area.height));
        frame.render_widget(Line::from(text), row);
        Some(row)
    }

    /// Leave room for Alt when wrapping the command and placing completions. The prompt stays put.
    fn line_space(&self, mut screen: Rect) -> Rect {
        if let Some(alt) = &self.alt {
            let width = u16::try_from(cells::width(alt) + 1).unwrap_or(u16::MAX);
            screen.width = screen.width.saturating_sub(width);
        }
        screen
    }

    /// The rows above the F-key bar on `screen`, as vim's command line: the command line's,
    /// after `prompt`, while it has the keys; else the line of the mode and of the command
    /// typed.
    fn line_height(&self, prompt: &str, screen: Rect) -> u16 {
        self.command_in_front()
            .map_or(1, |line| line.height(prompt, screen.width, screen.height))
    }

    /// The command line in `area`, after `prompt`, or quick search, while it has the keys, as
    /// vim's command line and search; else the mode and what the pending command has typed, on
    /// the line it takes.
    fn render_command_line(&mut self, frame: &mut Frame<'_>, area: Rect, prompt: &[Span<'static>]) {
        let typing = self.command_in_front().is_some();
        let searching = self.context() == Context::QuickSearch;
        match &mut self.command_line {
            Some(line) if typing => {
                let bar = self.theme.glyphs.scroll_bar;
                line.render(frame, area, (prompt, Style::default()), bar);
            }
            _ if searching => {
                let panel = self.panel(self.active);
                self.spots.search = panel.render_search(frame, area, &self.theme);
            }
            _ => self.park = self.render_mode(frame, area),
        }
        if let Some(alt) = &self.alt
            && area.height > 0
        {
            let width = frame.area().right() - area.right();
            let slot = Rect::new(area.right(), area.bottom() - 1, width, 1);
            let label = Line::styled(alt.as_str(), Style::new().bold()).right_aligned();
            frame.render_widget(label, slot);
        }
    }

    /// The mode in capitals, as lualine shows it, then the window that has the keys, in `room`
    /// cells: the window goes first where they are too few, then the mode is cut. Returns how
    /// many cells they take whole. Every mode shows, so that the line always says where keys
    /// go: Normal mode too, which vim's `showmode` does not.
    fn mode_spans(&self, room: usize) -> (Vec<Span<'static>>, usize) {
        let once = self.focused_editor().is_some_and(Editor::once);
        let mode = match self.place() {
            (Mode::Insert, _) => fl!("mode-insert"),
            (Mode::Normal, _) if once => fl!("mode-insert-once"),
            (Mode::Visual, _) if once => fl!("mode-insert-visual"),
            (Mode::Visual, Context::Panel) if self.panel(self.active).visual_line() => {
                fl!("mode-visual-line")
            }
            (Mode::Visual, _) => fl!("mode-visual"),
            (Mode::Normal, _) => fl!("mode-normal"),
        };
        // While the command of Ctrl+x has the keys, as vim says that Insert mode comes back.
        let other =
            (self.returns).and_then(|_| self.keymap.short_key(Context::Panel, Action::OtherPanel));
        let mode = match other {
            Some(key) => fl!("mode-other", key = key, mode = mode),
            None => mode,
        };
        let bold = Style::new().bold();
        let mode_width = cells::width(&mode);
        let window = window_kind(self.place())
            .map(|kind| format!(" {} {kind}", glyphs::MODE_SEPARATOR))
            .filter(|window| mode_width + cells::width(window) <= room);
        if let Some(window) = window {
            let width = mode_width + cells::width(&window);
            return (vec![Span::styled(mode, bold), Span::raw(window)], width);
        }
        let styles = (bold, self.theme.truncated);
        let marks = self.theme.glyphs.marks;
        let spans = cells::fit(&mode, mode_width.min(room), Align::Left, styles, marks);
        (spans, mode_width)
    }

    /// The mode and the window that has the keys on the left of `area`, and on the right what
    /// the pending command has typed, as vim's `showcmd` shows it, then who is where. Returns
    /// the cell after the mode, or the message, as far as it shows.
    fn render_mode(&self, frame: &mut Frame<'_>, area: Rect) -> Position {
        if area.is_empty() {
            return area.as_position();
        }
        let editor = self.focused_editor();
        let mut typed = format!(
            "{}{}",
            self.pending_operator().unwrap_or_default(),
            self.showcmd
        );
        // With nothing typed, Visual mode shows how much it selects, as vim's `showcmd` does.
        if typed.is_empty() && self.mode() == Mode::Visual {
            let size = match editor {
                Some(editor) => editor.selection_size(),
                None => self.panel(self.active).visual_size(),
            };
            typed = size
                .and_then(|size| u64::try_from(size).ok())
                .map_or_default(|size| noc_locale::current().integer(size));
        }
        // As vim's, the last ten cells of what is typed.
        let typed: String = typed
            .chars()
            .rev()
            .take(SHOWCMD_WIDTH)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let width = usize::from(area.width);
        let typed = cells::sanitize(typed.as_bytes());
        let shown = cells::width(&typed).min(width);
        let room = width.saturating_sub(shown + 1);
        // A message takes the place of the mode, as on vim's command line.
        let marks = self.theme.glyphs.marks;
        let left_width = if let Some(message) = &self.message {
            let (message, style) = match message {
                Message::Warning(text) => (text, self.theme.message),
                Message::Info(text) => (text, Style::new()),
            };
            let styles = (style, self.theme.truncated);
            // Not padded, as the mode is not: `user@host` goes over the rest in its own style.
            let shown = cells::width(message).min(room);
            let message_line = cells::fit(message, shown, Align::Left, styles, marks);
            frame.render_widget(Line::from(message_line), area);
            cells::width(message)
        } else {
            let (mode_line, left_width) = self.mode_spans(room);
            frame.render_widget(Line::from(mode_line), area);
            left_width
        };
        // In the right corner, where vim has its ruler, while it fits after the mode or message;
        // what is typed then starts its cells left of it, as vim's, so that it stays in place.
        let who = self.mode_who();
        let who_width = cells::width(&cells::text_of(&who));
        let slot = shown.max(SHOWCMD_WIDTH);
        let x = if who_width > 0 && left_width + 1 + slot + 1 + who_width <= width {
            let x = area.right() - u16::try_from(who_width).unwrap_or(0);
            frame.render_widget(Line::from(who), Rect::new(x, area.y, area.right() - x, 1));
            x - 1 - u16::try_from(slot).unwrap_or(0)
        } else {
            area.right()
                .saturating_sub(u16::try_from(shown).unwrap_or(0))
        };
        let typed_area = Rect::new(x, area.y, u16::try_from(shown).unwrap_or(0), 1);
        frame.render_widget(Line::raw(typed), typed_area);
        let after = u16::try_from(left_width.min(room)).unwrap_or(0);
        Position::new(area.x + after, area.y)
    }

    /// What F1 … F10 do now, each with its label on the F-key bar; `None` for a key that does
    /// nothing.
    pub(super) fn fkey_actions(&self) -> [Option<(Action, String)>; 10] {
        let (mode, context) = self.place();
        self.keymap.fkeys(mode, context).map(|action| {
            let action = action.filter(|action| self.supports(*action))?;
            let label = match (context, action) {
                (Context::Dialog, Action::Cancel)
                    if self
                        .dialog_in_front()
                        .is_some_and(|open| matches!(open.purpose, Purpose::Silent(_))) =>
                {
                    Some(fl!("fkey-disconnect"))
                }
                (Context::Workspaces, Action::Move) => Some(fl!("fkey-rename")),
                (Context::Workspaces, Action::SaveWorkspace) => Some(fl!("fkey-new")),
                (Context::Workspaces, Action::ReplaceWorkspace) => Some(fl!("fkey-save")),
                _ => fkey_label(action, self.switched_on(action)),
            }?;
            Some((action, label))
        })
    }

    /// The F-key bar: ten equal slots, each the key number and the label of its action.
    /// Returns the slots.
    fn render_fkeys(&self, frame: &mut Frame<'_>, area: Rect) -> Vec<Rect> {
        let slots = Layout::horizontal([Constraint::Fill(1); 10]).split(area);
        let actions = self.fkey_actions();
        for (number, (slot, action)) in (1..).zip(slots.iter().zip(actions)) {
            let label = action.map_or_default(|(_, label)| label);
            let number = number.to_string();
            // The label's color fills its slot, as in mc.
            let room = usize::from(slot.width).saturating_sub(number.len());
            let styles = (self.theme.fkey_label, self.theme.truncated_bar);
            let mut line = Line::from(Span::styled(number, self.theme.fkey_number));
            let label = cells::fit(&label, room, Align::Left, styles, self.theme.glyphs.marks);
            line.spans.extend(label);
            frame.render_widget(line, *slot);
        }
        slots.to_vec()
    }
}

/// The list of completions of `completing`, if it has one, from `field` within `area`: once the
/// wait for its names shows, a skeleton in place of its rows (ADR 0150).
fn render_choices(
    frame: &mut Frame<'_>,
    completing: &Completing,
    place: (Rect, Rect),
    (colors, theme): (Colors, &Theme),
    spin: &Spin,
) {
    let Some(choices) = &completing.choices else {
        return;
    };
    let input = completing.input;
    if completing.waits() && spin.wait_dots(&completing.wait).is_some() {
        let shine = spin.shine(&completing.wait);
        choices.render_skeleton(frame, place, input, (colors, theme), shine);
    } else {
        choices.render(frame, place, input, colors, theme);
    }
}

/// What kind of window has the keys in `context` in `mode`, as the line of the mode names it
/// after the mode: the kind says which keys work there, so windows with the same keys share it
/// (ADR 0032). None in the panels, which the mode alone stands for, on the command line and in
/// quick search, which take the line and show themselves (ADR 0093), and in the contexts keys
/// never go to alone.
fn window_kind((mode, context): (Mode, Context)) -> Option<String> {
    let kind = match context {
        Context::Rename => fl!("window-rename"),
        Context::LocationMenu
        | Context::TabMenu
        | Context::Jump
        | Context::Workspaces
        | Context::CommandHistory
        | Context::KeyHints => fl!("window-list"),
        Context::PullDown => fl!("window-menu"),
        // Its keys are its own in Insert mode alone.
        Context::PathInput if mode == Mode::Insert => fl!("window-path-field"),
        Context::Completion => fl!("window-completion"),
        Context::Dialog
        | Context::DialogInput
        | Context::PathInput
        | Context::Find
        | Context::FindInput
        | Context::Checksums => fl!("window-dialog"),
        Context::ComboBox => fl!("window-combo-box"),
        Context::Help => fl!("window-help"),
        Context::Viewer => fl!("window-viewer"),
        Context::Panel
        | Context::QuickSearch
        | Context::CommandLine
        | Context::CommandCompletion
        | Context::Global
        | Context::List
        | Context::Input
        | Context::SearchInput
        | Context::UserScreen => return None,
    };
    Some(kind)
}

/// What frames keep from one to the next: the windows, and what each side drew, which a frame
/// for time alone puts back rather than draw the side again, as that takes most of the time of
/// a frame (ADR 0069).
#[derive(Debug, Default)]
pub(super) struct Frames {
    /// The windows of the last frame, and those growing or shrinking.
    pub(super) stage: Stage,
    /// The next frame is drawn for time alone: nothing but time went by since the last one.
    pub(super) for_time: bool,
    /// What each side drew on the last frame, left first.
    kept: [Option<Kept>; 2],
}

impl Frames {
    /// Draws the tab that shows of `tabs` as [`render_side`] does, or, on a frame for time
    /// alone, puts back what it drew on the last frame if its panel does not move with time.
    /// Returns where each tab shown is, by its index.
    fn side(
        &mut self,
        frame: &mut Frame<'_>,
        (side, tabs): (Side, &mut Tabs),
        (line, area): (Option<Rect>, Rect),
        (focused, view, home): (bool, &View<'_>, &Path),
    ) -> Vec<(usize, Rect)> {
        let whole = line.map_or(area, |line| line.union(area));
        let kept = &mut self.kept[usize::from(side == Side::Right)];
        let still = self.for_time && !tabs.active().panel.moves(view);
        if let Some(kept) = kept.as_ref().filter(|kept| still && kept.area == whole) {
            return kept.put_back(frame.buffer_mut());
        }
        let spots = render_side(frame, tabs, (line, area), focused, view, home);
        let panel = &tabs.active().panel;
        let rows = panel.list_area();
        if panel.needs_previous_rows(&view.spin)
            && let Some(previous) = kept.as_ref()
        {
            previous.put_rows(frame.buffer_mut(), rows);
            return spots;
        }
        *kept = Some(Kept::new(frame.buffer_mut(), whole, rows, spots.clone()));
        spots
    }
}

/// What a side drew on a frame.
#[derive(Debug)]
struct Kept {
    /// Where it drew: its panel, and its line of tabs if it has one.
    area: Rect,
    rows: Rect,
    /// The cells of `area`, row by row.
    cells: Vec<Cell>,
    /// Where each tab shown is, by its index.
    spots: Vec<(usize, Rect)>,
}

impl Kept {
    /// What `buffer` holds in `area`, with the tabs at `spots`.
    fn new(buffer: &Buffer, area: Rect, rows: Rect, spots: Vec<(usize, Rect)>) -> Self {
        let area = area.intersection(buffer.area);
        let cells = area
            .rows()
            .flat_map(|row| {
                let start = buffer.index_of(row.x, row.y);
                &buffer.content[start..start + usize::from(row.width)]
            })
            .cloned()
            .collect();
        Self {
            area,
            rows,
            cells,
            spots,
        }
    }

    /// Keep only the rows, never the old tabs or their mouse targets. A tab bar may have
    /// appeared or gone, moving the first row.
    fn put_rows(&self, buffer: &mut Buffer, rows: Rect) {
        if rows.is_empty() || self.rows.is_empty() {
            return;
        }
        let width = usize::from(rows.width.min(self.rows.width));
        for (old, new) in self.rows.rows().zip(rows.rows()) {
            let from = usize::from(old.y - self.area.y) * usize::from(self.area.width)
                + usize::from(old.x - self.area.x);
            let to = buffer.index_of(new.x, new.y);
            let cells = &self.cells[from..from + width];
            // A grapheme can span more than two cells, with blanks after its first cell.
            let len = if rows.width < self.rows.width {
                cells
                    .iter()
                    .enumerate()
                    .position(|(x, cell)| x + usize::from(cell.cell_width()) > width)
                    .unwrap_or(width)
            } else {
                width
            };
            buffer.content[to..to + len].clone_from_slice(&cells[..len]);
        }
    }

    /// Puts the cells back in `buffer`; where the tabs are.
    fn put_back(&self, buffer: &mut Buffer) -> Vec<(usize, Rect)> {
        let width = usize::from(self.area.width);
        for (row, cells) in self.area.rows().zip(self.cells.chunks(width.max(1))) {
            let start = buffer.index_of(row.x, row.y);
            buffer.content[start..start + width].clone_from_slice(cells);
        }
        self.spots.clone()
    }
}

/// Draws the tab that shows of `tabs` in `area`, and its tabs on `line` if there is one, its
/// frame joined to it, else in its frame if it has more than one; `focused` if the side has the keys.
/// Returns where each tab shown is, by its index.
fn render_side(
    frame: &mut Frame<'_>,
    tabs: &mut Tabs,
    (line, area): (Option<Rect>, Rect),
    focused: bool,
    view: &View<'_>,
    home: &Path,
) -> Vec<(usize, Rect)> {
    tabs.active_mut().panel.render(frame, area, focused, view);
    let names = tabs.names(home, line.is_none());
    let bar = Bar {
        names: &names,
        active: tabs.index(),
        focused,
        theme: view.theme,
    };
    match line {
        Some(line) => {
            let spots = bar.render_line(frame, line);
            tabs::join_frame(frame, area, view.theme);
            spots
        }
        None if tabs.len() > 1 => {
            let spots = bar.render_frame(frame, area);
            tabs.active().panel.join_columns(frame, area, view.theme);
            spots
        }
        None => Vec::new(),
    }
}

/// What the corner shows of the jobs in the background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Corner {
    count: usize,
    /// How far they are together, in tenths of a percent.
    tenths: Option<u32>,
    /// What the most pressing of those that wait for the user or a host waits for, and how
    /// many wait for it.
    awaits: Option<(Awaits, usize)>,
}
