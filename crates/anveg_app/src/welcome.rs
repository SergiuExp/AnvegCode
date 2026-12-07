//! The welcome window: recent projects and Open Project… (build plan, 6.1).
//! Two columns: the app's icon, name and actions on the left; a search
//! field over the recent windows and projects on the right. Typing filters
//! the list and Enter opens the first match.
//! Shown when no project window is open. Closing it (red button or ⌘W)
//! quits the app when no project window is open, as IntelliJ IDEA's
//! welcome screen does; otherwise the app would stay running with no
//! window, which looked like the window had only been minimized.

use std::sync::Arc;

use gpui_cn::prelude::*;
use gpui_cn::{Input, InputEvent, InputState, TitleBar};
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Focusable as _, Context, Entity, Hsla, Image, ImageFormat,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, WindowBounds,
    WindowOptions, div, img, px, size,
};
use uuid::Uuid;

use crate::actions::{CloseWindow, OpenFolder};
use crate::model::{AppModel, model};
use crate::ui::Colors;

pub struct Welcome {
    model: Entity<AppModel>,
    /// Filters the recent windows and projects. Focused when the window
    /// opens, so typing searches and ⌘W reaches the window.
    search: Entity<InputState>,
    icon: Arc<Image>,
    _subscriptions: Vec<Subscription>,
}

/// What Enter in the search field opens: the first match.
enum First {
    Window(Uuid),
    Project(Uuid),
}

/// Open the welcome window (or focus it).
pub fn open(cx: &mut App) {
    let model = model(cx);
    if let Some(handle) = model.read(cx).welcome
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(780.), px(500.)),
            cx,
        ))),
        ..TitleBar::window_options(cx)
    };
    match gpui_kit::open_window(options, cx, |window, cx| {
        let sandbox = crate::model::model(cx).read(cx).paths.is_sandbox();
        window.set_window_title(if sandbox { "Anveg Code (Dev)" } else { "Anveg Code" });
        // The red button.
        window.on_window_should_close(cx, |_, cx| {
            closed_by_user(cx);
            true
        });
        cx.new(|cx| {
            let model = crate::model::model(cx);
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search recent projects"));
            let subscriptions = vec![
                cx.observe(&model, |_, _, cx| cx.notify()),
                cx.subscribe_in(&search, window, |this: &mut Welcome, _, event, _, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => this.open_first(cx),
                    _ => {}
                }),
            ];
            let focus = search.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            Welcome {
                model,
                search,
                icon: Arc::new(Image::from_bytes(
                    ImageFormat::Svg,
                    include_bytes!("../../../assets/icon/AppIcon.svg").to_vec(),
                )),
                _subscriptions: subscriptions,
            }
        })
    }) {
        Ok((handle, _)) => model.update(cx, |m, _| m.welcome = Some(handle)),
        Err(error) => tracing::error!(%error, "could not open the welcome window"),
    }
}

/// The user closed the welcome window: quit if no project is open.
fn closed_by_user(cx: &mut App) {
    // After the window is gone (and outside its own update).
    cx.defer(|cx| {
        let model = model(cx);
        model.update(cx, |m, _| m.welcome = None);
        if model.read(cx).windows.is_empty() {
            tracing::info!("welcome window closed with no project open: quitting");
            crate::request_quit(cx);
        }
    });
}

/// Close the welcome window, if open (a project window opened).
pub fn close(cx: &mut App) {
    let model = model(cx);
    if let Some(handle) = model.update(cx, |m, _| m.welcome.take()) {
        // Deferred: when the project was opened from the welcome window
        // itself, that window is busy handling the click and could not be
        // closed now. Removing it this way does not quit (only the user
        // closing it does).
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        });
    }
}

/// A recent project as the list shows it.
struct RecentProject {
    id: Uuid,
    name: String,
    folder: String,
    exists: bool,
}

/// A closed window as the list shows it.
struct RecentWindowRow {
    id: Uuid,
    label: String,
    names: String,
}

impl Welcome {
    /// The recent windows and projects that match the search.
    fn lists(&self, cx: &App) -> (Vec<RecentWindowRow>, Vec<RecentProject>) {
        let query = self.search.read(cx).value().trim().to_owned();
        let m = self.model.read(cx);
        let windows = m
            .recent_windows
            .listed(&m.projects)
            .map(|w| {
                let (label, _) = crate::menus::recent_window_label(w, cx);
                let names: Vec<String> = w
                    .projects
                    .iter()
                    .filter_map(|p| m.projects.get(p.project_id).map(|p| p.name.clone()))
                    .collect();
                RecentWindowRow {
                    id: w.id,
                    label,
                    names: names.join(" · "),
                }
            })
            .filter(|w| anveg_core::project_switcher::matches(&query, &w.label, &w.names))
            .take(if query.is_empty() { 3 } else { 10 })
            .collect();
        let projects = m
            .projects
            .recent()
            .into_iter()
            .map(|p| RecentProject {
                id: p.id,
                name: p.name.clone(),
                folder: crate::ui::tilde(&p.main_folder),
                exists: p.folder_exists(),
            })
            .filter(|p| anveg_core::project_switcher::matches(&query, &p.name, &p.folder))
            .collect();
        (windows, projects)
    }

    fn open_first(&mut self, cx: &mut Context<Self>) {
        let (windows, projects) = self.lists(cx);
        let first = projects
            .iter()
            .find(|p| p.exists)
            .map(|p| First::Project(p.id))
            .or_else(|| windows.first().map(|w| First::Window(w.id)));
        match first {
            Some(First::Project(id)) => {
                cx.defer(move |cx| crate::windows::open_project(id, None, Vec::new(), cx))
            }
            Some(First::Window(id)) => cx.defer(move |cx| crate::windows::reopen_window(id, None, cx)),
            None => {}
        }
    }

    fn render_left(&self, cx: &App) -> AnyElement {
        let c = Colors::of(cx);
        let m = self.model.read(cx);
        let claude_line: Option<(String, bool)> = match &m.claude {
            None => Some(("Looking for Claude Code…".to_owned(), false)),
            Some(info) if info.path.is_none() || info.version.is_none() => Some((
                "Claude Code was not found. Install it (https://code.claude.com/docs/en/setup), \
                 then restart Anveg Code, or set its path in Settings ▸ Claude."
                    .to_owned(),
                true,
            )),
            Some(info) => info
                .version
                .clone()
                .map(|v| (format!("Claude Code {}", v.trim_end_matches(" (Claude Code)")), false)),
        };
        let action = |id: &'static str, icon: IconName, label: &'static str, keys: Option<&'static str>| {
            div()
                .id(id)
                .h(px(32.))
                .px_3()
                .rounded_md()
                .flex()
                .items_center()
                .gap_2()
                .text_sm()
                .cursor_pointer()
                .hover(|el| el.bg(c.accent.opacity(0.6)))
                .child(Icon::from(icon).size_4().text_color(c.muted_foreground))
                .child(div().flex_1().child(label))
                .when_some(keys, |el, k| el.child(div().text_xs().text_color(c.muted_foreground).child(k)))
        };
        div()
            .w(px(280.))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .px_5()
            .pb_5()
            .bg(c.sidebar)
            .border_r_1()
            .border_color(c.border)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(img(self.icon.clone()).size(px(96.)))
                    .child(div().pt_2().text_2xl().child("Anveg Code"))
                    .when_some(claude_line, |el, (text, warn)| {
                        el.child(
                            div()
                                .text_xs()
                                .text_center()
                                .text_color(if warn { c.destructive } else { c.muted_foreground })
                                .child(text),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        action("welcome-open", IconName::FolderOpen, "Open Project…", Some("⌘O"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenFolder), cx)),
                    )
                    .child(
                        action("welcome-github", IconName::Download, "Open from GitHub…", None)
                            .on_click(|_, _, cx| crate::open_github::open(cx)),
                    )
                    .child(
                        action("welcome-publish", IconName::Upload, "Publish a Folder to GitHub…", None)
                            .on_click(|_, _, cx| crate::windows::prompt_publish_folder(cx)),
                    ),
            )
            .into_any_element()
    }
}

impl Render for Welcome {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let (windows, projects) = self.lists(cx);
        let searching = !self.search.read(cx).value().trim().is_empty();
        let nothing = windows.is_empty() && projects.is_empty();
        let heading = |text: &'static str| {
            div()
                .px_2()
                .pt_2()
                .pb_1()
                .text_xs()
                .text_color(c.muted_foreground)
                .child(text.to_uppercase())
        };
        let mut list = div()
            .id("recents")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_0p5()
            .pb_4();
        if !windows.is_empty() {
            list = list
                .child(heading("Windows"))
                .children(windows.into_iter().map(|w| recent_window_row(w.id, w.label, w.names, &c)));
        }
        if !projects.is_empty() {
            list = list
                .child(heading("Projects"))
                .children(projects.into_iter().map(|p| recent_project_row(p, &c)));
        }
        if nothing {
            list = list.child(
                div()
                    .pt_8()
                    .flex()
                    .justify_center()
                    .text_sm()
                    .text_color(c.muted_foreground)
                    .child(if searching {
                        "No recent projects match."
                    } else {
                        "Projects you open appear here."
                    }),
            );
        }

        div()
            .id("welcome")
            .size_full()
            .flex()
            .flex_col()
            .bg(c.background)
            .text_color(c.foreground)
            .on_action(|_: &CloseWindow, window, cx| {
                window.remove_window();
                closed_by_user(cx);
            })
            .child(TitleBar::new())
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.render_left(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .px_4()
                            .pt_1()
                            .child(
                                div()
                                    .pb_1()
                                    .child(Input::new(&self.search).prefix(Icon::from(IconName::Search))),
                            )
                            .child(list),
                    ),
            )
    }
}

/// A two-letter badge for a project, tinted by its name, as IDEs do.
fn badge(name: &str, size: f32) -> AnyElement {
    let letters: String = name
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    let letters = if letters.is_empty() { "?".to_owned() } else { letters };
    let hash = name.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
    let hue = (hash % 360) as f32 / 360.0;
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded_md()
        .flex()
        .items_center()
        .justify_center()
        .bg(Hsla { h: hue, s: 0.45, l: 0.45, a: 1.0 })
        .text_color(gpui_kit::white())
        .text_xs()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .child(letters)
        .into_any_element()
}

/// A recent project: click to open it.
fn recent_project_row(p: RecentProject, c: &Colors) -> AnyElement {
    let id = p.id;
    div()
        .id(SharedString::from(format!("recent-{id}")))
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .py_1p5()
        .rounded_md()
        .cursor_pointer()
        .hover(|el| el.bg(c.accent.opacity(0.5)))
        .on_click(move |_, _, cx| crate::windows::open_project(id, None, Vec::new(), cx))
        .child(badge(&p.name, 30.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_sm().truncate().child(p.name))
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(if p.exists { c.muted_foreground } else { c.destructive })
                        .child(if p.exists { p.folder } else { format!("{} (missing)", p.folder) }),
                ),
        )
        .child(
            Button::new(SharedString::from(format!("forget-{id}")))
                .ghost()
                .size(ButtonSize::Xs)
                .icon(Icon::from(IconName::Close))
                .tooltip("Remove from list")
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let model = model(cx);
                    model.update(cx, |m, cx| m.update_projects(cx, |p| p.remove(id)));
                }),
        )
        .into_any_element()
}

/// A closed window with several projects: click to reopen it whole.
fn recent_window_row(id: Uuid, label: String, names: String, c: &Colors) -> gpui_kit::AnyElement {
    div()
        .id(SharedString::from(format!("recent-window-{id}")))
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .py_1p5()
        .rounded_md()
        .cursor_pointer()
        .hover(|el| el.bg(c.accent.opacity(0.5)))
        .on_click(move |_, _, cx| crate::windows::reopen_window(id, None, cx))
        .child(
            div()
                .size(px(30.))
                .flex_shrink_0()
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .bg(c.foreground.opacity(0.08))
                .child(Icon::from(IconName::AppWindowMac).size_4().text_color(c.muted_foreground)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_sm().truncate().child(label))
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(names),
                ),
        )
        .child(
            Button::new(SharedString::from(format!("forget-window-{id}")))
                .ghost()
                .size(ButtonSize::Xs)
                .icon(Icon::from(IconName::Close))
                .tooltip("Remove from list")
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let model = model(cx);
                    model.update(cx, |m, cx| m.forget_recent_window(id, cx));
                }),
        )
        .into_any_element()
}
