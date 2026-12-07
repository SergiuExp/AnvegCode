//! The project switcher: a dropdown left of the project tabs (⇧⌘P). A
//! filter field on top, then the open projects (every window), a divider,
//! and the recent ones. Typing filters both lists by name and folder.
//!
//! An open project is shown. For a recent one the switcher asks how to
//! open it, depending on where it was (`anveg_core::project_switcher`):
//! back into the window it was closed from (or a new window), its whole
//! closed window (or just it), or here (or a new window).

use anveg_core::project_switcher::{self, Offer};
use gpui_cn::prelude::*;
use gpui_cn::{Input, InputEvent, InputState};
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use uuid::Uuid;

use crate::model::model;
use crate::ui::{Colors, tilde};
use crate::windows::MoveTarget;

/// What the switcher asks its window to do.
pub enum SwitcherEvent {
    /// Show an open project.
    Show(Uuid),
    /// Open a project that isn't open.
    Open { project: Uuid, to: MoveTarget },
    /// Reopen a closed window with all its projects, `front` in front.
    ReopenWindow { window: Uuid, front: Uuid },
    Dismiss,
}

#[derive(Clone)]
struct OpenRow {
    project: Uuid,
    name: String,
    folder: String,
    /// The window's name, when there are several windows.
    window: Option<String>,
    /// In the switcher's own window.
    here: bool,
    /// The tab shown in its window.
    shown: bool,
    attention: bool,
}

#[derive(Clone)]
struct RecentRow {
    project: Uuid,
    name: String,
    folder: String,
    exists: bool,
}

/// A choice in the second step, for a recent project.
#[derive(Clone)]
struct Choice {
    label: String,
    event: fn(Uuid, &Offer, Uuid) -> SwitcherEvent,
}

/// The second step: how to open a recent project.
struct Asking {
    row: RecentRow,
    offer: Offer,
    note: String,
    choices: Vec<Choice>,
}

/// At most this many recent projects are listed before typing.
const RECENT_LIMIT: usize = 30;

pub struct ProjectSwitcher {
    /// The app window the switcher belongs to.
    window_id: Uuid,
    input: Entity<InputState>,
    open: Vec<OpenRow>,
    recent: Vec<RecentRow>,
    selected: usize,
    /// The lists are read again when next drawn. Not straight away: the
    /// switcher is opened (and its filter cleared) while its window is
    /// being updated, and the lists read every window.
    stale: bool,
    asking: Option<Asking>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SwitcherEvent> for ProjectSwitcher {}

impl Focusable for ProjectSwitcher {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.asking {
            Some(_) => self.focus.clone(),
            None => self.input.read(cx).focus_handle(cx),
        }
    }
}

impl ProjectSwitcher {
    pub fn new(window_id: Uuid, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter projects…"));
        let subs = vec![cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => {
                this.selected = 0;
                this.stale = true;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.choose_selected(window, cx),
            _ => {}
        })];
        Self {
            window_id,
            input,
            open: Vec::new(),
            recent: Vec::new(),
            selected: 0,
            stale: true,
            asking: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subs: subs,
        }
    }

    /// The filter field's focus: the popover focuses it as it opens.
    pub fn input_focus(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }

    /// Opened again: an empty filter, the current lists, the list (not a
    /// question) showing.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = None;
        self.selected = 0;
        self.input.update(cx, |i, cx| i.set_value("", window, cx));
        self.stale = true;
        cx.notify();
    }

    /// Read the open and recent projects from the model, filtered.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.stale = false;
        let query = self.input.read(cx).value().to_string();
        let m = model(cx).read(cx);
        let several = m.app_windows.len() > 1;
        let mut open = Vec::new();
        for w in &m.app_windows {
            let Some(view) = w.view.upgrade() else { continue };
            let view = view.read(cx);
            let window_name = several.then(|| view.display_name(cx));
            for (i, p) in view.projects.iter().enumerate() {
                let p = p.read(cx);
                let Some(project) = m.projects.get(p.project_id) else { continue };
                let folder = tilde(&project.main_folder);
                if !project_switcher::matches(&query, &project.name, &folder) {
                    continue;
                }
                open.push(OpenRow {
                    project: p.project_id,
                    name: project.name.clone(),
                    folder,
                    window: window_name.clone(),
                    here: w.id == self.window_id,
                    shown: i == view.active,
                    attention: p.needs_input_count() > 0,
                });
            }
        }
        // This window's projects first, in tab order; then the others.
        open.sort_by_key(|r| !r.here);
        let open_ids: Vec<Uuid> = open_ids(cx);
        let recent: Vec<RecentRow> = m
            .projects
            .recent()
            .into_iter()
            .filter(|p| !open_ids.contains(&p.id))
            .filter_map(|p| {
                let folder = tilde(&p.main_folder);
                project_switcher::matches(&query, &p.name, &folder).then(|| RecentRow {
                    project: p.id,
                    name: p.name.clone(),
                    folder,
                    exists: p.folder_exists(),
                })
            })
            .take(if query.trim().is_empty() { RECENT_LIMIT } else { usize::MAX })
            .collect();
        self.open = open;
        self.recent = recent;
        self.selected = self.selected.min(self.count().saturating_sub(1));
    }

    fn count(&self) -> usize {
        self.open.len() + self.recent.len()
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix;
        // Rows are children 1.. of the list (after the "Open" label), the
        // recent ones after the divider and their label too.
        let child = if ix < self.open.len() { ix + 1 } else { ix + 3 };
        self.scroll.scroll_to_item(child);
        cx.notify();
    }

    fn choose_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(asking) = &self.asking {
            if let Some(first) = asking.choices.first() {
                let event = (first.event)(asking.row.project, &asking.offer, self.window_id);
                cx.emit(event);
            }
            return;
        }
        let ix = self.selected;
        if let Some(row) = self.open.get(ix) {
            cx.emit(SwitcherEvent::Show(row.project));
        } else if let Some(row) = self.recent.get(ix - self.open.len()).cloned() {
            self.ask(row, window, cx);
        }
    }

    /// A recent project: ask how to open it.
    fn ask(&mut self, row: RecentRow, window: &mut Window, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let Some(project) = m.projects.get(row.project) else {
            return;
        };
        let open_windows: Vec<Uuid> = m.app_windows.iter().map(|w| w.id).collect();
        let offer = project_switcher::offer(project, &open_windows, &open_ids(cx), &m.recent_windows, &m.projects);
        let name_of = |id: Uuid| m.projects.get(id).map(|p| p.name.clone()).unwrap_or_default();
        let window_name = |id: Uuid| {
            m.app_window(id)
                .and_then(|w| w.view.upgrade())
                .map(|w| w.read(cx).display_name(cx))
                .unwrap_or_default()
        };
        let (note, choices) = match &offer {
            Offer::AddToWindow(w) => {
                let here = *w == self.window_id;
                let label = if here {
                    "Open in This Window".to_owned()
                } else {
                    format!("Add to “{}”", window_name(*w))
                };
                (
                    if here {
                        "It was last open in this window.".to_owned()
                    } else {
                        format!("It was last open in the window “{}”.", window_name(*w))
                    },
                    vec![
                        Choice {
                            label,
                            event: |p, o, _| match o {
                                Offer::AddToWindow(w) => SwitcherEvent::Open { project: p, to: MoveTarget::Window(*w) },
                                _ => SwitcherEvent::Dismiss,
                            },
                        },
                        new_window_choice(),
                    ],
                )
            }
            Offer::ReopenWindow { others, .. } => {
                let names: Vec<String> = others.iter().map(|id| name_of(*id)).collect();
                (
                    format!("It was closed with its window, together with {}.", join_names(&names)),
                    vec![
                        Choice {
                            label: format!("Open the Whole Window ({} projects)", others.len() + 1),
                            event: |p, o, _| match o {
                                Offer::ReopenWindow { window, .. } => {
                                    SwitcherEvent::ReopenWindow { window: *window, front: p }
                                }
                                _ => SwitcherEvent::Dismiss,
                            },
                        },
                        Choice {
                            label: "Open Just This Project".to_owned(),
                            event: |p, _, here| SwitcherEvent::Open { project: p, to: MoveTarget::Window(here) },
                        },
                    ],
                )
            }
            Offer::Open => (
                String::new(),
                vec![
                    Choice {
                        label: "Open in This Window".to_owned(),
                        event: |p, _, here| SwitcherEvent::Open { project: p, to: MoveTarget::Window(here) },
                    },
                    new_window_choice(),
                ],
            ),
        };
        let choices = if row.exists { choices } else { Vec::new() };
        self.asking = Some(Asking {
            row,
            offer,
            note,
            choices,
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = None;
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.count();
        match event.keystroke.key.as_str() {
            "left" if self.asking.is_some() => self.back(window, cx),
            "enter" if self.asking.is_some() => self.choose_selected(window, cx),
            "down" if self.asking.is_none() && n > 0 => self.select((self.selected + 1).min(n - 1), cx),
            "up" if self.asking.is_none() => self.select(self.selected.saturating_sub(1), cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn row(
        &self,
        ix: usize,
        name: &str,
        folder: &str,
        bold: bool,
        dim: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let c = Colors::of(cx);
        let selected = ix == self.selected;
        div()
            .id(SharedString::from(format!("switch-row-{ix}")))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .when(selected, |el| el.bg(c.selected_row))
            .when(!selected, |el| el.hover(|s| s.bg(c.accent.opacity(0.5))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_sm()
                            .truncate()
                            .when(bold, |el| el.font_weight(FontWeight::SEMIBOLD))
                            .when(dim, |el| el.text_color(c.muted_foreground))
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(c.muted_foreground)
                            .child(folder.to_owned()),
                    ),
            )
    }

    fn render_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let label = |text: &'static str| {
            div()
                .px_2()
                .pt_1()
                .pb_0p5()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.muted_foreground)
                .child(text)
        };
        let attention = c.status(Some(anveg_core::status::SessionStatus::NeedsInput));
        let mut list = div()
            .id("switch-list")
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .max_h(px(380.))
            .overflow_y_scroll()
            .p_1()
            .child(label("Open"));
        for (ix, r) in self.open.clone().into_iter().enumerate() {
            let trailing = div()
                .flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .when_some(attention.filter(|_| r.attention), |el, color| {
                    el.child(div().size(px(7.)).rounded_full().bg(color))
                })
                .children(r.window.clone().map(|w| {
                    div()
                        .max_w(px(120.))
                        .truncate()
                        .px_1p5()
                        .rounded_full()
                        .bg(c.foreground.opacity(0.08))
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(w)
                }))
                .when(r.here && r.shown, |el| {
                    el.child(Icon::from(IconName::Check).size_4().text_color(c.muted_foreground))
                })
                .into_any_element();
            let project = r.project;
            list = list.child(
                self.row(ix, &r.name, &r.folder, r.here && r.shown, false, cx)
                    .child(trailing)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(SwitcherEvent::Show(project)))),
            );
        }
        if self.open.is_empty() {
            list = list.child(
                div().px_2().py_1().text_xs().text_color(c.muted_foreground).child("No open project matches."),
            );
        }
        list = list.child(div().h(px(1.)).my_1().bg(c.border)).child(label("Recent"));
        let base = self.open.len();
        for (i, r) in self.recent.clone().into_iter().enumerate() {
            let ix = base + i;
            let folder = if r.exists { r.folder.clone() } else { format!("{} (missing)", r.folder) };
            let row = r.clone();
            list = list.child(
                self.row(ix, &r.name, &folder, false, !r.exists, cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected = ix;
                        this.ask(row.clone(), window, cx);
                    })),
            );
        }
        if self.recent.is_empty() {
            list = list.child(
                div().px_2().py_1().text_xs().text_color(c.muted_foreground).child("No recent project matches."),
            );
        }
        list.into_any_element()
    }

    fn render_asking(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let Some(asking) = &self.asking else {
            return div().into_any_element();
        };
        let row = asking.row.clone();
        let offer = asking.offer.clone();
        let here = self.window_id;
        let mut body = div()
            .id("switch-asking")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("switch-back")
                            .ghost()
                            .size(ButtonSize::Xs)
                            .icon(Icon::from(IconName::ChevronLeft))
                            .tooltip("Back (Esc)")
                            .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Open “{}”", row.name)),
                    ),
            )
            .child(div().text_xs().truncate().text_color(c.muted_foreground).child(row.folder.clone()));
        if !asking.note.is_empty() {
            body = body.child(div().text_sm().child(asking.note.clone()));
        }
        if !row.exists {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(c.destructive)
                    .child("Its folder is missing, so it can't be opened. It may have been moved or deleted."),
            );
        }
        for (i, choice) in asking.choices.clone().into_iter().enumerate() {
            let offer = offer.clone();
            let project = row.project;
            let mut b = Button::new(SharedString::from(format!("switch-choice-{i}")))
                .size(ButtonSize::Sm)
                .label(choice.label.clone())
                .on_click(cx.listener(move |_, _, _, cx| cx.emit((choice.event)(project, &offer, here))));
            b = if i == 0 { b.primary() } else { b.outline() };
            body = body.child(b);
        }
        body = body.child(
            div()
                .text_xs()
                .text_color(c.muted_foreground)
                .child(if row.exists { "Enter picks the first. Esc goes back." } else { "Esc goes back." }),
        );
        body.into_any_element()
    }
}

fn new_window_choice() -> Choice {
    Choice {
        label: "Open in New Window".to_owned(),
        event: |p, _, _| SwitcherEvent::Open { project: p, to: MoveTarget::NewWindow },
    }
}

/// The projects open in any window.
fn open_ids(cx: &App) -> Vec<Uuid> {
    model(cx).read(cx).windows.iter().map(|w| w.project_id).collect()
}

/// "a", "a and b", "a, b and 2 more".
fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

impl Render for ProjectSwitcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        if self.stale {
            self.refresh(cx);
        }
        let content = if self.asking.is_some() {
            self.render_asking(cx)
        } else {
            self.render_list(cx)
        };
        div()
            .id("project-switcher")
            .w(px(420.))
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.on_key(event, window, cx)))
            // Escape is the popover's Cancel (a key binding, so it comes
            // before key handlers): in the second step it goes back to the
            // list instead of closing.
            .on_action(cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                if this.asking.is_some() {
                    this.back(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .when(self.asking.is_none(), |el| {
                el.child(
                    div().p_1().border_b_1().border_color(c.border).child(
                        Input::new(&self.input)
                            .prefix(Icon::from(IconName::Search).size_4().text_color(c.muted_foreground)),
                    ),
                )
            })
            .child(content)
            .when(self.asking.is_none(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .p_1()
                        .border_t_1()
                        .border_color(c.border)
                        .child(
                            Button::new("switch-open-folder")
                                .ghost()
                                .size(ButtonSize::Sm)
                                .icon(Icon::from(IconName::FolderOpen))
                                .label("Open Project…")
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(SwitcherEvent::Dismiss);
                                    cx.defer(crate::windows::prompt_open_folder);
                                })),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .pr_2()
                                .text_xs()
                                .text_color(c.muted_foreground)
                                .child("↑↓ Enter · Esc"),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::join_names;

    #[test]
    fn names_join_naturally() {
        let n = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(join_names(&n(&["api"])), "api");
        assert_eq!(join_names(&n(&["api", "web"])), "api and web");
        assert_eq!(join_names(&n(&["a", "b", "c"])), "a, b and c");
        assert_eq!(join_names(&n(&["a", "b", "c", "d"])), "a, b and 2 more");
    }
}
