//! The status bar along the bottom of a project window, under the sidebar
//! and the main area (and under the logs panel when it is open):
//! - the git branch, with commits to push (↑) and to pull (↓);
//! - "Merging" (or Rebasing, …) while one stopped part way;
//! - how many sessions are running, and how many need input;
//! - the newest line of the Git or GitHub log (red when it failed);
//! - Logs and Notes toggles.
//!
//! Each item is a button: the branch shows the Git tab, the counts show
//! the sessions (or the first one waiting), the log line opens its log.

use anveg_core::config::SidebarTab;
use anveg_core::git::ConflictOp;
use anveg_core::status::SessionStatus;
use gpui_cn::prelude::*;
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use crate::project_window::ProjectWindow;
use crate::ui::{Colors, LinesTooltip};

/// The bar's height.
pub const HEIGHT: f32 = 24.;

impl ProjectWindow {
    /// The main repository's branch, and commits ahead and behind.
    fn status_branch(&self, cx: &gpui_kit::App) -> Option<(String, u32, u32)> {
        let store = self.git_store.read(cx);
        let status = store.repos.first()?.status.as_ref()?;
        let b = &status.branch;
        let name = b
            .head
            .clone()
            .or_else(|| b.oid.as_deref().map(|o| o.chars().take(7).collect()))?;
        Some((name, b.ahead, b.behind))
    }

    pub fn render_status_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let running = self.running.values().filter(|r| r.is_live()).count();
        let waiting = self.needs_input_count();
        let attention = c
            .status(Some(SessionStatus::NeedsInput))
            .unwrap_or(c.destructive);
        // Blue while any of them is working, grey when all are idle.
        let any_working = self
            .running
            .values()
            .any(|r| r.is_live() && r.status == SessionStatus::Working);
        let working = if any_working {
            c.status(Some(SessionStatus::Working)).unwrap_or(c.primary)
        } else {
            c.muted_foreground
        };
        let preview = self.logs.read(cx).preview(cx);
        let logs_open = self.logs.read(cx).open;

        // A flat, compact button: the bar's items.
        let item = |id: &str| {
            div()
                .id(SharedString::from(format!("status-{id}")))
                .h_full()
                .px_2()
                .flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .cursor_pointer()
                .hover(|el| el.bg(c.foreground.opacity(0.08)))
        };

        let mut bar = div()
            .flex_none()
            .h(px(HEIGHT))
            .w_full()
            .px_1()
            .flex()
            .items_center()
            .text_xs()
            .text_color(c.muted_foreground)
            .bg(c.sidebar)
            .border_t_1()
            .border_color(c.border);

        if let Some((branch, ahead, behind)) = self.status_branch(cx) {
            let mut tip = format!("Branch {branch}");
            if ahead > 0 {
                tip.push_str(&format!(" · {ahead} to push"));
            }
            if behind > 0 {
                tip.push_str(&format!(" · {behind} to pull"));
            }
            tip.push_str(". Show the Git tab");
            bar = bar.child(
                item("branch")
                    .child(Icon::from(IconName::GitBranch).size_3())
                    .child(div().max_w(px(220.)).truncate().child(branch))
                    .when(ahead > 0, |el| el.child(format!("↑{ahead}")))
                    .when(behind > 0, |el| el.child(format!("↓{behind}")))
                    .tooltip(move |_, cx| LinesTooltip::build(vec![tip.clone()], cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_sidebar_tab(SidebarTab::Git, window, cx)
                    })),
            );
        }
        // A merge, rebase, cherry-pick or revert stopped part way.
        let in_progress = self
            .git_store
            .read(cx)
            .repos
            .iter()
            .find_map(|r| r.in_progress.as_ref().map(|p| p.op));
        if let Some(op) = in_progress {
            let amber = gpui_kit::hsla(38. / 360., 0.92, 0.5, 1.0);
            let label = match op {
                ConflictOp::Merge => "Merging",
                ConflictOp::Rebase => "Rebasing",
                ConflictOp::CherryPick => "Cherry-picking",
                ConflictOp::Revert | ConflictOp::Stash => "Reverting",
            };
            bar = bar.child(
                item("in-progress")
                    .text_color(amber)
                    .child(Icon::from(IconName::GitMergeConflict).size_3())
                    .child(label)
                    .tooltip(|_, cx| {
                        LinesTooltip::build(
                            vec!["Stopped part way: finish or abort it in the Git tab".to_owned()],
                            cx,
                        )
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_sidebar_tab(SidebarTab::Git, window, cx)
                    })),
            );
        }
        if running > 0 {
            bar = bar.child(
                item("running")
                    .child(div().size(px(7.)).rounded_full().bg(working))
                    .child(format!("{running} running"))
                    .tooltip(|_, cx| LinesTooltip::build(vec!["Show the sessions".to_owned()], cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_sidebar_tab(SidebarTab::Sessions, window, cx)
                    })),
            );
        }
        if waiting > 0 {
            bar = bar.child(
                item("waiting")
                    .text_color(attention)
                    .child(div().size(px(7.)).rounded_full().bg(attention))
                    .child(format!("{waiting} needs input"))
                    .tooltip(|_, cx| {
                        LinesTooltip::build(vec!["Show the first session waiting for you".to_owned()], cx)
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        let first = this
                            .running
                            .iter()
                            .find(|(_, r)| r.is_live() && r.status == SessionStatus::NeedsInput)
                            .map(|(id, _)| id.clone());
                        this.show_sidebar_tab(SidebarTab::Sessions, window, cx);
                        if let Some(id) = first {
                            this.click_session(&id, window, cx);
                        }
                    })),
            );
        }

        // The newest log line, while the logs are closed.
        bar = bar.child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .when_some(preview.filter(|_| !logs_open), |el, (tab, text, failed)| {
                    el.child(
                        item("preview")
                            .min_w_0()
                            .flex_shrink(1.)
                            .when(failed, |el| el.text_color(c.destructive))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(format!("{}: {text}", tab.label())),
                            )
                            .tooltip(|_, cx| LinesTooltip::build(vec!["Show the log".to_owned()], cx))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.logs.update(cx, |l, cx| l.click_tab(tab, window, cx));
                            })),
                    )
                }),
        );

        let toggle = |id: &'static str, label: &'static str, icon: IconName, on: bool| {
            item(id)
                .rounded_sm()
                .when(on, |el| el.bg(c.foreground.opacity(0.1)).text_color(c.foreground))
                .child(Icon::from(icon).size_3())
                .child(label)
        };
        bar.child(
            toggle("logs", "Logs", IconName::List, logs_open)
                .tooltip(move |_, cx| {
                    let tip = if logs_open { "Hide the logs (⌥⌘L)" } else { "Show the Git and GitHub logs (⌥⌘L)" };
                    LinesTooltip::build(vec![tip.to_owned()], cx)
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.logs.update(cx, |l, cx| l.toggle(window, cx));
                })),
        )
        .child({
            let open = self.notes_open;
            toggle("notes", "Notes", IconName::FileText, open)
                .tooltip(move |_, cx| {
                    let tip = if open { "Hide Notes (⌘⌥N)" } else { "Show Notes (⌘⌥N)" };
                    LinesTooltip::build(vec![tip.to_owned()], cx)
                })
                .on_click(cx.listener(|this, _, window, cx| this.toggle_notes(window, cx)))
        })
        .into_any_element()
    }
}
