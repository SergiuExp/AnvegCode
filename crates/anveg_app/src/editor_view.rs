//! A file open in an editor tab (next phases, 4.2–4.3).
//!
//! - gpui-component's code editor with tree-sitter highlighting, line
//!   numbers, find and replace (⌘F), go to line (⌘L), soft wrap.
//! - Line endings, the trailing newline and the indentation style are kept.
//! - Binary, non-UTF-8 and large files open read-only, with a notice.
//! - External changes: a clean buffer reloads silently (cursor and scroll
//!   kept); a dirty one shows "This file changed on disk" with Reload, Keep
//!   Mine and Compare.
//! - Language servers through [`crate::lsp_manager`].
//! - Autosave (Settings ▸ Editor, on by default): a second after typing
//!   stops, when the editor or the window loses focus, on closing the tab
//!   or window and on quitting. Never for a file changed or deleted on disk
//!   while edited here (that still asks), and never formats.
//! - Blame (right-click ▸ Show Blame): see [`crate::blame`].

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use anveg_core::config::DocKey;
use anveg_core::git::Blame;
use anveg_core::files::{self, Indent, LineEnding, LoadedText, ReadOnlyReason};
use anveg_core::fswatch;
use anveg_lsp::lsp_types;
use futures::StreamExt as _;
use gpui_cn::prelude::*;
use gpui_cn::{Input, InputEvent, InputState};
use gpui_kit::component::Rope;
use gpui_kit::component::input::{
    Editor, EditorState, InputEvent as EditorEvent, Position, RopeExt as _, TabSize,
};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::text::TextView;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement as _, Pixels, Point, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, px,
};
use uuid::Uuid;

use crate::actions::*;
use crate::lsp_manager::{LspEvent, LspManager, LspProvider, OpenRequest, ServerKey, ServerStatus};
use crate::model::model;
use crate::rope_change::same_text;
use crate::task_list::TaskList;
use crate::ui::Colors;
use crate::workspace::{Column, WorkspaceEvent};

/// How long after the last edit an autosave happens.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(1000);

/// How long after the last edit blame runs again.
const BLAME_DELAY: Duration = Duration::from_millis(400);

/// The key context of an editor tab.
pub const EDITOR_CONTEXT: &str = "CodeEditorTab";

struct FileMeta {
    line_ending: LineEnding,
    trailing_newline: bool,
    indent: Indent,
    read_only: Option<ReadOnlyReason>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiskState {
    Same,
    Changed,
    Deleted,
}

pub struct EditorView {
    pub path: PathBuf,
    project: Uuid,
    roots: Vec<PathBuf>,
    language: &'static str,
    state: Option<Entity<EditorState>>,
    error: Option<SharedString>,
    meta: Option<FileMeta>,
    /// The text as last loaded or saved (with `\n` line endings).
    /// The text on disk. A rope shares its text with the editor's.
    saved_text: Rope,
    dirty: bool,
    disk: DiskState,
    preview: bool,
    soft_wrap: bool,
    lsp: Option<ServerKey>,
    lsp_status: Option<ServerStatus>,
    problems_open: bool,
    goto: Option<Entity<InputState>>,
    pending_jump: Option<(u32, Option<Column>)>,
    focus: FocusHandle,
    saving: bool,
    /// How many writes were started: a disk check that began before one
    /// may have read the older text.
    writes: u64,
    /// The pending autosave (restarted by every edit).
    autosave_task: Option<Task<()>>,
    /// Blame in the gutter is on for this tab.
    blame_on: bool,
    blame: Option<Blame>,
    /// The line whose blame card shows, and where the mouse is.
    blame_hover: Option<(usize, Point<Pixels>)>,
    blame_task: Option<Task<()>>,
    _watch: Option<fswatch::Subscription>,
    _tasks: TaskList,
    _subs: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for EditorView {}

impl Focusable for EditorView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.state {
            Some(state) if !self.preview => state.read(cx).focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

/// Open the Find bar (with its replace field when `replace`) in one of
/// `editors`: the one that has focus, or else the one at `preferred`. False
/// when there is none.
pub fn open_find_in(
    editors: &[Entity<EditorState>],
    preferred: usize,
    replace: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let state = editors
        .iter()
        .find(|s| s.read(cx).focus_handle(cx).contains_focused(window, cx))
        .or_else(|| editors.get(preferred))
        .cloned();
    let Some(state) = state else {
        return false;
    };
    state.update(cx, |s, cx| {
        s.focus(window, cx);
        // Takes the selection as the query, like the editor's own ⌘F.
        s.open_search(replace, cx);
    });
    true
}

impl EditorView {
    /// Find in this file. The Markdown preview has no Find, so it goes back
    /// to the text first.
    pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(state) = self.state.clone() else {
            return false;
        };
        if self.preview {
            self.preview = false;
            cx.notify();
        }
        open_find_in(&[state], 0, replace, window, cx)
    }

    pub fn new(
        path: PathBuf,
        project: Uuid,
        roots: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (language, soft_wrap) = {
            let m = model(cx).read(cx);
            (
                crate::languages::language_for(&path, &m.settings.editor.file_types),
                m.settings.editor.soft_wrap,
            )
        };
        let mut this = Self {
            path,
            project,
            roots,
            language,
            state: None,
            error: None,
            meta: None,
            saved_text: Rope::new(),
            dirty: false,
            disk: DiskState::Same,
            preview: false,
            soft_wrap,
            lsp: None,
            lsp_status: None,
            problems_open: false,
            goto: None,
            pending_jump: None,
            focus: cx.focus_handle(),
            saving: false,
            writes: 0,
            autosave_task: None,
            blame_on: false,
            blame: None,
            blame_hover: None,
            blame_task: None,
            _watch: None,
            _tasks: TaskList::default(),
            _subs: Vec::new(),
        };
        this.load(window, cx);
        this.watch(window, cx);
        let lsp = model(cx).read(cx).lsp.clone();
        this._subs.push(cx.subscribe_in(&lsp, window, Self::on_lsp_event));
        // Switching to another app or window saves.
        this._subs.push(cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.autosave_detached(cx);
            }
        }));
        this
    }

    pub fn title(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// The editor's text. Cloning a rope copies nothing, so this is cheap
    /// enough for every key in a large file; a `String` isn't.
    pub fn text(&self, cx: &App) -> Rope {
        self.state
            .as_ref()
            .map(|s| s.read(cx).text().clone())
            .unwrap_or_default()
    }

    // -----------------------------------------------------------------
    // Loading and watching
    // -----------------------------------------------------------------

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let started = std::time::Instant::now();
        let task = cx.background_spawn(async move { files::load_text(&path) });
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(loaded) => {
                    let lines = loaded.text.lines().count();
                    this.loaded(loaded, window, cx);
                    let path = this.path.display().to_string();
                    window.on_next_frame(move |_, _| {
                        tracing::info!(
                            %path,
                            lines,
                            ms = started.elapsed().as_millis() as u64,
                            "file opened (first frame)"
                        );
                    });
                }
                Err(error) => {
                    this.error = Some(format!("{error:#}").into());
                    cx.notify();
                }
            });
        }));
    }

    fn loaded(&mut self, loaded: LoadedText, window: &mut Window, cx: &mut Context<Self>) {
        let read_only = loaded.read_only.clone();
        let language = if read_only.is_some() {
            "plaintext"
        } else {
            self.language
        };
        let tab = match loaded.indent {
            Indent::Tabs => TabSize {
                tab_size: 4,
                hard_tabs: true,
            },
            Indent::Spaces(n) => TabSize {
                tab_size: n,
                hard_tabs: false,
            },
        };
        let text = loaded.text.clone();
        let soft_wrap = self.soft_wrap;
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .searchable(true)
                .soft_wrap(soft_wrap)
                .tab_size(tab)
                .default_value(text)
        });
        if read_only.is_some() {
            state.update(cx, |s, cx| s.set_readonly(true, cx));
        }
        self._subs
            .push(cx.subscribe_in(&state, window, |this, state, event, _, cx| {
                if matches!(event, EditorEvent::Change) {
                    let text = state.read(cx).text().clone();
                    this.text_changed(&text, cx);
                }
            }));
        // Leaving the editor (another tab, the terminal, the sidebar) saves.
        let focus = state.read(cx).focus_handle(cx);
        self._subs.push(cx.on_focus_out(&focus, window, |this, _, _, cx| {
            this.autosave_detached(cx);
        }));
        self.saved_text = shared_text(&state, &loaded.text, cx);
        self.meta = Some(FileMeta {
            line_ending: loaded.line_ending,
            trailing_newline: loaded.trailing_newline,
            indent: loaded.indent,
            read_only,
        });
        self.state = Some(state.clone());
        // Opened from the file tree, Quick Open…: the window focused this
        // view while it was loading. Hand that focus to the editor, or it is
        // left on a handle that is no longer drawn, and typing and every
        // shortcut (⌘F, ⌘S…) do nothing until the editor is clicked.
        if self.focus.is_focused(window) && !self.preview {
            state.update(cx, |s, cx| s.focus(window, cx));
        }
        if let Some((line, col)) = self.pending_jump.take() {
            self.jump_to(line, col, window, cx);
        }
        if self.meta.as_ref().is_some_and(|m| m.read_only.is_none()) {
            self.start_lsp(&state, cx);
        }
        cx.emit(WorkspaceEvent::TitleChanged);
        cx.notify();
    }

    fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(service) = model(cx).read(cx).fswatch.clone() else {
            return;
        };
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        self._watch = Some(service.subscribe(&self.path, false, move |_| {
            let _ = tx.unbounded_send(());
        }));
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            while rx.next().await.is_some() {
                // Coalesce a burst into one check.
                while rx.try_recv().is_ok() {}
                if this
                    .update_in(cx, |this, window, cx| this.check_disk(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// The file changed on disk (or our own save landed).
    fn check_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.state.is_none() {
            return;
        }
        let path = self.path.clone();
        let writes = self.writes;
        let task = cx.background_spawn(async move {
            if path.exists() {
                files::load_text(&path).ok()
            } else {
                None
            }
        });
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            let loaded = task.await;
            let _ = this.update_in(cx, |this, window, cx| match loaded {
                None => {
                    if !this.path.exists() {
                        this.disk = DiskState::Deleted;
                        cx.notify();
                    }
                }
                // Saved meanwhile: the save's own event checks again.
                Some(_) if this.writes != writes => {}
                Some(loaded) => {
                    let newline = this.meta.as_ref().is_some_and(|m| m.trailing_newline);
                    if files::is_saved_text(&loaded.text, &this.saved_text.to_string(), newline) {
                        if this.disk == DiskState::Deleted {
                            this.disk = DiskState::Same;
                            cx.notify();
                        }
                        return;
                    }
                    if this.dirty {
                        this.disk = DiskState::Changed;
                        cx.notify();
                    } else {
                        this.reload_with(loaded, window, cx);
                    }
                }
            });
        }));
    }

    /// Replace the buffer with `loaded`, keeping the cursor and scroll.
    fn reload_with(&mut self, loaded: LoadedText, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.state.clone() else {
            return;
        };
        if let Some(meta) = &mut self.meta {
            meta.line_ending = loaded.line_ending;
            meta.trailing_newline = loaded.trailing_newline;
        }
        let text = loaded.text;
        state.update(cx, |s, cx| {
            let cursor = s.cursor_position();
            let scroll = s.scroll_offset();
            s.set_value(text.clone(), window, cx);
            s.set_cursor_position(cursor, window, cx);
            s.set_scroll_offset(scroll, cx);
        });
        self.saved_text = shared_text(&state, &text, cx);
        self.dirty = false;
        self.disk = DiskState::Same;
        self.sync_lsp(&self.text(cx), cx);
        cx.emit(WorkspaceEvent::TitleChanged);
        cx.notify();
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let task = cx.background_spawn(async move { files::load_text(&path) });
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(loaded) => this.reload_with(loaded, window, cx),
                Err(error) => {
                    cx.emit(WorkspaceEvent::Toast(format!("{error:#}").into()));
                }
            });
        }));
    }

    fn text_changed(&mut self, text: &Rope, cx: &mut Context<Self>) {
        let dirty = !same_text(text, &self.saved_text);
        if dirty != self.dirty {
            self.dirty = dirty;
            cx.emit(WorkspaceEvent::TitleChanged);
        }
        self.sync_lsp(text, cx);
        self.schedule_autosave(cx);
        self.blame_hover = None;
        self.run_blame(BLAME_DELAY, cx);
        cx.notify();
    }

    // -----------------------------------------------------------------
    // Blame
    // -----------------------------------------------------------------

    fn toggle_blame(&mut self, cx: &mut Context<Self>) {
        if self.blame_on {
            self.blame_on = false;
            self.blame = None;
            self.blame_hover = None;
            self.blame_task = None;
            if let Some(state) = &self.state {
                state.update(cx, |s, cx| s.set_gutter_labels(None, cx));
            }
            cx.notify();
            return;
        }
        let Some(meta) = &self.meta else {
            return;
        };
        let lines = self.state.as_ref().map_or(0, |s| s.read(cx).value().lines().count());
        let why = match meta.read_only {
            Some(ReadOnlyReason::Binary | ReadOnlyReason::NotUtf8) => Some("isn't a text file"),
            Some(ReadOnlyReason::Large) => Some("is too large"),
            None if lines > crate::blame::MAX_LINES => Some("is too long"),
            None => None,
        };
        if let Some(why) = why {
            cx.emit(WorkspaceEvent::Toast(format!("No blame: {} {why}.", self.title()).into()));
            return;
        }
        self.blame_on = true;
        self.run_blame(Duration::ZERO, cx);
    }

    /// After a git refresh (a commit, a switch): blame again.
    pub fn git_changed(&mut self, cx: &mut Context<Self>) {
        self.run_blame(Duration::ZERO, cx);
    }

    /// Blame the text as it is now, after `delay`; a newer run replaces
    /// this one.
    fn run_blame(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let (true, Some(meta)) = (self.blame_on, &self.meta) else {
            return;
        };
        let text = self.text(cx);
        let (line_ending, newline) = (meta.line_ending, meta.trailing_newline);
        let (Some(dir), Some(name)) = (self.path.parent(), self.path.file_name()) else {
            return;
        };
        let (dir, name) = (dir.to_path_buf(), name.to_string_lossy().into_owned());
        let git = model(cx).read(cx).git();
        self.blame_task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let result = cx
                .background_spawn(async move {
                    let contents = files::encode_text(&text.to_string(), line_ending, newline);
                    git.blame(&dir, &name, &contents)
                })
                .await;
            let _ = this.update(cx, |this, cx| this.blame_done(result, cx));
        }));
    }

    fn blame_done(&mut self, result: anyhow::Result<Blame>, cx: &mut Context<Self>) {
        if !self.blame_on {
            return;
        }
        match result {
            Ok(blame) => {
                let uncommitted = Colors::of(cx).muted_foreground.opacity(0.45);
                let now = anveg_core::time::now_millis() / 1000;
                let labels = crate::blame::labels(&blame, now, uncommitted);
                if let Some(state) = &self.state {
                    state.update(cx, |s, cx| s.set_gutter_labels(Some(labels), cx));
                }
                self.blame = Some(blame);
            }
            // Turning it on: say why not. Later (a file just deleted,
            // a repository gone): keep what shows.
            Err(error) if self.blame.is_none() => {
                self.blame_on = false;
                cx.emit(WorkspaceEvent::Toast(crate::blame::error_text(&self.title(), &error).into()));
            }
            Err(error) => tracing::debug!(error = %format!("{error:#}"), "blame failed"),
        }
        cx.notify();
    }

    fn blame_line_at(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        self.state.as_ref()?.read(cx).gutter_label_at(position)
    }

    fn blame_hover_at(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let line = self
            .blame_line_at(position, cx)
            .filter(|&l| self.blame.as_ref().is_some_and(|b| b.line(l).is_some()));
        let hover = line.map(|l| (l, position));
        if hover.map(|h| h.0) != self.blame_hover.map(|h| h.0) {
            self.blame_hover = hover;
            cx.notify();
        }
    }

    /// A click on a blame label: that commit in the file's History.
    fn blame_click(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(line) = self.blame_line_at(event.position, cx) else {
            return;
        };
        cx.stop_propagation();
        let Some(commit) = self.blame.as_ref().and_then(|b| b.line(line)) else {
            return;
        };
        if commit.uncommitted {
            return;
        }
        self.blame_hover = None;
        cx.emit(WorkspaceEvent::ShowHistoryAt(self.path.clone(), commit.sha.clone()));
    }

    // -----------------------------------------------------------------
    // Autosave
    // -----------------------------------------------------------------

    /// Whether unsaved edits here are saved without asking: autosave is on,
    /// the file is writable, and nobody changed or deleted it on disk
    /// meanwhile (that still asks).
    pub fn can_autosave(&self, cx: &App) -> bool {
        self.dirty
            && self.disk == DiskState::Same
            && self.meta.as_ref().is_some_and(|m| m.read_only.is_none())
            && model(cx).read(cx).settings.editor.autosave
    }

    /// Unsaved edits that closing should ask about.
    pub fn needs_asking(&self, cx: &App) -> bool {
        self.dirty && !self.can_autosave(cx)
    }

    /// Save a second after the last edit.
    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        if !self.can_autosave(cx) {
            self.autosave_task = None;
            return;
        }
        self.autosave_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.saving {
                    // Our previous write is still landing: try again.
                    this.schedule_autosave(cx);
                } else {
                    this.autosave_detached(cx);
                }
            });
        }));
    }

    /// Save now if autosave applies. The returned write finishes even if
    /// this editor goes away (closing, quitting); await it or detach it.
    pub fn autosave_now(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        if !self.can_autosave(cx) {
            return None;
        }
        self.autosave_task = None;
        self.write(cx)
    }

    fn autosave_detached(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.autosave_now(cx) {
            task.detach();
        }
    }

    // -----------------------------------------------------------------
    // Saving
    // -----------------------------------------------------------------

    /// ⌘S. With format-on-save and a running server, formats first.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(meta) = &self.meta else {
            return;
        };
        if meta.read_only.is_some() {
            cx.emit(WorkspaceEvent::Toast("This file is read-only.".into()));
            return;
        }
        let format_first = model(cx).read(cx).settings.editor.format_on_save
            && self.lsp_status == Some(ServerStatus::Ready);
        if format_first {
            self.format(true, window, cx);
        } else if let Some(task) = self.write(cx) {
            task.detach();
        }
    }

    /// Write the buffer to disk. The returned task is the write itself: it
    /// finishes even if this view is dropped meanwhile (so closing a tab
    /// right after saving loses nothing). Detach or await it.
    fn write(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let (Some(meta), Some(state)) = (&self.meta, &self.state) else {
            return None;
        };
        let text = state.read(cx).text().clone();
        let path = self.path.clone();
        let (le, nl) = (meta.line_ending, meta.trailing_newline);
        self.saving = true;
        self.writes += 1;
        let body = text.clone();
        let (tx, rx) = futures::channel::oneshot::channel();
        let disk = cx.background_spawn(async move {
            let result = files::save_text(&path, &body.to_string(), le, nl);
            if let Err(error) = &result {
                tracing::warn!(path = %path.display(), error = %format!("{error:#}"), "could not save");
            }
            let _ = tx.send(result);
        });
        self._tasks.push(cx.spawn(async move |this, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(()) => {
                        this.saved_text = text;
                        // Typing may have gone on while the write ran.
                        let current = this.text(cx);
                        this.dirty = !same_text(&current, &this.saved_text);
                        this.disk = DiskState::Same;
                        if this.dirty {
                            this.schedule_autosave(cx);
                        }
                        if let Some(key) = this.lsp.clone() {
                            let path = this.path.clone();
                            model(cx)
                                .read(cx)
                                .lsp
                                .clone()
                                .update(cx, |l, _| l.saved(&key, &path));
                        }
                        cx.emit(WorkspaceEvent::TitleChanged);
                    }
                    Err(error) => {
                        cx.emit(WorkspaceEvent::Toast(
                            format!("Could not save: {error:#}").into(),
                        ));
                    }
                }
                cx.notify();
            });
        }));
        Some(disk)
    }

    // -----------------------------------------------------------------
    // Navigation
    // -----------------------------------------------------------------

    /// Put the cursor on 1-based `line` (and column).
    pub fn jump_to(&mut self, line: u32, column: Option<Column>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.state.clone() else {
            self.pending_jump = Some((line, column));
            return;
        };
        state.update(cx, |s, cx| {
            let line = line.saturating_sub(1);
            let position = match column {
                None => Position::new(line, 0),
                Some(Column::Chars(column)) => Position::new(line, column.saturating_sub(1)),
                Some(Column::Utf16(column)) => {
                    from_lsp(s.text(), Position::new(line, column.saturating_sub(1)))
                }
            };
            s.set_cursor_position(position, window, cx);
            s.focus(window, cx);
        });
    }

    fn begin_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Line number, or line:column"));
        self._subs
            .push(cx.subscribe_in(&input, window, |this, input, event, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => {
                        let value = input.read(cx).value().to_string();
                        let mut parts = value.trim().split(':');
                        let line = parts.next().and_then(|l| l.trim().parse::<u32>().ok());
                        let col = parts.next().and_then(|c| c.trim().parse::<u32>().ok());
                        this.goto = None;
                        if let Some(line) = line {
                            this.jump_to(line.max(1), col.map(Column::Chars), window, cx);
                        }
                        cx.notify();
                    }
                    InputEvent::Blur => {
                        this.goto = None;
                        cx.notify();
                    }
                    _ => {}
                }
            }));
        let handle = input.read(cx).focus_handle(cx);
        self.goto = Some(input);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Ask Claude about the selected lines (or the cursor's line): opens
    /// the ask box under them. Unsaved edits are saved first when autosave
    /// may save them; otherwise the selected lines go in the message.
    fn ask_claude(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.state.clone() else {
            return;
        };
        let why = if !self.dirty {
            None
        } else if let Some(task) = self.autosave_now(cx) {
            // Saved before the question can be typed and sent.
            task.detach();
            None
        } else {
            Some("unsaved edits")
        };
        let request = crate::ask_claude::request_from(&state, self.path.clone(), why, cx);
        cx.emit(WorkspaceEvent::AskClaude(Box::new(request)));
    }

    /// The right-click menu: Ask Claude…, then the editor's own items.
    fn context_menu(&self) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
        let read_only = self.meta.as_ref().is_none_or(|m| m.read_only.is_some());
        crate::ask_claude::code_menu(self.state.clone(), !read_only, self.lsp.is_some(), Some(self.blame_on))
    }

    // -----------------------------------------------------------------
    // Language server
    // -----------------------------------------------------------------

    fn start_lsp(&mut self, state: &Entity<EditorState>, cx: &mut Context<Self>) {
        let lsp_language = crate::languages::lsp_language(self.language);
        let (command, env, watch, lsp) = {
            let m = model(cx).read(cx);
            (
                m.settings.lsp_command(lsp_language),
                m.child_env.clone(),
                m.fswatch.clone(),
                m.lsp.clone(),
            )
        };
        let Some(command) = command else {
            return;
        };
        let req = OpenRequest {
            project: self.project,
            roots: self.roots.clone(),
            command,
            env,
            language_id: anveg_lsp::language_id(lsp_language, &self.path),
            path: self.path.clone(),
            text: state.read(cx).text().clone(),
        };
        let key = lsp.update(cx, |l, cx| l.open(req, watch, cx));
        self.lsp_status = lsp.read(cx).status(&key);
        let this = cx.entity().downgrade();
        let provider = Rc::new(LspProvider {
            manager: lsp.downgrade(),
            key: key.clone(),
            path: self.path.clone(),
            open_location: Rc::new(move |path, line, col, _window, cx| {
                let _ = this.update(cx, |_, cx| {
                    cx.emit(WorkspaceEvent::OpenFile {
                        path,
                        line: Some(line),
                        column: Some(Column::Utf16(col)),
                    })
                });
            }),
        });
        let own_path = self.path.clone();
        let opener = provider.open_location.clone();
        state.update(cx, |s, _| {
            let l = s.lsp_mut();
            l.completion_provider = Some(provider.clone());
            l.hover_provider = Some(provider.clone());
            l.definition_provider = Some(provider.clone());
            l.show_document = Some(Rc::new(move |params: &lsp_types::ShowDocumentParams, window, cx| {
                let Some(path) = anveg_lsp::uri_to_path(&params.uri) else {
                    return false;
                };
                let (line, col) = params
                    .selection
                    .map(|r| (r.start.line + 1, r.start.character + 1))
                    .unwrap_or((1, 1));
                if path == own_path {
                    return false;
                }
                opener(path, line, col, window, cx);
                true
            }));
        });
        self.lsp = Some(key);
        self.apply_diagnostics(cx);
    }

    fn sync_lsp(&mut self, text: &Rope, cx: &mut Context<Self>) {
        if let Some(key) = &self.lsp {
            let lsp = model(cx).read(cx).lsp.clone();
            lsp.update(cx, |l, _| l.change(key, &self.path, text));
        }
    }

    fn on_lsp_event(
        &mut self,
        lsp: &Entity<LspManager>,
        event: &LspEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            LspEvent::Diagnostics(path) if *path == self.path => self.apply_diagnostics(cx),
            LspEvent::Status(key) if Some(key) == self.lsp.as_ref() => {
                self.lsp_status = lsp.read(cx).status(key);
                if self.lsp_status == Some(ServerStatus::Ready) {
                    // The server (re)started: give it the current text.
                    let text = self.text(cx);
                    self.sync_lsp(&text, cx);
                }
                cx.notify();
            }
            _ => {}
        }
    }

    fn apply_diagnostics(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.state.clone() else {
            return;
        };
        let diags: Vec<lsp_types::Diagnostic> = model(cx)
            .read(cx)
            .lsp
            .read(cx)
            .diagnostics(&self.path)
            .to_vec();
        state.update(cx, |s, cx| {
            if let Some(set) = s.diagnostics_mut() {
                set.clear();
                set.extend(diags);
            }
            cx.notify();
        });
        cx.notify();
    }

    /// ⌥⇧F (and format-on-save, which then writes).
    fn format(&mut self, then_save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(key), Some(meta)) = (self.lsp.clone(), &self.meta) else {
            if then_save {
                if let Some(task) = self.write(cx) {
                    task.detach();
                }
            } else {
                cx.emit(WorkspaceEvent::Toast(
                    "No language server for this file.".into(),
                ));
            }
            return;
        };
        let (tab, spaces) = match meta.indent {
            Indent::Tabs => (4, false),
            Indent::Spaces(n) => (n as u32, true),
        };
        let text = self.text(cx);
        self.sync_lsp(&text, cx);
        let lsp = model(cx).read(cx).lsp.clone();
        let task = lsp.read(cx).format(&key, &self.path, tab, spaces, cx);
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(edits) => {
                        if let Some(state) = this.state.clone()
                            && !edits.is_empty()
                        {
                            state.update(cx, |s, cx| {
                                // Stay where the user was, not at an edit.
                                let cursor = s.cursor_position();
                                let scroll = s.scroll_offset();
                                s.apply_lsp_edits(&edits, window, cx);
                                s.set_cursor_position(cursor, window, cx);
                                s.set_scroll_offset(scroll, cx);
                            });
                        }
                    }
                    Err(error) => cx.emit(WorkspaceEvent::Toast(format!("{error:#}").into())),
                }
                if then_save && let Some(task) = this.write(cx) {
                    task.detach();
                }
            });
        }));
    }

    fn toggle_soft_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.soft_wrap = !self.soft_wrap;
        let wrap = self.soft_wrap;
        if let Some(state) = &self.state {
            state.update(cx, |s, cx| s.set_soft_wrap(wrap, window, cx));
        }
        cx.notify();
    }

    /// Called when the tab closes: release the server document.
    pub fn closed(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.lsp.take() {
            let lsp = model(cx).read(cx).lsp.clone();
            let path = self.path.clone();
            lsp.update(cx, |l, cx| l.close(&key, &path, cx));
        }
        self._watch = None;
    }

    // -----------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------

    fn banner(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = Colors::of(cx);
        let row = |text: String| {
            div()
                .px_3()
                .py_1p5()
                .flex()
                .items_center()
                .gap_2()
                .text_sm()
                .bg(c.primary.opacity(0.12))
                .border_b_1()
                .border_color(c.border)
                .child(div().flex_1().child(text))
        };
        if let Some(meta) = &self.meta
            && let Some(reason) = &meta.read_only
        {
            let text = match reason {
                ReadOnlyReason::Binary => "This looks like a binary file. It is shown read-only.",
                ReadOnlyReason::NotUtf8 => "This file isn't UTF-8 text. It is shown read-only.",
                ReadOnlyReason::Large => {
                    "This file is very large (over 200,000 lines or 20 MB). It is shown read-only, as plain text."
                }
            };
            return Some(row(text.to_owned()).into_any_element());
        }
        match self.disk {
            DiskState::Same => None,
            DiskState::Deleted => Some(
                row("This file was deleted on disk. Save to create it again.".into())
                    .into_any_element(),
            ),
            DiskState::Changed => {
                let path = self.path.clone();
                Some(
                    row("This file changed on disk.".into())
                        .child(
                            Button::new("disk-reload")
                                .size(ButtonSize::Sm)
                                .primary()
                                .label("Reload")
                                .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                        )
                        .child(
                            Button::new("disk-keep")
                                .size(ButtonSize::Sm)
                                .outline()
                                .label("Keep Mine")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.disk = DiskState::Same;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("disk-compare")
                                .size(ButtonSize::Sm)
                                .outline()
                                .label("Compare")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(WorkspaceEvent::OpenDoc(DocKey::Compare {
                                        path: path.clone(),
                                    }))
                                })),
                        )
                        .into_any_element(),
                )
            }
        }
    }

    fn status_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let mut parts: Vec<String> = Vec::new();
        if let Some(state) = &self.state {
            let p = state.read(cx).cursor_position();
            parts.push(format!("Ln {}, Col {}", p.line + 1, p.character + 1));
        }
        if let Some(meta) = &self.meta {
            parts.push(meta.line_ending.label().to_owned());
            parts.push(match meta.indent {
                Indent::Tabs => "Tabs".to_owned(),
                Indent::Spaces(n) => format!("Spaces: {n}"),
            });
        }
        parts.push(self.language.to_owned());
        let lsp_text = match &self.lsp_status {
            Some(ServerStatus::Starting) => Some("Language server starting…".to_owned()),
            Some(ServerStatus::Ready) => None,
            Some(ServerStatus::Unavailable(why)) => Some(
                match crate::languages::install_hint(self.language) {
                    Some(hint) if why.contains("not installed") => {
                        format!("No language server ({why}): {hint}")
                    }
                    _ => format!("No language server: {why}"),
                },
            ),
            None => None,
        };
        let problems = model(cx).read(cx).lsp.read(cx).diagnostics(&self.path).len();
        let is_md = self.language == "markdown";
        div()
            .h(px(24.))
            .px_2()
            .flex()
            .items_center()
            .gap_3()
            .border_t_1()
            .border_color(c.border)
            .text_xs()
            .text_color(c.muted_foreground)
            .child(div().child(parts.join("  ·  ")))
            .children(lsp_text.map(|t| div().truncate().child(t)))
            .child(div().flex_1())
            .when(problems > 0, |el| {
                el.child(
                    div()
                        .id("problems-toggle")
                        .cursor_pointer()
                        .text_color(c.destructive)
                        .child(format!(
                            "{problems} problem{}",
                            if problems == 1 { "" } else { "s" }
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.problems_open = !this.problems_open;
                            cx.notify();
                        })),
                )
            })
            .when(is_md, |el| {
                el.child(
                    Button::new("md-preview")
                        .ghost()
                        .size(ButtonSize::Sm)
                        .label(if self.preview { "Edit" } else { "Preview" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.preview = !this.preview;
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("soft-wrap")
                    .ghost()
                    .size(ButtonSize::Sm)
                    .label("Wrap")
                    .toggled(self.soft_wrap).selected(self.soft_wrap)
                    .tooltip("Soft Wrap")
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_soft_wrap(window, cx))),
            )
            .child(
                Button::new("ask-claude")
                    .ghost()
                    .size(ButtonSize::Sm)
                    .label("Ask Claude")
                    .tooltip("Ask Claude about the selected lines (⌘⇧L, or right-click)")
                    .on_click(cx.listener(|this, _, _, cx| this.ask_claude(cx))),
            )
            .into_any_element()
    }

    fn problems(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.problems_open {
            return None;
        }
        let c = Colors::of(cx);
        let diags = model(cx).read(cx).lsp.read(cx).diagnostics(&self.path).to_vec();
        if diags.is_empty() {
            return None;
        }
        let text = self.text(cx);
        Some(
            div()
                .id("problems")
                .max_h(px(160.))
                .overflow_y_scroll()
                .border_t_1()
                .border_color(c.border)
                .children(diags.into_iter().enumerate().map(|(i, d)| {
                    let start = from_lsp(&text, d.range.start);
                    let (line, col) = (start.line + 1, start.character + 1);
                    let severity = match d.severity {
                        Some(lsp_types::DiagnosticSeverity::ERROR) | None => "Error",
                        Some(lsp_types::DiagnosticSeverity::WARNING) => "Warning",
                        Some(_) => "Info",
                    };
                    div()
                        .id(SharedString::from(format!("problem-{i}")))
                        .px_2()
                        .py_0p5()
                        .text_xs()
                        .cursor_pointer()
                        .hover(|el| el.bg(c.accent.opacity(0.5)))
                        .child(format!("{severity} {line}:{col}  {}", d.message))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.jump_to(line, Some(Column::Chars(col)), window, cx)
                        }))
                }))
                .into_any_element(),
        )
    }
}

impl Render for EditorView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let read_only = self
            .meta
            .as_ref()
            .is_some_and(|m| m.read_only.is_some());
        let body: AnyElement = if let Some(error) = &self.error {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(c.muted_foreground)
                .track_focus(&self.focus)
                .child(format!("Could not open {}: {error}", self.title()))
                .into_any_element()
        } else if let Some(state) = &self.state {
            if self.preview {
                div()
                    .id("md-preview")
                    .size_full()
                    .overflow_y_scroll()
                    .p_4()
                    .track_focus(&self.focus)
                    .child(TextView::markdown(
                        SharedString::from(format!("md-{}", self.path.display())),
                        state.read(cx).value(),
                    ))
                    .into_any_element()
            } else {
                let editor = Editor::new(state)
                    .bordered(false)
                    .readonly(read_only)
                    .context_menu(self.context_menu())
                    .h_full();
                let card = self.blame_hover.and_then(|(line, at)| {
                    let commit = self.blame.as_ref()?.line(line)?;
                    Some(gpui_kit::deferred(
                        gpui_kit::anchored()
                            .position(gpui_kit::point(at.x + px(12.), at.y + px(14.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(crate::blame::card(commit, c)),
                    ))
                });
                div()
                    .id("editor-blame")
                    .size_full()
                    .when(self.blame_on, |d| {
                        d.on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                            this.blame_hover_at(e.position, cx)
                        }))
                        .capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            this.blame_click(e, cx)
                        }))
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if !hovered && this.blame_hover.take().is_some() {
                                cx.notify();
                            }
                        }))
                    })
                    .child(editor)
                    .children(card)
                    .into_any_element()
            }
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(c.muted_foreground)
                // Holds focus while the file loads (see `loaded`).
                .track_focus(&self.focus)
                .child("Opening…")
                .into_any_element()
        };
        let banner = self.banner(cx);
        let status = self.status_bar(cx);
        let problems = self.problems(cx);
        let goto = self.goto.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context(EDITOR_CONTEXT)
            .on_action(cx.listener(|this, _: &SaveFile, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &GoToLine, window, cx| this.begin_goto(window, cx)))
            .on_action(cx.listener(|this, _: &FormatDocument, window, cx| {
                this.format(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AskClaudeAboutSelection, _, cx| this.ask_claude(cx)))
            .on_action(cx.listener(|this, _: &ShowFileHistory, _, cx| {
                cx.emit(WorkspaceEvent::ShowHistory(this.path.clone()))
            }))
            .on_action(cx.listener(|this, _: &ToggleBlame, _, cx| this.toggle_blame(cx)))
            .on_action(cx.listener(|this, _: &ToggleSoftWrap, window, cx| {
                this.toggle_soft_wrap(window, cx)
            }))
            .children(banner)
            .children(goto.map(|input| {
                div()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(c.border)
                    .child(Input::new(&input))
            }))
            .child(div().flex_1().min_h_0().child(body))
            .children(problems)
            .child(status)
    }
}

/// A language server's position as the editor counts it.
fn from_lsp(text: &Rope, position: Position) -> Position {
    text.offset_to_position(text.lsp_position_to_offset(&position))
}

/// `text`, taken from the editor that shows it when they are the same, so the
/// two share their memory.
fn shared_text(state: &Entity<EditorState>, text: &str, cx: &App) -> Rope {
    let shown = state.read(cx).text();
    if *shown == *text {
        shown.clone()
    } else {
        Rope::from(text)
    }
}

/// Whether two paths name the same file (for "already open" checks).
pub fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(x), Ok(y)) if x == y
        )
}

