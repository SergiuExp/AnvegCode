//! The Toolbar Commands tab: add, edit, reorder, hide and delete the
//! project's toolbar commands. Changes are saved as you go (text fields on
//! Enter or when they lose focus).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anveg_core::claude_env;
use anveg_core::command_icons::{self, ICONS, NO_ICON};
use anveg_core::config::ProjectCommand;
use anveg_core::shell_command::{self, Completions, Found, Index};
use gpui_kit::base::input::{Enter, Escape, IndentInline, MoveDown, MoveUp};
use gpui_cn::prelude::*;
use gpui_cn::{Input, InputEvent, InputState, Popover, Switch};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, div,
    px,
};
use uuid::Uuid;

use crate::model::{ModelEvent, model};
use crate::project_commands;
use crate::ui::Colors;
use crate::workspace::{ButtonStyle, Prompt, WorkspaceEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Command,
    Shortcut,
}

struct Row {
    id: String,
    name: Entity<InputState>,
    command: Entity<InputState>,
    shortcut: Entity<InputState>,
    error: Option<SharedString>,
    /// A save waiting for typing to stop, per field.
    saves: [Option<Task<()>>; 3],
    /// What each program of the command is (for the line under it), for
    /// the text in `checked_text`.
    checks: Vec<(shell_command::Word, Found)>,
    checked_text: String,
    /// Completions for the word being typed, and the highlighted one.
    suggest: Option<(Completions, usize)>,
    /// Checking and completing the text as typed (the newest wins).
    assist: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

/// What the user's shell said about a name not on `PATH`: `Some(what
/// command -v printed)`, `None` when it doesn't know it either.
type ShellAnswer = Option<String>;

pub struct CommandsView {
    project: Uuid,
    rows: Vec<Row>,
    /// A row to focus once it exists.
    focus_row: Option<String>,
    /// The command whose icon picker is open.
    icon_picker: Option<String>,
    /// The programs on the login shell's `PATH` and the project's scripts,
    /// for checking and completing commands; rebuilt when a command field
    /// gets focus and this is older than [`INDEX_FRESH`].
    index: Option<(Arc<Index>, Instant)>,
    indexing: Option<Task<()>>,
    /// Names asked of the user's shell (aliases, functions), and names
    /// being asked.
    shell_answers: HashMap<String, ShellAnswer>,
    asking: HashMap<String, Task<()>>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

/// How long the program index is used before it is built again.
const INDEX_FRESH: Duration = Duration::from_secs(15);

impl EventEmitter<WorkspaceEvent> for CommandsView {}

impl Focusable for CommandsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CommandsView {
    pub fn new(project: Uuid, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = model(cx);
        let subs = vec![cx.subscribe_in(&m, window, |this, _, event, window, cx| {
            if matches!(event, ModelEvent::ProjectsChanged) {
                this.sync_rows(window, cx);
            }
        })];
        let mut this = Self {
            project,
            rows: Vec::new(),
            focus_row: None,
            icon_picker: None,
            index: None,
            indexing: None,
            shell_answers: HashMap::new(),
            asking: HashMap::new(),
            focus: cx.focus_handle(),
            _subs: subs,
        };
        this.sync_rows(window, cx);
        this.refresh_index(cx);
        this
    }

    fn commands(&self, cx: &App) -> Vec<ProjectCommand> {
        model(cx)
            .read(cx)
            .projects
            .get(self.project)
            .map(|p| p.commands.clone())
            .unwrap_or_default()
    }

    /// Keep one row per command, in order, without touching fields that
    /// are being edited.
    fn sync_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.commands(cx);
        let mut rows = Vec::new();
        for command in &commands {
            match self.rows.iter().position(|r| r.id == command.id) {
                Some(i) => rows.push(self.rows.remove(i)),
                None => rows.push(self.make_row(command, window, cx)),
            }
        }
        self.rows = rows;
        if let Some(id) = self.focus_row.take()
            && let Some(row) = self.rows.iter().find(|r| r.id == id)
        {
            let handle = row.name.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    fn make_row(&mut self, c: &ProjectCommand, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let input = |value: &str, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.to_owned();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let name = input(&c.name, "Name, e.g. Build", window, cx);
        let command = input(&c.command, "Command, e.g. cargo build", window, cx);
        let shortcut = input(&c.shortcut, "Shortcut, e.g. cmd-shift-b", window, cx);
        let mut subs = Vec::new();
        for (state, field) in [
            (&name, Field::Name),
            (&command, Field::Command),
            (&shortcut, Field::Shortcut),
        ] {
            let id = c.id.clone();
            subs.push(cx.subscribe(state, move |this, _, event: &InputEvent, cx| {
                match event {
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        this.cancel_save(&id, field);
                        this.apply(&id, field, cx);
                    }
                    // Saved a moment after typing stops (the field may never
                    // report losing focus).
                    InputEvent::Change => this.schedule_save(&id, field, cx),
                    InputEvent::Focus => {}
                }
                if field == Field::Command {
                    match event {
                        InputEvent::Change => this.assist(&id, true, cx),
                        InputEvent::Focus => {
                            if this.index.as_ref().is_none_or(|(_, at)| at.elapsed() > INDEX_FRESH) {
                                this.refresh_index(cx);
                            }
                            this.assist(&id, true, cx);
                        }
                        InputEvent::Blur => this.close_suggestions(&id, cx),
                        InputEvent::PressEnter { .. } => {}
                    }
                }
            }));
        }
        Row {
            id: c.id.clone(),
            name,
            command,
            shortcut,
            error: None,
            saves: Default::default(),
            checks: Vec::new(),
            checked_text: String::new(),
            suggest: None,
            assist: None,
            _subs: subs,
        }
    }

    // -----------------------------------------------------------------
    // Checking and completing the command as it is typed
    // -----------------------------------------------------------------

    fn project_dir(&self, cx: &App) -> Option<PathBuf> {
        model(cx).read(cx).projects.get(self.project).map(|p| p.main_folder.clone())
    }

    /// The environment commands run in (the login shell's, once captured).
    fn shell_env(cx: &App) -> claude_env::EnvMap {
        claude_env::child_env(model(cx).read(cx).child_env.as_ref())
    }

    /// Build the index of programs and project scripts in the background,
    /// then check every command again.
    fn refresh_index(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.project_dir(cx) else {
            return;
        };
        let env = Self::shell_env(cx);
        let path = env.get("PATH").cloned();
        let home = env.get("HOME").map(PathBuf::from);
        let task = cx.background_spawn(async move { Index::build(&dir, path.as_deref(), home.as_deref()) });
        self.indexing = Some(cx.spawn(async move |this, cx| {
            let index = task.await;
            let _ = this.update(cx, |this, cx| {
                this.index = Some((Arc::new(index), Instant::now()));
                this.indexing = None;
                let ids: Vec<String> = this.rows.iter().map(|r| r.id.clone()).collect();
                for id in ids {
                    this.assist(&id, false, cx);
                }
            });
        }));
    }

    /// Check the programs of a command (and, with `complete`, find
    /// completions for the word before the cursor), in the background.
    fn assist(&mut self, id: &str, complete: bool, cx: &mut Context<Self>) {
        let Some((index, _)) = self.index.clone() else {
            return;
        };
        let Some(row) = self.rows.iter_mut().find(|r| r.id == id) else {
            return;
        };
        let state = row.command.read(cx);
        let text = state.value().to_string();
        let at_end = state.cursor() >= text.len();
        let line = text.clone();
        let task = cx.background_spawn(async move {
            let checks: Vec<(shell_command::Word, Found)> = shell_command::programs(&line)
                .into_iter()
                .map(|w| {
                    let found = shell_command::check(&w.text, &index);
                    (w, found)
                })
                .collect();
            let completions = (complete && at_end).then(|| shell_command::complete(&line, &index));
            (checks, completions)
        });
        let key = id.to_owned();
        row.assist = Some(cx.spawn(async move |this, cx| {
            let (checks, completions) = task.await;
            let _ = this.update(cx, |this, cx| this.assisted(&key, text, checks, complete, completions, cx));
        }));
    }

    fn assisted(
        &mut self,
        id: &str,
        text: String,
        checks: Vec<(shell_command::Word, Found)>,
        complete: bool,
        completions: Option<Completions>,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.rows.iter_mut().find(|r| r.id == id) else {
            return;
        };
        if *row.command.read(cx).value() != *text {
            return;
        }
        if complete {
            row.suggest = completions.filter(|c| !c.items.is_empty()).map(|c| (c, 0));
        }
        let missing: Vec<String> = checks
            .iter()
            .filter(|(_, f)| matches!(f, Found::Missing { .. }))
            .map(|(w, _)| w.text.clone())
            .collect();
        row.checks = checks;
        row.checked_text = text;
        for name in missing {
            self.ask_shell(name, cx);
        }
        cx.notify();
    }

    /// A name not on `PATH` may be an alias or a function: ask the user's
    /// shell, once typing has stopped on it.
    fn ask_shell(&mut self, name: String, cx: &mut Context<Self>) {
        if self.shell_answers.contains_key(&name) || self.asking.contains_key(&name) {
            return;
        }
        let Some(dir) = self.project_dir(cx) else {
            return;
        };
        let env = Self::shell_env(cx);
        let key = name.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(700)).await;
            let wanted = this
                .update(cx, |this, _| {
                    this.rows.iter().any(|r| {
                        r.checks
                            .iter()
                            .any(|(w, f)| w.text == name && matches!(f, Found::Missing { .. }))
                    })
                })
                .unwrap_or(false);
            if !wanted {
                let _ = this.update(cx, |this, _| this.asking.remove(&name));
                return;
            }
            let asked = name.clone();
            let answer = cx
                .background_spawn(async move {
                    let shell = claude_env::user_shell();
                    shell_command::shell_knows(&shell, &env, &dir, &asked, Duration::from_secs(8))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.shell_answers.insert(name.clone(), answer);
                this.asking.remove(&name);
                cx.notify();
            });
        });
        self.asking.insert(key, task);
    }

    fn close_suggestions(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == id)
            && row.suggest.take().is_some()
        {
            cx.notify();
        }
    }

    /// Move the highlight in the open suggestions; false when none are open.
    fn step_suggestion(&mut self, id: &str, by: isize, cx: &mut Context<Self>) -> bool {
        let Some((c, selected)) = self.rows.iter_mut().find(|r| r.id == id).and_then(|r| r.suggest.as_mut()) else {
            return false;
        };
        let n = c.items.len() as isize;
        *selected = (*selected as isize + by).rem_euclid(n.max(1)) as usize;
        cx.notify();
        true
    }

    /// Put the chosen completion in place of the word being typed; false
    /// when none are open.
    fn accept_suggestion(&mut self, id: &str, choice: Option<usize>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(row) = self.rows.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        let Some((c, selected)) = row.suggest.take() else {
            return false;
        };
        let Some(item) = c.items.get(choice.unwrap_or(selected)) else {
            return false;
        };
        let state = row.command.read(cx);
        let text = state.value().to_string();
        let cursor = state.cursor().min(text.len());
        let (Some(before), Some(after)) = (text.get(..c.from), text.get(cursor..)) else {
            return false;
        };
        let space = if item.space && !after.starts_with(' ') { " " } else { "" };
        let new = format!("{before}{}{space}{after}", item.insert);
        self.set_command_text(id, new, window, cx);
        true
    }

    /// Replace the command field's text as if typed: saved, checked and
    /// completed again.
    fn set_command_text(&mut self, id: &str, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| r.id == id) else {
            return;
        };
        let state = row.command.clone();
        state.update(cx, |s, cx| {
            s.replace_all(text, window, cx);
            s.focus(window, cx);
        });
        self.schedule_save(id, Field::Command, cx);
        self.assist(id, true, cx);
    }

    /// "Use cargo" for a mistyped "carg": the word is replaced.
    fn use_name(&mut self, id: &str, word: &shell_command::Word, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| r.id == id) else {
            return;
        };
        let text = row.command.read(cx).value().to_string();
        let (Some(before), Some(after)) = (text.get(..word.start), text.get(word.end..)) else {
            return;
        };
        let new = format!("{before}{name}{after}");
        self.set_command_text(id, new, window, cx);
        self.close_suggestions(id, cx);
    }

    /// The line under the command: where each program is, or what is
    /// wrong with it.
    fn render_checks(&self, row: &Row, text: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if text.trim().is_empty() || row.checked_text != text || row.checks.is_empty() {
            return None;
        }
        let c = Colors::of(cx);
        let home = self.index.as_ref().and_then(|(i, _)| i.home.clone());
        let short = |p: &std::path::Path| match home.as_ref().and_then(|h| p.strip_prefix(h).ok()) {
            Some(rest) => format!("~/{}", rest.display()),
            None => p.display().to_string(),
        };
        let mut fine: Vec<String> = Vec::new();
        let mut lines: Vec<AnyElement> = Vec::new();
        let project = self.index.as_ref().map(|(i, _)| i.project.clone());
        let mut seen = std::collections::HashSet::new();
        for (i, (word, found)) in row.checks.iter().enumerate() {
            let name = word.text.as_str();
            if !seen.insert(name.to_owned()) {
                continue;
            }
            // The word being completed: judged once it is chosen.
            if row.suggest.is_some() && word.end == text.len() && found.is_problem() {
                continue;
            }
            let problem = |text: String, fix: Option<AnyElement>| {
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(c.destructive)
                    .child(Icon::from(gpui_kit::assets::IconName::TriangleAlert).size_3p5())
                    .child(div().min_w_0().child(text))
                    .children(fix)
                    .into_any_element()
            };
            match found {
                Found::Builtin => fine.push(format!("{name} (shell builtin)")),
                Found::OnPath(p) => fine.push(format!("{name} → {}", short(p))),
                Found::File(p) if project.as_ref().is_some_and(|d| p.starts_with(d)) => {
                    fine.push(format!("{name} (in the project)"))
                }
                Found::File(p) => fine.push(format!("{name} → {}", short(p))),
                Found::NotExecutable(_) => lines.push(problem(
                    format!("{name} can't be run: it is a folder, or a file not marked executable (chmod +x)."),
                    None,
                )),
                Found::NoSuchFile(p) => lines.push(problem(format!("{name} doesn't exist ({}).", short(p)), None)),
                Found::Missing { suggestion } => match self.shell_answers.get(name) {
                    Some(Some(answer)) if answer.starts_with("alias ") => fine.push(answer.clone()),
                    Some(Some(answer)) if answer == name => fine.push(format!("{name} (a shell function)")),
                    Some(Some(answer)) => fine.push(format!("{name} → {answer}")),
                    Some(None) => {
                        let fix = suggestion.as_ref().map(|s| {
                            let (id, word, s2) = (row.id.clone(), word.clone(), s.clone());
                            Button::new(SharedString::from(format!("use-{}-{i}", row.id)))
                                .outline()
                                .size(ButtonSize::Xs)
                                .label(format!("Use {s}"))
                                .on_click(cx.listener(move |this, _, window, cx| this.use_name(&id, &word, &s2, window, cx)))
                                .into_any_element()
                        });
                        let hint = match suggestion {
                            Some(s) => format!("No command named “{name}” was found. Did you mean {s}?"),
                            None => format!("No command named “{name}” was found: it isn't installed, or isn't on your shell's PATH."),
                        };
                        lines.push(problem(hint, fix));
                    }
                    None => lines.push(
                        div()
                            .text_xs()
                            .text_color(c.muted_foreground)
                            .child(format!("Looking for {name} in your shell…"))
                            .into_any_element(),
                    ),
                },
            }
        }
        if !fine.is_empty() {
            lines.insert(
                0,
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child(Icon::from(gpui_kit::assets::IconName::CircleCheck).size_3p5())
                    .child(div().min_w_0().truncate().child(fine.join("  ·  ")))
                    .into_any_element(),
            );
        }
        Some(div().flex().flex_col().gap_1().children(lines).into_any_element())
    }

    /// The completions under the command field, drawn above everything.
    fn render_suggestions(&self, row: &Row, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (completions, selected) = row.suggest.as_ref()?;
        let c = Colors::of(cx);
        let items = completions.items.iter().enumerate().map(|(i, item)| {
            let id = row.id.clone();
            div()
                .id(SharedString::from(format!("sugg-{}-{i}", row.id)))
                .px_2()
                .py_0p5()
                .flex()
                .items_center()
                .gap_3()
                .rounded_sm()
                .cursor_pointer()
                .when(i == *selected, |el| el.bg(c.selected_row))
                .hover(|el| el.bg(c.accent.opacity(0.5)))
                .child(div().flex_none().text_sm().child(item.insert.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(item.detail.clone().unwrap_or_default()),
                )
                .on_mouse_down(
                    gpui_kit::MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.accept_suggestion(&id, Some(i), window, cx);
                    }),
                )
        });
        let list = div()
            .w(px(420.))
            .p_1()
            .flex()
            .flex_col()
            .rounded_md()
            .border_1()
            .border_color(c.border)
            .bg(c.background)
            .shadow_md()
            .children(items)
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child("↑↓ to choose · Tab or ↩ to complete · Esc to close"),
            )
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        Some(
            div()
                .h_0()
                .child(gpui_kit::deferred(gpui_kit::anchored().snap_to_window_with_margin(px(8.)).child(list)).with_priority(1))
                .into_any_element(),
        )
    }

    fn update(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Vec<ProjectCommand>)) {
        let project = self.project;
        model(cx).update(cx, |m, cx| {
            m.update_projects(cx, |p| {
                if let Some(p) = p.get_mut(project) {
                    f(&mut p.commands);
                }
            })
        });
    }

    fn cancel_save(&mut self, id: &str, field: Field) {
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == id) {
            row.saves[field as usize] = None;
        }
    }

    fn schedule_save(&mut self, id: &str, field: Field, cx: &mut Context<Self>) {
        let key = id.to_owned();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.cancel_save(&key, field);
                this.apply(&key, field, cx);
            });
        });
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == id) {
            row.saves[field as usize] = Some(task);
        }
    }

    fn apply(&mut self, id: &str, field: Field, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| r.id == id) else {
            return;
        };
        let value = match field {
            Field::Name => row.name.read(cx).value().trim().to_owned(),
            Field::Command => row.command.read(cx).value().trim().to_owned(),
            Field::Shortcut => row.shortcut.read(cx).value().to_string(),
        };
        let mut error = None;
        let value = if field == Field::Shortcut {
            match project_commands::validate(&value) {
                Ok(s) => {
                    let taken = !s.is_empty()
                        && self
                            .commands(cx)
                            .iter()
                            .any(|c| c.id != id && c.shortcut == s);
                    if taken {
                        error = Some(format!("{s} is used by another command."));
                        None
                    } else {
                        Some(s)
                    }
                }
                Err(e) => {
                    error = Some(e);
                    None
                }
            }
        } else {
            Some(value)
        };
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == id) {
            row.error = error.map(Into::into);
        }
        if let Some(value) = value {
            let id = id.to_owned();
            self.update(cx, |commands| {
                if let Some(c) = commands.iter_mut().find(|c| c.id == id) {
                    match field {
                        Field::Name => c.name = value,
                        Field::Command => c.command = value,
                        Field::Shortcut => c.shortcut = value,
                    }
                }
            });
        }
        cx.notify();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let command = ProjectCommand::new("", "");
        self.focus_row = Some(command.id.clone());
        self.update(cx, |commands| commands.push(command));
    }

    fn set_flag(&mut self, id: &str, cx: &mut Context<Self>, set: impl FnOnce(&mut ProjectCommand)) {
        let id = id.to_owned();
        self.update(cx, |commands| {
            if let Some(c) = commands.iter_mut().find(|c| c.id == id) {
                set(c);
            }
        });
    }

    /// `None`: Automatic; `Some("none")`: no icon.
    fn set_icon(&mut self, id: &str, icon: Option<String>, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.icon_picker = None;
        self.update(cx, |commands| {
            if let Some(c) = commands.iter_mut().find(|c| c.id == id) {
                c.icon = icon;
            }
        });
    }

    /// The Icon row: a button showing the icon, which opens the picker.
    fn icon_control(&self, command: &ProjectCommand, cx: &mut Context<Self>) -> AnyElement {
        let id = command.id.clone();
        let guess = command_icons::guess(&command.name, &command.command);
        let (icon, text) = match command.icon.as_deref() {
            None => (
                Some(guess),
                format!("Automatic ({})", command_icons::label(guess).unwrap_or("Run")),
            ),
            Some(NO_ICON) => (None, "No icon".to_owned()),
            Some(key) => {
                let shown = command_icons::resolve(Some(key), "", "");
                (shown, shown.and_then(command_icons::label).unwrap_or("Run").to_owned())
            }
        };
        let mut trigger = Button::new(SharedString::from(format!("icon-{id}")))
            .outline()
            .size(ButtonSize::Sm)
            .label(text)
            .trailing_icon(Icon::from(gpui_kit::assets::IconName::ChevronDown));
        if let Some(key) = icon {
            trigger = trigger.icon(Icon::from(project_commands::icon_image(key)));
        }
        let weak = cx.entity().downgrade();
        let weak_content = weak.clone();
        let open_id = id.clone();
        let current = command.icon.clone();
        Popover::new(SharedString::from(format!("icon-picker-{id}")))
            .open(self.icon_picker.as_deref() == Some(id.as_str()))
            .on_open_change(move |open, _, cx| {
                let id = open_id.clone();
                let _ = weak.update(cx, |this, cx| {
                    this.icon_picker = open.then_some(id);
                    cx.notify();
                });
            })
            .trigger(trigger)
            .content(move |_, cx| icon_picker(&id, current.as_deref(), guess, weak_content, cx))
            .into_any_element()
    }

    fn shift(&mut self, id: &str, up: bool, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.update(cx, |commands| {
            let Some(i) = commands.iter().position(|c| c.id == id) else {
                return;
            };
            let j = if up { i.checked_sub(1) } else { Some(i + 1) };
            if let Some(j) = j.filter(|&j| j < commands.len()) {
                commands.swap(i, j);
            }
        });
    }

    fn delete(&mut self, id: &str, cx: &mut Context<Self>) {
        let name = self
            .commands(cx)
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| c.name)
            .unwrap_or_default();
        let weak = cx.entity().downgrade();
        let id = id.to_owned();
        let prompt = Prompt::new(
            format!(
                "Delete the command “{}”?",
                if name.is_empty() { "Untitled" } else { &name }
            ),
            "Its button and shortcut go away. Its terminal tab, if open, stays.",
        )
        .cancel()
        .button("Delete", ButtonStyle::Destructive, move |_, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                let id = id.clone();
                this.update(cx, |commands| commands.retain(|c| c.id != id));
            });
            Ok(())
        });
        cx.emit(WorkspaceEvent::Prompt(prompt));
    }

    /// The command field: completions while it has focus (↑↓, Tab or ↩,
    /// Esc), and under it what each program of the command is.
    fn render_command_field(&self, row: &Row, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let text = row.command.read(cx).value().to_string();
        let key = |id: &String| id.clone();
        let (down, up, tab, enter, esc) = (key(&row.id), key(&row.id), key(&row.id), key(&row.id), key(&row.id));
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .capture_action(cx.listener(move |this, _: &MoveDown, _, cx| {
                if this.step_suggestion(&down, 1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(move |this, _: &MoveUp, _, cx| {
                if this.step_suggestion(&up, -1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(move |this, _: &IndentInline, window, cx| {
                if this.accept_suggestion(&tab, None, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(move |this, _: &Enter, window, cx| {
                if this.accept_suggestion(&enter, None, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(move |this, _: &Escape, _, cx| {
                let open = this.rows.iter().any(|r| r.id == esc && r.suggest.is_some());
                if open {
                    this.close_suggestions(&esc, cx);
                    cx.stop_propagation();
                }
            }))
            .child(Input::new(&row.command))
            .children(if focused { self.render_suggestions(row, cx) } else { None })
            .children(self.render_checks(row, &text, cx))
            .into_any_element()
    }

    fn render_row(&self, i: usize, row: &Row, command: &ProjectCommand, count: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let id = row.id.clone();
        let (run, up, down, del, tb, nt, bg) = (
            id.clone(),
            id.clone(),
            id.clone(),
            id.clone(),
            id.clone(),
            id.clone(),
            id.clone(),
        );
        let label = |text: &'static str| {
            div()
                .w(px(80.))
                .flex_shrink_0()
                .text_xs()
                .text_color(c.muted_foreground)
                .child(text)
        };
        let option = |switch: Switch, text: &'static str| {
            div().flex().flex_none().items_center().gap_2().child(switch).child(div().text_sm().child(text))
        };
        div()
            .id(SharedString::from(format!("cmd-{id}")))
            .flex()
            .flex_col()
            .gap_1p5()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(c.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(label("Name"))
                    .child(div().flex_1().child(Input::new(&row.name))),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(label("Command").pt(px(6.)))
                    .child(self.render_command_field(row, focused, cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(label("Shortcut"))
                    .child(div().w(px(220.)).child(Input::new(&row.shortcut))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(label("Icon"))
                    .child(self.icon_control(command, cx)),
            )
            .children(
                row.error
                    .clone()
                    .map(|e| div().text_xs().text_color(c.destructive).child(e)),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(label("Options").pt(px(2.)))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x_4()
                            .gap_y_1p5()
                            .child(option(
                                Switch::new(SharedString::from(format!("tb-{id}")))
                                    .checked(command.show_in_toolbar)
                                    .on_change(cx.listener(move |this, v: &bool, _, cx| {
                                        this.set_flag(&tb, cx, |c| c.show_in_toolbar = *v)
                                    })),
                                "Show in toolbar",
                            ))
                            .child(option(
                                Switch::new(SharedString::from(format!("nt-{id}")))
                                    .checked(command.new_terminal)
                                    .on_change(cx.listener(move |this, v: &bool, _, cx| {
                                        this.set_flag(&nt, cx, |c| c.new_terminal = *v)
                                    })),
                                "New terminal each time",
                            ))
                            .child(
                                option(
                                    Switch::new(SharedString::from(format!("bg-{id}")))
                                        .checked(command.background)
                                        .on_change(cx.listener(move |this, v: &bool, _, cx| {
                                            this.set_flag(&bg, cx, |c| c.background = *v)
                                        })),
                                    "Run in the background",
                                )
                                .id(SharedString::from(format!("bg-opt-{id}")))
                                .tooltip(|_, cx| {
                                    crate::ui::LinesTooltip::build(
                                        vec![
                                            "Don't bring its terminal tab to the front: the button shows it is running,".to_owned(),
                                            "and you're told when it has finished.".to_owned(),
                                        ],
                                        cx,
                                    )
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .child(
                        Button::new(SharedString::from(format!("run-{id}")))
                            .outline()
                            .size(ButtonSize::Sm)
                            .label("Run")
                            .disabled(command.command.trim().is_empty())
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkspaceEvent::RunCommand(run.clone()))
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("up-{id}")))
                            .ghost()
                            .size(ButtonSize::Sm)
                            .label("↑")
                            .tooltip("Move left in the toolbar")
                            .disabled(i == 0)
                            .on_click(cx.listener(move |this, _, _, cx| this.shift(&up, true, cx))),
                    )
                    .child(
                        Button::new(SharedString::from(format!("down-{id}")))
                            .ghost()
                            .size(ButtonSize::Sm)
                            .label("↓")
                            .tooltip("Move right in the toolbar")
                            .disabled(i + 1 == count)
                            .on_click(cx.listener(move |this, _, _, cx| this.shift(&down, false, cx))),
                    )
                    .child(
                        Button::new(SharedString::from(format!("del-{id}")))
                            .ghost()
                            .size(ButtonSize::Sm)
                            .icon(Icon::from(gpui_kit::assets::IconName::Delete))
                            .tooltip("Delete Command…")
                            .on_click(cx.listener(move |this, _, _, cx| this.delete(&del, cx))),
                    ),
            )
            .into_any_element()
    }
}

impl Render for CommandsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let commands = self.commands(cx);
        let count = self.rows.len();
        let focused: Option<String> = self
            .rows
            .iter()
            .find(|r| r.command.read(cx).focus_handle(cx).is_focused(window))
            .map(|r| r.id.clone());
        let rows: Vec<AnyElement> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let command = commands.iter().find(|c| c.id == row.id)?;
                let has_focus = focused.as_deref() == Some(row.id.as_str());
                Some(self.render_row(i, row, command, count, has_focus, cx))
            })
            .collect();
        div()
            .id("commands-view")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .max_w(px(820.))
            .child(div().text_lg().child("Toolbar Commands"))
            .child(
                div()
                    .text_sm()
                    .text_color(c.muted_foreground)
                    .child(
                        "Each command gets a button in the top bar (unless hidden) and can have a ⌘ shortcut. \
                         It runs in the project's main folder, in a terminal tab of its own: running it again \
                         reuses that tab, stopping a run that is still going (Ctrl-C) first. Turn on \
                         “New terminal each time” to get a fresh tab instead, and “Run in the background” to \
                         stay where you are while it runs. Saved with the project in the app's data folder.",
                    ),
            )
            .children(rows)
            .child(
                div().child(
                    Button::new("cmd-add")
                        .outline()
                        .icon(Icon::from(gpui_kit::assets::IconName::Plus))
                        .label("Add Command")
                        .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                ),
            )
    }
}

/// The icon picker: Automatic (picked from the name), No icon, and every
/// built-in icon, with what it is for in its tooltip.
fn icon_picker(
    id: &str,
    current: Option<&str>,
    guess: &'static str,
    view: WeakEntity<CommandsView>,
    cx: &App,
) -> AnyElement {
    let c = Colors::of(cx);
    let choose = |icon: Option<String>| {
        let view = view.clone();
        let id = id.to_owned();
        move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.set_icon(&id, icon.clone(), cx));
        }
    };
    let option = |key: &'static str, text: String, icon: Option<String>, selected: bool, preview: Option<&'static str>| {
        let mut b = Button::new(SharedString::from(format!("icon-opt-{key}")))
            .ghost()
            .size(ButtonSize::Sm)
            .label(text)
            .toggled(selected)
            .on_click(choose(icon));
        if let Some(p) = preview {
            b = b.icon(Icon::from(project_commands::icon_image(p)));
        }
        // The selected choice: a tinted cell, as in the grid below.
        div().rounded(px(4.)).when(selected, |el| el.bg(c.selected_row)).child(b)
    };
    let mut grid = div().flex().flex_wrap().gap_0p5();
    for (key, what) in ICONS {
        let selected = current == Some(*key);
        grid = grid.child(
            div().rounded(px(4.)).when(selected, |el| el.bg(c.selected_row)).child(
                Button::new(SharedString::from(format!("icon-{key}")))
                    .ghost()
                    .size(ButtonSize::Sm)
                    .icon(Icon::from(project_commands::icon_image(key)))
                    .toggled(selected)
                    .tooltip(*what)
                    .on_click(choose(Some((*key).to_owned()))),
            ),
        );
    }
    div()
        .w(px(300.))
        .p_1()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .gap_1()
                .child(option(
                    "auto",
                    format!("Automatic ({})", command_icons::label(guess).unwrap_or("Run")),
                    None,
                    current.is_none(),
                    Some(guess),
                ))
                .child(option("none", "No icon".to_owned(), Some(NO_ICON.to_owned()), current == Some(NO_ICON), None)),
        )
        .child(div().h(px(1.)).bg(c.border))
        .child(grid)
        .child(
            div()
                .text_xs()
                .text_color(c.muted_foreground)
                .child("Automatic picks one from the name, then the command: Build gets a hammer, Test a flask."),
        )
        .into_any_element()
}

