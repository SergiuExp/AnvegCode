//! The right side of a project window and the window's `Render` impl:
//! the tab rows (Claude | Terminal 1 | Terminal 2 | + in the title bar,
//! the open files below), the panes, the
//! "Session ended" overlay, the split view, and the action handlers.

use anveg_core::config::PaneContent;
use gpui_cn::TitleBar;
use gpui_cn::prelude::*;
use gpui_kit::base::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use crate::actions::*;
use crate::project_window::{DraggedSession, Ended, ProjectWindow, Tab};

/// Dragging a document tab onto a pane (Phase 4).
#[derive(Clone, Debug)]
pub struct DraggedDoc {
    pub key: anveg_core::config::DocKey,
    pub title: SharedString,
}

impl gpui_kit::Render for DraggedDoc {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(c.background)
            .border_1()
            .border_color(c.border)
            .text_sm()
            .child(self.title.clone())
    }
}
use crate::ui::Colors;

/// One tab of the strip: its name and, when it can be closed, its ×, as
/// one piece that is filled when it is the one shown.
fn tab_chip(
    id: SharedString,
    active: bool,
    closable: bool,
    c: &Colors,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let (fg, muted) = (c.foreground, c.muted_foreground);
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_0p5()
        .h(px(24.))
        .pl_2()
        .map(|el| if closable { el.pr_0p5() } else { el.pr_2() })
        .rounded_md()
        // The buttons' size, so the tabs and the commands line up.
        .text_size(px(13.))
        .cursor_pointer()
        .when(active, |el| {
            el.bg(fg.opacity(0.10))
                .text_color(fg)
                .font_weight(gpui_kit::FontWeight::MEDIUM)
        })
        .when(!active, |el| {
            el.text_color(muted)
                .hover(|s| s.bg(fg.opacity(0.06)).text_color(fg))
        })
}

/// A row of tabs that scrolls sideways, with a fade at an edge that has
/// more tabs beyond it, so a cut-off tab doesn't run into what is next to
/// the row. (Scroll offsets go from 0 down to -max.)
fn with_fades(
    strip: gpui_kit::Stateful<gpui_kit::Div>,
    scroll: &gpui_kit::ScrollHandle,
    c: &Colors,
) -> gpui_kit::Div {
    let offset = scroll.offset().x;
    let max = scroll.max_offset().x;
    let background = c.background;
    let fade = |left: bool| {
        let clear = gpui_kit::linear_color_stop(background.opacity(0.), 0.);
        let solid = gpui_kit::linear_color_stop(background, 1.);
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(32.))
            .map(|el| if left { el.left_0() } else { el.right_0() })
            .bg(gpui_kit::linear_gradient(if left { 270. } else { 90. }, clear, solid))
    };
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(strip)
        .when(offset < px(-1.), |el| el.child(fade(true)))
        .when(offset > -max + px(1.), |el| el.child(fade(false)))
}

/// What a pane shows.
enum PaneView {
    Session(String),
    Terminal(usize),
    Doc(usize),
}

impl ProjectWindow {
    /// The top row, in the title bar: Claude and the terminals (with "+"),
    /// then the toolbar commands and Split. Files have their own row below
    /// (`render_doc_strip`), so these never scroll out of sight behind them.
    fn render_tab_strip(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        // The children's order (Claude, the terminals, "+") is what
        // `show_current` scrolls by.
        let mut strip = div()
            .id("tab-strip")
            .flex()
            .items_center()
            .gap_1()
            .size_full()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll);
        let claude = self.tab == Tab::Claude;
        strip = strip.child(
            tab_chip("tab-claude".into(), claude, false, &c)
                .child("Claude")
                .tooltip(|_, cx| crate::ui::LinesTooltip::build(vec!["Claude (⌘T)".into()], cx))
                .on_click(cx.listener(|this, _, window, cx| this.show_claude(window, cx))),
        );
        let many = self.terminals.len() > 1;
        for i in 0..self.terminals.len() {
            let label = match &self.terminals[i].label {
                Some(label) => label.to_string(),
                None if many => format!("Terminal {}", i + 1),
                None => "Terminal".to_owned(),
            };
            let active = self.tab == Tab::Terminal(i);
            let closable = many || self.terminals[i].view.is_some();
            strip = strip.child(
                tab_chip(format!("tab-term-{i}").into(), active, closable, &c)
                    .child(div().whitespace_nowrap().child(label))
                    .on_click(cx.listener(move |this, _, window, cx| this.show_terminal(i, window, cx)))
                    .when(closable, |el| {
                        el.child(
                            Button::new(SharedString::from(format!("tab-term-close-{i}")))
                                .ghost()
                                .size(ButtonSize::Xs)
                                .icon(Icon::from(gpui_kit::assets::IconName::Close))
                                .tooltip("Close Terminal")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_terminal(i, window, cx)
                                })),
                        )
                    }),
            );
        }
        strip = strip.child(
            Button::new("tab-new-term")
                .ghost()
                .size(ButtonSize::Xs)
                .icon(Icon::from(gpui_kit::assets::IconName::Plus))
                .tooltip("New Terminal (⌘⇧T)")
                .on_click(cx.listener(|this, _, window, cx| this.new_terminal(window, cx))),
        );
        let strip = with_fades(strip, &self.tab_scroll, &c);
        let commands = self.render_command_buttons(cx);
        div()
            .flex()
            .items_center()
            .size_full()
            .min_w_0()
            .child(strip)
            .child(div().flex_shrink_0().w(px(1.)).h(px(18.)).mx_2().bg(c.border))
            .child(commands)
            .child(
                div().flex_shrink_0().ml_1().child(
                    Button::new("toggle-split")
                        .ghost()
                        .size(ButtonSize::Sm)
                        .label(if self.split.is_some() { "Unsplit" } else { "Split" })
                        .tooltip("Split View (⌘\\)")
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_split(window, cx))),
                ),
            )
            .into_any_element()
    }

    /// The second row: the open files, diffs, commits, pull requests… as
    /// tabs, and a ⌄ list of them all. Shown only while one is open.
    fn render_doc_strip(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.docs.is_empty() {
            return None;
        }
        let c = Colors::of(cx);
        // The children's order (the docs) is what `show_current` scrolls by.
        let mut strip = div()
            .id("doc-strip")
            .flex()
            .items_center()
            .gap_1()
            .size_full()
            .overflow_x_scroll()
            .track_scroll(&self.doc_scroll);
        for i in 0..self.docs.len() {
            let title = self.docs[i].title(cx);
            let dirty = self.docs[i].is_dirty(cx);
            let active = self.tab == Tab::Doc(i);
            let icon = crate::tab_menu::doc_icon(&self.docs[i].key);
            let drag = DraggedDoc {
                key: self.docs[i].key.clone(),
                title: title.clone().into(),
            };
            let (menu_this, menu_key) = (cx.entity().downgrade(), self.docs[i].key.clone());
            let tab = tab_chip(format!("doc-tab-{i}").into(), active, true, &c)
                .max_w(px(240.))
                .on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.show_doc(i, window, cx)))
                .child(
                    Icon::from(icon)
                        .size_3p5()
                        .flex_shrink_0()
                        .mr_0p5()
                        .text_color(if active { c.foreground } else { c.muted_foreground }),
                )
                .child(div().min_w_0().truncate().child(if dirty {
                    format!("● {title}")
                } else {
                    title
                }))
                .child(
                    Button::new(SharedString::from(format!("tab-doc-close-{i}")))
                        .ghost()
                        .size(ButtonSize::Xs)
                        .icon(Icon::from(gpui_kit::assets::IconName::Close))
                        .tooltip("Close Tab (⌘⇧W)")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_doc(i, window, cx)
                        })),
                );
            strip = strip.child(
                gpui_cn::ContextMenu::new(SharedString::from(format!("doc-tab-menu-{i}")), &self.doc_tab_menu)
                    .items(move |_, cx| {
                        let Some(this) = menu_this.upgrade() else {
                            return Vec::new();
                        };
                        this.read(cx).doc_tab_menu(&menu_key, &this)
                    })
                    .child(tab),
            );
        }
        let strip = with_fades(strip, &self.doc_scroll, &c);
        let list_this = cx.entity().downgrade();
        let count = self.docs.len();
        Some(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .h(px(32.))
                .pl_2()
                .pr_1()
                .border_b_1()
                .border_color(c.border)
                .child(strip)
                .child(
                    div().flex_shrink_0().ml_1().child(
                        gpui_cn::DropdownMenu::new("open-files", &self.open_files_menu)
                            .trigger(
                                Button::new("open-files-trigger")
                                    .ghost()
                                    .size(ButtonSize::Xs)
                                    .icon(Icon::from(gpui_kit::assets::IconName::ChevronDown))
                                    .tooltip(if count == 1 {
                                        "1 open tab".to_owned()
                                    } else {
                                        format!("All {count} open tabs")
                                    }),
                            )
                            .items(move |_, cx| {
                                let Some(this) = list_this.upgrade() else {
                                    return Vec::new();
                                };
                                this.read(cx).open_files_menu(&this, cx)
                            }),
                    ),
                )
                .into_any_element(),
        )
    }

    fn main_pane(&self) -> Option<PaneView> {
        match self.tab {
            Tab::Claude => self.selected.clone().map(PaneView::Session),
            Tab::Terminal(i) => Some(PaneView::Terminal(i)),
            Tab::Doc(i) => Some(PaneView::Doc(i)),
        }
    }

    /// The start screen, when no session, terminal or file is shown: the
    /// ways to begin (new, continue the latest, in a worktree) and the
    /// shortcuts worth knowing.
    fn render_start(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let name = self.project_name(cx);
        let latest = self
            .latest_session()
            .map(|s| (s.id.clone(), s.display_name.clone(), s.last_activity));
        let git_repo = self.is_git_repo(cx);
        let now = anveg_core::time::now_millis();
        let shortcut = |keys: &'static str, what: &'static str| {
            div()
                .flex()
                .gap_3()
                .child(div().w(px(110.)).flex_shrink_0().text_color(c.foreground).child(keys))
                .child(div().child(what))
        };
        div()
            .id("start")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                div()
                    .w(px(340.))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_xl().text_color(c.foreground).truncate().child(name))
                    .child(
                        div()
                            .text_sm()
                            .text_color(c.muted_foreground)
                            .pb_2()
                            .child("Start a Claude Code session, or pick one on the left."),
                    )
                    .child(
                        Button::new("main-new")
                            .primary()
                            .size(ButtonSize::Lg)
                            .w_full()
                            .icon(Icon::from(gpui_kit::assets::IconName::Plus))
                            .label("New Session")
                            .child(div().text_xs().opacity(0.7).child("⌘N"))
                            .on_click(cx.listener(|this, _, window, cx| this.begin_new_session(false, window, cx))),
                    )
                    .children(latest.map(|(id, title, last)| {
                        let label: String = title.chars().take(40).collect();
                        let label = if title.chars().count() > 40 { format!("{label}…") } else { label };
                        Button::new("main-continue")
                            .outline()
                            .size(ButtonSize::Lg)
                            .w_full()
                            .icon(Icon::from(gpui_kit::assets::IconName::Play))
                            .label(format!("Continue “{label}”"))
                            .tooltip(format!(
                                "The latest session, active {}",
                                anveg_core::time::relative(last, now)
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| this.click_session(&id, window, cx)))
                    }))
                    .when(git_repo, |el| {
                        el.child(
                            Button::new("main-worktree")
                                .ghost()
                                .size(ButtonSize::Lg)
                                .w_full()
                                .label("New Session in Worktree…")
                                .child(div().text_xs().opacity(0.7).child("⇧⌘N"))
                                .tooltip("Its own branch and folder, so it doesn't touch your working copy")
                                .on_click(cx.listener(|this, _, window, cx| this.begin_new_session(true, window, cx))),
                        )
                    })
                    .child(
                        div()
                            .pt_6()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_xs()
                            .text_color(c.muted_foreground)
                            .child(shortcut("⌘1 … ⌘9", "Open session 1 to 9"))
                            .child(shortcut("⇧⌘[  ⇧⌘]", "Previous / next session"))
                            .child(shortcut("⇧⌘T", "New terminal"))
                            .child(shortcut("⌘P", "Open a file by name"))
                            .child(shortcut("⌥⌘N", "Notes"))
                            .child(shortcut("⌥⌘L", "Git and GitHub logs")),
                    ),
            )
            .into_any_element()
    }

    fn render_pane(
        &mut self,
        pane: Option<PaneView>,
        is_split: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = Colors::of(cx);
        let body: AnyElement = match pane {
            None => self.render_start(cx),
            Some(PaneView::Session(id)) => self.render_session_pane(&id, is_split, cx),
            Some(PaneView::Terminal(i)) => self.render_terminal_pane(i, cx),
            Some(PaneView::Doc(i)) => match self.docs.get(i).and_then(|d| d.view.clone()) {
                Some(view) => view.element(),
                None => div().into_any_element(),
            },
        };
        let header = is_split.then(|| {
            let title = match &self.split {
                Some(PaneContent::Session { session_id }) => self.session_name(session_id),
                Some(PaneContent::Terminal { index }) => format!("Terminal {}", index + 1),
                Some(PaneContent::Doc { doc }) => self
                    .doc_index(doc)
                    .map(|i| self.docs[i].title(cx))
                    .unwrap_or_default(),
                None => String::new(),
            };
            div()
                .h(px(28.))
                .px_2()
                .flex()
                .items_center()
                .gap_1()
                .border_b_1()
                .border_color(c.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(title),
                )
                .child(
                    Button::new("close-split")
                        .ghost()
                        .size(ButtonSize::Sm)
                        .icon(Icon::from(gpui_kit::assets::IconName::Close))
                        .tooltip("Close Split")
                        .on_click(cx.listener(|this, _, window, cx| this.close_split(window, cx))),
                )
        });
        let drop_color = c.primary.opacity(0.15);
        div()
            .id(if is_split { "pane-split" } else { "pane-main" })
            .size_full()
            .flex()
            .flex_col()
            .children(header)
            .child(div().flex_1().min_h_0().relative().child(body))
            .drag_over::<DraggedSession>(move |style, _, _, _| style.bg(drop_color))
            .drag_over::<DraggedDoc>(move |style, _, _, _| style.bg(drop_color))
            .on_drop(cx.listener(move |this, dragged: &DraggedDoc, window, cx| {
                let Some(i) = this.doc_index(&dragged.key) else {
                    return;
                };
                if is_split {
                    this.ensure_doc_view(i, window, cx);
                    this.split = Some(PaneContent::Doc {
                        doc: dragged.key.clone(),
                    });
                    if this.tab == Tab::Doc(i) {
                        this.tab = Tab::Claude;
                    }
                    this.show_current(window, cx);
                } else {
                    this.show_doc(i, window, cx);
                }
            }))
            .on_drop(
                cx.listener(move |this, dragged: &DraggedSession, window, cx| {
                    if is_split {
                        this.show_in_split(&dragged.id, window, cx);
                    } else {
                        this.click_session(&dragged.id, window, cx);
                    }
                }),
            )
            .into_any_element()
    }

    fn render_session_pane(&mut self, id: &str, is_split: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let Some(running) = self.running.get(id) else {
            let looking = self.model.read(cx).claude.is_none();
            let starting = self.starting.contains(id);
            let id = id.to_owned();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .gap_2()
                .items_center()
                .justify_center()
                .text_color(c.muted_foreground)
                .child(if looking {
                    "Looking for Claude Code…"
                } else if starting {
                    "Starting…"
                } else {
                    "This session is not running."
                })
                .when(!looking && !starting, |el| {
                    el.child(
                        Button::new("resume-idle")
                            .primary()
                            .label("Resume")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_session(&id, window, cx)
                            })),
                    )
                })
                .into_any_element();
        };
        let view = running.view.clone();
        let ended = running.ended.clone();
        let toolbar = self.render_session_toolbar(id, is_split, cx);
        let id = id.to_owned();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(view)
                    .when_some(ended, |el, ended| {
                        el.child(self.ended_overlay(
                            "Session ended",
                            &ended,
                            "Resume",
                            cx.listener(move |this, _, window, cx| {
                                this.open_session(&id, window, cx)
                            }),
                            cx,
                        ))
                    }),
            )
            .into_any_element()
    }

    fn render_terminal_pane(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(slot) = self.terminals.get(i) else {
            return div().into_any_element();
        };
        let Some(view) = slot.view.clone() else {
            return div().into_any_element();
        };
        let ended = slot.ended.clone();
        div()
            .size_full()
            .relative()
            .child(view)
            .when_some(ended, |el, ended| {
                el.child(self.ended_overlay(
                    "Process exited",
                    &ended,
                    "Restart",
                    cx.listener(move |this, _, window, cx| this.restart_terminal(i, window, cx)),
                    cx,
                ))
            })
            .into_any_element()
    }

    fn ended_overlay(
        &self,
        title: &str,
        ended: &Ended,
        button: &'static str,
        on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = Colors::of(cx);
        let detail = match ended {
            Ended::Exited(info) => match (&info.code, &info.signal) {
                (Some(0), _) => None,
                (Some(code), _) => Some(format!("Exit code {code}")),
                (None, Some(signal)) => Some(format!("Ended by {signal}")),
                (None, None) => None,
            },
            Ended::Failed(message) => Some(message.to_string()),
            Ended::Stopped => Some("Stopped".to_owned()),
        };
        let title = title.to_owned();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(c.background.opacity(0.55))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(c.border)
                    .bg(c.background)
                    .text_color(c.foreground)
                    .child(div().text_lg().child(title))
                    .when_some(detail, |el, d| {
                        el.child(div().text_sm().text_color(c.muted_foreground).child(d))
                    })
                    .child(
                        Button::new("ended-action")
                            .primary()
                            .label(button)
                            .on_click(on_click),
                    ),
            )
            .into_any_element()
    }

    fn render_banner(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.folder_missing(cx) {
            return None;
        }
        let c = Colors::of(cx);
        let folder = self
            .project(cx)
            .map(|p| p.main_folder.display().to_string())
            .unwrap_or_default();
        Some(
            div()
                .px_3()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .bg(c.destructive.opacity(0.15))
                .text_sm()
                .text_color(c.foreground)
                .child(
                    div()
                        .flex_1()
                        .child(format!("The project folder {folder} no longer exists.")),
                )
                .child(
                    Button::new("banner-locate")
                        .outline()
                        .size(ButtonSize::Sm)
                        .label("Locate…")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.prompt_locate(window, cx)),
                        ),
                )
                .child(
                    Button::new("banner-remove")
                        .destructive()
                        .size(ButtonSize::Sm)
                        .label("Remove Project")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.remove_project(window, cx)),
                        ),
                )
                .into_any_element(),
        )
    }

    fn prompt_locate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Locate".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |this, window, cx| this.locate_folder(path, window, cx));
            }
        })
        .detach();
    }

    fn remove_project(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let id = self.project_id;
        self.stop_all(cx);
        self.model
            .update(cx, |m, cx| m.update_projects(cx, |p| p.remove(id)));
        cx.emit(crate::project_window::ProjectWindowEvent::Close);
    }

    fn render_right(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let main_pane = self.main_pane();
        let main = self.render_pane(main_pane, false, cx);
        let Some(split) = self.split.clone() else {
            return main;
        };
        let split_view = match split {
            PaneContent::Session { session_id } => PaneView::Session(session_id),
            PaneContent::Terminal { index } => PaneView::Terminal(index),
            PaneContent::Doc { doc } => match self.doc_index(&doc) {
                Some(i) => PaneView::Doc(i),
                None => return main,
            },
        };
        let second = self.render_pane(Some(split_view), true, cx);
        let ratio = self.split_ratio;
        h_resizable("split")
            .with_state(&self.split_state)
            .child(
                resizable_panel()
                    .size(px(ratio * 1000.))
                    .size_range(px(200.)..px(4000.))
                    .child(main),
            )
            .child(
                resizable_panel()
                    .size(px((1.0 - ratio) * 1000.))
                    .size_range(px(200.)..px(4000.))
                    .child(second),
            )
            .into_any_element()
    }
}

impl Render for ProjectWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let sidebar_tabs = self.render_sidebar_tabs(cx);
        let sidebar = self.render_sidebar_body(window, cx);
        let quick_open = self.quick_open.clone();
        let find = self.find.clone().filter(|_| self.find_open);
        let tabs = self.render_tab_strip(cx);
        let doc_tabs = self.render_doc_strip(cx);
        let banner = self.render_banner(cx);
        let right = self.render_right(cx);
        let right = self.with_notes(right);
        let status_bar = self.render_status_bar(cx);
        let dialog = self.render_dialog(window, cx);
        let ask = self.render_ask(cx);
        let toast = self.toast.clone();
        let sidebar_width = self.sidebar_width;
        let logs = self.logs.clone();
        let logs_open = logs.read(cx).open;
        let logs_height = self.logs_height;

        div()
            .id("project-window")
            .size_full()
            .flex()
            .flex_col()
            .bg(c.background)
            .text_color(c.foreground)
            // A click that nothing inside claims (blank space, a tab, the
            // start screen) focuses the nearest tracked handle. Without one
            // here that was gpui-cn's root surface, outside this view, and
            // then none of the window's shortcuts or menu items (⌘F, ⌘N…)
            // reached it until something inside was clicked.
            .track_focus(&self.fallback_focus)
            .on_action(cx.listener(|this, _: &NewSession, window, cx| {
                this.begin_new_session(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewSessionInWorktree, window, cx| {
                this.begin_new_session(true, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &NewTerminal, window, cx| this.new_terminal(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleTab, window, cx| this.toggle_tab(window, cx)))
            .on_action(
                cx.listener(|this, _: &ToggleSplit, window, cx| this.toggle_split(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &NextSession, window, cx| this.step_session(1, window, cx)),
            )
            .on_action(cx.listener(|this, _: &PreviousSession, window, cx| {
                this.step_session(-1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusFilter, window, cx| {
                // The filter is on the Sessions tab: show it first, or the
                // focus goes to a box that isn't there.
                this.show_sidebar_tab(anveg_core::config::SidebarTab::Sessions, window, cx);
                let handle = this.filter.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }))
            .on_action(cx.listener(|this, _: &Find, window, cx| this.find_here(false, window, cx)))
            .on_action(cx.listener(|this, _: &FindReplace, window, cx| this.find_here(true, window, cx)))
            .on_action(cx.listener(|this, _: &RenameSession, window, cx| {
                if let Some(id) = this.selected.clone() {
                    this.begin_rename(&id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &StopSession, window, cx| {
                let ids = this.targets(None);
                this.stop_sessions(&ids, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteSession, _, cx| this.begin_delete(None, cx)))
            .on_action(cx.listener(|this, _: &ForkSession, window, cx| {
                if let Some(id) = this.selected.clone() {
                    this.fork_session(&id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CopySessionId, _, cx| this.copy_session_id(None, cx)))
            .on_action(
                cx.listener(|this, _: &RevealTranscript, _, cx| this.reveal_transcript(None, cx)),
            )
            .on_action(cx.listener(|this, _: &ProjectSettings, window, cx| {
                this.begin_project_settings(window, cx)
            }))
            .on_action(cx.listener(|this, _: &QuickOpen, window, cx| this.quick_open(window, cx)))
            .on_action(cx.listener(|this, _: &FindInFiles, window, cx| {
                this.show_find(anveg_core::search::Mode::Contents, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FindFileName, window, cx| {
                this.show_find(anveg_core::search::Mode::Names, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleNotes, window, cx| this.toggle_notes(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleLogs, window, cx| {
                this.logs.update(cx, |l, cx| l.toggle(window, cx));
            }))
            .on_action(cx.listener(|this, _: &PublishToGitHub, window, cx| {
                this.open_doc(anveg_core::config::DocKey::PublishToGitHub, window, cx)
            }))
            .on_action(cx.listener(|this, _: &EditToolbarCommands, window, cx| {
                this.open_doc(anveg_core::config::DocKey::Commands, window, cx)
            }))
            .on_action(cx.listener(|this, action: &RunProjectCommand, window, cx| {
                let id = this.project(cx).and_then(|p| {
                    p.commands
                        .into_iter()
                        .find(|c| c.shortcut == action.shortcut)
                        .map(|c| c.id)
                });
                match id {
                    Some(id) => this.run_project_command(&id, window, cx),
                    // Not this project's shortcut: let the key through.
                    None => cx.propagate(),
                }
            }))
            .on_action(cx.listener(|this, _: &SaveAll, window, cx| this.save_all(window, cx)))
            .on_action(cx.listener(|this, _: &SaveFile, window, cx| {
                // The editor handles ⌘S when it has focus; this is the menu.
                if let Tab::Doc(i) = this.tab
                    && let Some(e) = this.docs.get(i).and_then(|d| d.editor(cx))
                {
                    e.update(cx, |e, cx| e.save(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| match this.tab {
                Tab::Doc(i) => this.close_doc(i, window, cx),
                Tab::Terminal(i) => this.close_terminal(i, window, cx),
                Tab::Claude => {}
            }))
            .on_action(cx.listener(|this, _: &ShowSessions, window, cx| {
                this.show_sidebar_tab(anveg_core::config::SidebarTab::Sessions, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowFiles, window, cx| {
                this.show_sidebar_tab(anveg_core::config::SidebarTab::Files, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowGit, window, cx| {
                this.show_sidebar_tab(anveg_core::config::SidebarTab::Git, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowGitHub, window, cx| {
                this.show_sidebar_tab(anveg_core::config::SidebarTab::GitHub, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenSession1, w, cx| this.open_nth(0, w, cx)))
            .on_action(cx.listener(|this, _: &OpenSession2, w, cx| this.open_nth(1, w, cx)))
            .on_action(cx.listener(|this, _: &OpenSession3, w, cx| this.open_nth(2, w, cx)))
            .on_action(cx.listener(|this, _: &OpenSession4, w, cx| this.open_nth(3, w, cx)))
            .on_action(cx.listener(|this, _: &OpenSession5, w, cx| this.open_nth(4, w, cx)))
            .on_action(cx.listener(|this, _: &OpenSession6, w, cx| this.open_nth(5, w, cx)))
            .on_action(cx.listener(|this, _: &OpenSession7, w, cx| this.open_nth(6, w, cx)))
            .on_action(cx.listener(|this, _: &OpenSession8, w, cx| this.open_nth(7, w, cx)))
            .on_action(cx.listener(|this, _: &OpenSession9, w, cx| this.open_nth(8, w, cx)))
            .map(|el| {
                let main = h_resizable("sidebar-split")
                    .with_state(&self.sidebar_state)
                    .child(
                        resizable_panel()
                            .size(px(sidebar_width))
                            .size_range(px(180.)..px(520.))
                            .child(
                                div()
                                    .size_full()
                                    .flex()
                                    .flex_col()
                                    .border_r_1()
                                    .border_color(c.border)
                                    // The window buttons are in the project
                                    // tabs row above: the sidebar's tabs go on
                                    // one line with the right side's.
                                    .child(TitleBar::new().inset(false).child(sidebar_tabs))
                                    .child(div().flex_1().min_h_0().child(sidebar)),
                            ),
                    )
                    .child(
                        resizable_panel().child(
                            div()
                                .size_full()
                                .flex()
                                .flex_col()
                                .child(TitleBar::new().inset(false).child(tabs))
                                .children(doc_tabs)
                                .children(banner)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .flex()
                                        .child(div().flex_1().min_w_0().h_full().child(right)),
                                ),
                        ),
                    );
                if logs_open {
                    // The logs panel along the bottom, under the sidebar
                    // and the main area; drag its top edge to resize it.
                    el.child(
                        div().flex_1().min_h_0().child(
                            v_resizable("logs-split")
                                .with_state(&self.logs_state)
                                .child(resizable_panel().child(main))
                                .child(
                                    resizable_panel()
                                        .size(px(logs_height))
                                        .size_range(px(80.)..px(1200.))
                                        .child(logs),
                                ),
                        ),
                    )
                    .child(status_bar)
                } else {
                    // Closed, the logs show only as the status bar's
                    // newest line and its Logs toggle.
                    el.child(div().flex_1().min_h_0().child(main)).child(status_bar)
                }
            })
            .when_some(toast, |el, text| {
                el.child(
                    div()
                        .absolute()
                        .bottom_4()
                        .right_4()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .border_1()
                        .border_color(c.border)
                        .bg(c.background)
                        .text_sm()
                        .child(text),
                )
            })
            .when_some(quick_open, |el, view| {
                el.child(
                    div()
                        .id("quick-open-backdrop")
                        .absolute()
                        .inset_0()
                        .flex()
                        .justify_center()
                        .pt(px(60.))
                        .on_mouse_down(
                            gpui_kit::MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.close_quick_open(window, cx)),
                        )
                        .child(
                            div()
                                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation()
                                })
                                .child(view),
                        ),
                )
            })
            .when_some(find, |el, view| {
                el.child(
                    div()
                        .id("find-backdrop")
                        .absolute()
                        .inset_0()
                        // Nothing behind it reacts to the pointer (the
                        // editor's hover popups).
                        .occlude()
                        .flex()
                        .justify_center()
                        .pt(px(48.))
                        .bg(gpui_kit::hsla(0., 0., 0., 0.12))
                        .on_mouse_down(
                            gpui_kit::MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.close_find(window, cx)),
                        )
                        .child(
                            div()
                                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation()
                                })
                                .child(view),
                        ),
                )
            })
            .children(ask)
            .children(dialog)
    }
}
