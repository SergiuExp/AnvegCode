//! Ask Claude about selected code: right-click ▸ Ask Claude… (or ⌘⇧L) in an
//! editor or a diff opens a small box under the selection with a question
//! field and a session picker.
//!
//! What reaches Claude Code is one message, typed into the chosen
//! session's prompt as a paste: `@path#L40-52 question`. The path is as
//! seen from the folder that session runs in, like Claude Code's own IDE
//! mentions (`path.relative`), so Claude Code reads those lines itself.
//! When the lines on disk are not what was selected (unsaved edits that
//! are not saved automatically, an older version in a diff), the selected
//! code goes in the message too, in a fenced block.
//!
//! Enter sends the message; ⌥Enter only types it into the prompt; Esc or
//! a click outside closes the box.

use std::path::{Path, PathBuf};

use anveg_core::files;
use gpui_cn::prelude::*;
use gpui_kit::component::input::RopeExt as _;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_cn::{DropdownMenu, Input, InputEvent, InputState, MenuEntry, MenuItem, MenuState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Render, SharedString,
    Styled as _, Subscription, Window, actions, anchored, deferred, div, point, px,
};

/// How long after the paste Enter is pressed, so Claude Code has taken the
/// paste in as one piece first.
const ENTER_DELAY: std::time::Duration = std::time::Duration::from_millis(150);

use crate::project_window::{ProjectWindow, Tab};
use crate::ui::Colors;

actions!(anveg, [AskInsertOnly, AskCancel]);

/// The key context of the box (⌥Enter, Esc).
pub const ASK_CONTEXT: &str = "AskClaudeBox";

/// The picker's choice that starts a session with the question.
const NEW_LABEL: &str = "Start a new session";

/// How wide the box is.
pub const WIDTH: f32 = 460.;

/// What was selected, and where.
#[derive(Clone, Debug)]
pub struct AskRequest {
    /// The file, absolute.
    pub path: PathBuf,
    /// First and last selected line, from 1.
    pub start: u32,
    pub end: u32,
    /// The selected lines themselves, when the file on disk doesn't have
    /// them (they then go in the message).
    pub code: Option<InlineCode>,
    /// The selection on screen (window coordinates), to place the box
    /// under it.
    pub anchor: Option<Bounds<Pixels>>,
}

#[derive(Clone, Debug)]
pub struct InlineCode {
    pub text: String,
    /// Why it is included: "unsaved edits", "the staged version", ….
    pub why: &'static str,
}

impl AskRequest {
    /// "line 4" or "lines 40–52".
    pub fn lines_label(&self) -> String {
        if self.start == self.end {
            format!("line {}", self.start)
        } else {
            format!("lines {}–{}", self.start, self.end)
        }
    }

    /// The file's name, for the box's heading.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// The request for what is selected in `state` (or the cursor's line),
/// a view of `path`. `why`: why the code must go in the message (the
/// lines on disk are different), if it must.
pub fn request_from(
    state: &Entity<gpui_kit::component::input::EditorState>,
    path: PathBuf,
    why: Option<&'static str>,
    cx: &App,
) -> AskRequest {
    let s = state.read(cx);
    let range = s.selected_range();
    let text = s.text();
    let start = text.offset_to_position(range.start).line + 1;
    let mut end_pos = text.offset_to_position(range.end);
    // A selection ending at the start of a line does not include it.
    if range.end > range.start && end_pos.character == 0 {
        end_pos.line = end_pos.line.saturating_sub(1);
    }
    let end = (end_pos.line + 1).max(start);
    let code = why.map(|why| {
        let value = s.value().to_string();
        let lines: Vec<&str> = value.lines().collect();
        let from = (start as usize).saturating_sub(1).min(lines.len());
        let to = (end as usize).min(lines.len()).max(from);
        InlineCode {
            text: lines.get(from..to).map(|l| l.join("\n")).unwrap_or_default(),
            why,
        }
    });
    AskRequest {
        path,
        start,
        end,
        code,
        anchor: s.range_to_bounds(&range),
    }
}

/// The right-click menu of a code view: Ask Claude…, then the usual
/// editing items. `lsp`: Go to Definition and Code Actions (editor tabs).
pub fn code_menu(
    state: Option<Entity<gpui_kit::component::input::EditorState>>,
    editable: bool,
    lsp: bool,
    blame: Option<bool>,
) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
    use gpui_kit::base::input::{Copy, Cut, GoToDefinition, Paste, SelectAll, ToggleCodeActions};
    move |menu, _, cx| {
        let selected = state
            .as_ref()
            .is_some_and(|s| !s.read(cx).selected_range().is_empty());
        let mut menu = menu
            .menu("Ask Claude…", Box::new(crate::actions::AskClaudeAboutSelection))
            .separator();
        if lsp {
            menu = menu
                .menu("Go to Definition", Box::new(GoToDefinition))
                .menu_with_disabled("Show Code Actions", !editable, Box::new(ToggleCodeActions))
                .separator();
        }
        menu = menu
            .menu_with_disabled("Cut", !editable || !selected, Box::new(Cut))
            .menu_with_disabled("Copy", !selected, Box::new(Copy))
            .menu_with_disabled("Paste", !editable, Box::new(Paste))
            .separator()
            .menu("Select All", Box::new(SelectAll));
        // A file's own tab (not a diff side): History and Blame, which
        // says whether it is showing.
        if let Some(shown) = blame {
            menu = menu
                .separator()
                .menu("Show History", Box::new(crate::actions::ShowFileHistory))
                .menu(if shown { "Hide Blame" } else { "Show Blame" }, Box::new(crate::actions::ToggleBlame));
        }
        menu
    }
}

/// `@path#L10` or `@path#L10-20`, with the path as seen from `cwd`.
pub fn mention(path: &Path, cwd: &Path, start: u32, end: u32) -> String {
    let rel = files::relative_from(path, cwd);
    let rel = rel.display();
    if start == end {
        format!("@{rel}#L{start}")
    } else {
        format!("@{rel}#L{start}-{end}")
    }
}

/// The message typed into a session running in `cwd`. With the code in
/// it, the path is plain text, not an `@` mention: Claude Code would
/// attach those lines as they are on disk, which are different.
pub fn message(request: &AskRequest, cwd: &Path, question: &str) -> String {
    let at = mention(&request.path, cwd, request.start, request.end);
    let question = question.trim();
    match &request.code {
        Some(code) => {
            let rel = files::relative_from(&request.path, cwd);
            let body = code.text.trim_end_matches('\n');
            let mut out = format!(
                "{} {} ({}):\n```\n{body}\n```\n",
                rel.display(),
                request.lines_label(),
                code.why
            );
            out.push_str(question);
            out
        }
        // A trailing space, so typing can go on after the mention.
        None if question.is_empty() => format!("{at} "),
        None => format!("{at} {question}"),
    }
}

/// A session's name cut to fit the picker (an unnamed session is called
/// by its first message).
fn short(name: &str) -> String {
    const MAX: usize = 36;
    if name.chars().count() <= MAX {
        return name.to_owned();
    }
    let mut out: String = name.chars().take(MAX - 1).collect();
    out.push('…');
    out
}

/// Where the question goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskTarget {
    Session(String),
    New,
}

pub enum AskEvent {
    /// Send the question (`send`), or only type it into the prompt.
    Done {
        question: String,
        target: AskTarget,
        send: bool,
    },
    Cancel,
}

pub struct AskBox {
    pub request: AskRequest,
    input: Entity<InputState>,
    /// Live sessions: id and name.
    sessions: Vec<(String, String)>,
    target: AskTarget,
    menu: Entity<MenuState>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<AskEvent> for AskBox {}

impl Focusable for AskBox {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl AskBox {
    pub fn new(
        request: AskRequest,
        sessions: Vec<(String, String)>,
        target: AskTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask about this code…"));
        let menu = cx.new(MenuState::new);
        let subs = vec![
            cx.subscribe_in(&input, window, |this, _, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.done(true, cx);
                }
            }),
            cx.observe(&menu, |_, _, cx| cx.notify()),
        ];
        Self {
            request,
            input,
            sessions,
            target,
            menu,
            focus: cx.focus_handle(),
            _subs: subs,
        }
    }

    fn input_focus(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }

    fn done(&mut self, send: bool, cx: &mut Context<Self>) {
        let question = self.input.read(cx).value().to_string();
        // A new session starts with the question: it needs one.
        if self.target == AskTarget::New && question.trim().is_empty() {
            return;
        }
        // Enter with nothing typed only puts the mention in the prompt.
        let send = send && !question.trim().is_empty();
        cx.emit(AskEvent::Done {
            question,
            target: self.target.clone(),
            send,
        });
    }

    fn target_label(&self) -> String {
        match &self.target {
            // Not "New session": that is what an unnamed session is called.
            AskTarget::New => NEW_LABEL.to_owned(),
            AskTarget::Session(id) => self
                .sessions
                .iter()
                .find(|(s, _)| s == id)
                .map(|(_, name)| short(name))
                .unwrap_or_else(|| "Session".to_owned()),
        }
    }

    fn render_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let sessions = self.sessions.clone();
        let current = self.target.clone();
        DropdownMenu::new("ask-target", &self.menu)
            .trigger(
                Button::new("ask-target-trigger")
                    .ghost()
                    .size(ButtonSize::Sm)
                    .icon(Icon::from(gpui_kit::assets::IconName::ChevronDown))
                    .label(self.target_label()),
            )
            .items(move |_, _| {
                let pick = |target: AskTarget| {
                    let weak = weak.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let target = target.clone();
                        let _ = weak.update(cx, |this, cx| {
                            this.target = target;
                            cx.notify();
                        });
                    }
                };
                let mut items: Vec<MenuEntry> = sessions
                    .iter()
                    .map(|(id, name)| {
                        let target = AskTarget::Session(id.clone());
                        let mut label = short(name);
                        if current == target {
                            label = format!("✓ {label}");
                        }
                        MenuEntry::Item(MenuItem::new(format!("ask-{id}"), label).on_select(pick(target)))
                    })
                    .collect();
                if !items.is_empty() {
                    items.push(MenuEntry::Separator);
                }
                let label = if current == AskTarget::New {
                    format!("✓ {NEW_LABEL}")
                } else {
                    NEW_LABEL.to_owned()
                };
                items.push(MenuEntry::Item(MenuItem::new("ask-new", label).on_select(pick(AskTarget::New))));
                items
            })
    }
}

impl Render for AskBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let heading = format!(
            "Ask Claude about {}, {}",
            self.request.file_name(),
            self.request.lines_label()
        );
        let note = self.request.code.as_ref().map(|code| {
            format!("Not on disk as selected ({}): the code goes in the message.", code.why)
        });
        let new_session = self.target == AskTarget::New;
        let hint = if new_session {
            "↩ Start a session with it"
        } else {
            "↩ Send   ⌥↩ Type it only"
        };
        div()
            .id("ask-claude-box")
            .key_context(ASK_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &AskInsertOnly, _, cx| this.done(false, cx)))
            .on_action(cx.listener(|_, _: &AskCancel, _, cx| cx.emit(AskEvent::Cancel)))
            .w(px(WIDTH))
            .p_2()
            .flex()
            .flex_col()
            .gap_1p5()
            .rounded_lg()
            .border_1()
            .border_color(c.border)
            .bg(c.background)
            .shadow_lg()
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .truncate()
                    .child(SharedString::from(heading)),
            )
            .children(note.map(|n| div().text_xs().text_color(c.muted_foreground).child(n)))
            .child(Input::new(&self.input))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child("To")
                    .child(self.render_picker(cx))
                    .child(div().flex_1())
                    .child(hint),
            )
    }
}

/// The open box in a project window.
pub struct AskOverlay {
    view: Entity<AskBox>,
    /// Where its top left goes (window coordinates): under the selection.
    at: Option<Point<Pixels>>,
    /// What had focus before (the editor), to go back to on Esc.
    return_focus: Option<FocusHandle>,
    _sub: Subscription,
}

impl ProjectWindow {
    /// Open the ask box for `request`, aimed at the shown session (or the
    /// first running one, or a new one).
    pub fn open_ask(&mut self, request: AskRequest, window: &mut Window, cx: &mut Context<Self>) {
        let mut sessions: Vec<(String, String)> = self
            .running
            .iter()
            .filter(|(_, r)| r.is_live())
            .map(|(id, _)| (id.clone(), self.session_name(id)))
            .collect();
        sessions.sort_by_key(|s| s.1.to_lowercase());
        let target = self
            .selected
            .clone()
            .filter(|id| sessions.iter().any(|(s, _)| s == id))
            .or_else(|| sessions.first().map(|(id, _)| id.clone()))
            .map_or(AskTarget::New, AskTarget::Session);
        // Under the selection's last line, from its left edge.
        let at = request.anchor.map(|b| {
            let left = b.origin.x.min(b.origin.x + b.size.width);
            let bottom = b.origin.y.max(b.origin.y + b.size.height);
            point(left, bottom + px(4.))
        });
        let return_focus = window.focused(cx);
        let view = cx.new(|cx| AskBox::new(request, sessions, target, window, cx));
        let sub = cx.subscribe_in(&view, window, |this, _, event: &AskEvent, window, cx| match event {
            AskEvent::Cancel => this.close_ask(true, window, cx),
            AskEvent::Done { question, target, send } => {
                let (question, target, send) = (question.clone(), target.clone(), *send);
                this.finish_ask(&question, target, send, window, cx)
            }
        });
        let handle = view.read(cx).input_focus(cx);
        window.focus(&handle, cx);
        self.ask = Some(AskOverlay {
            view,
            at,
            return_focus,
            _sub: sub,
        });
        cx.notify();
    }

    /// Close the box; `refocus` goes back to where the question came from.
    pub fn close_ask(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(overlay) = self.ask.take()
            && refocus
            && let Some(handle) = overlay.return_focus
        {
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    /// The folder Claude runs in for a session in `worktree` (or the main
    /// folder).
    fn claude_folder(&self, worktree: Option<&str>, cx: &App) -> Option<PathBuf> {
        let main = self.project(cx)?.main_folder;
        Some(match worktree {
            Some(w) => main.join(".claude").join("worktrees").join(w),
            None => main,
        })
    }

    fn finish_ask(&mut self, question: &str, target: AskTarget, send: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlay) = self.ask.as_ref() else {
            return;
        };
        let request = overlay.view.read(cx).request.clone();
        match target {
            AskTarget::Session(id) => {
                let Some((view, worktree)) = self
                    .running
                    .get(&id)
                    .filter(|r| r.is_live())
                    .map(|r| (r.view.clone(), r.worktree.clone()))
                else {
                    self.toast("That session has ended: pick another one.", cx);
                    return;
                };
                let Some(cwd) = self.claude_folder(worktree.as_deref(), cx) else {
                    return;
                };
                let text = message(&request, &cwd, question);
                self.close_ask(false, window, cx);
                view.update(cx, |v, cx| v.paste_text(text, cx));
                if send {
                    let enter = view.downgrade();
                    cx.spawn(async move |_, cx| {
                        cx.background_executor().timer(ENTER_DELAY).await;
                        let _ = enter.update(cx, |v, cx| v.send_text("\r", cx));
                    })
                    .detach();
                }
                self.selected = Some(id);
                self.multi.clear();
                self.tab = Tab::Claude;
                self.show_current(window, cx);
            }
            AskTarget::New => {
                let Some(cwd) = self.claude_folder(None, cx) else {
                    return;
                };
                let text = message(&request, &cwd, question);
                self.close_ask(false, window, cx);
                self.start_new_session(None, None, Some(text), window, cx);
            }
        }
    }

    pub fn render_ask(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let overlay = self.ask.as_ref()?;
        let view = overlay.view.clone();
        // A click anywhere else closes it (the box itself stops the click).
        let backdrop = div()
            .id("ask-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_ask(true, window, cx)),
            );
        let boxed = div()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(view);
        Some(match overlay.at {
            Some(at) => backdrop
                .child(deferred(
                    anchored()
                        .position(at)
                        .snap_to_window_with_margin(px(8.))
                        .child(boxed),
                ))
                .into_any_element(),
            // Not on screen: at the top, centred.
            None => backdrop
                .flex()
                .justify_center()
                .pt(px(60.))
                .child(boxed)
                .into_any_element(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(code: Option<InlineCode>) -> AskRequest {
        AskRequest {
            path: PathBuf::from("/p/app/src/routes.rs"),
            start: 40,
            end: 52,
            code,
            anchor: None,
        }
    }

    #[test]
    fn the_path_is_seen_from_the_session_folder() {
        let r = request(None);
        assert_eq!(message(&r, Path::new("/p/app"), " why? "), "@src/routes.rs#L40-52 why?");
        // A worktree session runs in .claude/worktrees/<name>.
        assert_eq!(
            message(&r, Path::new("/p/app/.claude/worktrees/w1"), "why?"),
            "@../../../src/routes.rs#L40-52 why?"
        );
        // Nothing typed: the mention, ready for more.
        assert_eq!(message(&r, Path::new("/p/app"), ""), "@src/routes.rs#L40-52 ");
        let one = AskRequest { end: 40, ..r };
        assert_eq!(mention(&one.path, Path::new("/p/app"), 40, 40), "@src/routes.rs#L40");
        assert_eq!(one.lines_label(), "line 40");
    }

    #[test]
    fn long_session_names_are_cut() {
        assert_eq!(short("Fix login"), "Fix login");
        let long = "@src/routes.rs#L7 what calls handler_7 and why so often?";
        let cut = short(long);
        assert_eq!(cut.chars().count(), 36);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn code_not_on_disk_goes_in_the_message() {
        let r = request(Some(InlineCode {
            text: "fn a() {}\n".into(),
            why: "unsaved edits",
        }));
        assert_eq!(
            message(&r, Path::new("/p/app"), "what does it do?"),
            "src/routes.rs lines 40–52 (unsaved edits):\n```\nfn a() {}\n```\nwhat does it do?"
        );
        assert_eq!(r.lines_label(), "lines 40–52");
    }
}
