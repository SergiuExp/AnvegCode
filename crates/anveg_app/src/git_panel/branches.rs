//! The Git panel's Branches tab: the local and remote branches, each row
//! with its full name, whether it is the current one, how far it is ahead
//! of / behind its upstream, and its last commit. Clicking a row (or
//! right-clicking it) opens the branch's menu, as IntelliJ IDEA's branch
//! popup does, so nothing happens by accident:
//!
//! - Switch to it, taking uncommitted changes along;
//! - New Branch from it;
//! - Merge it into the current branch (then offer to delete it), or
//!   Rebase the current branch onto it;
//! - Push / Publish it; Rename; Delete (locally, or on the remote).

use gpui_cn::{MenuAnchor, MenuEntry, MenuItem as CnMenuItem};
use gpui_kit::MouseButton;

use anveg_core::git::{Integrated, Switched, split_remote_branch};

use super::*;

/// One thing a branch's menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Switch,
    NewFrom,
    Merge,
    Rebase,
    /// Push the current branch (publishing it without an upstream).
    PushCurrent,
    /// Push another local branch.
    Push,
    Rename,
    Delete,
    DeleteRemote,
    Separator,
}

/// What the menu of `b` offers, in order.
fn actions(b: &Branch) -> Vec<Action> {
    use Action::*;
    if b.remote {
        vec![Switch, Separator, NewFrom, Separator, Merge, Rebase, Separator, DeleteRemote]
    } else if b.current {
        vec![NewFrom, Separator, PushCurrent, Rename]
    } else {
        vec![Switch, Separator, NewFrom, Separator, Merge, Rebase, Separator, Push, Rename, Delete]
    }
}

/// A local branch that has never been pushed, or whose upstream was
/// deleted on the remote: pushing it publishes it.
fn unpublished(b: &Branch) -> bool {
    b.upstream.is_none() || b.upstream_gone
}

/// Whether a push would send anything (or publish the branch).
fn has_to_push(b: &Branch) -> bool {
    unpublished(b) || b.ahead > 0
}

/// Long-lived branches: merging one in doesn't offer to delete it.
fn is_mainline(name: &str) -> bool {
    let short = name.rsplit('/').next().unwrap_or(name);
    matches!(short, "main" | "master" | "develop" | "development" | "trunk")
}

/// After merging `merged` into `current`, offer to delete it unless it is
/// a long-lived branch or what `current` tracks (that merge is a pull).
fn offer_delete(merged: &Branch, current: Option<&Branch>) -> bool {
    !is_mainline(&merged.name)
        && !current.is_some_and(|c| c.upstream.as_deref() == Some(merged.name.as_str()))
}

impl GitPanel {
    fn current_branch(&self) -> Option<&Branch> {
        self.branches.iter().find(|b| b.current && !b.remote)
    }

    /// "the current branch" by name, or "the current commit" when detached.
    fn current_name(&self) -> String {
        self.current_branch()
            .map(|b| b.name.clone())
            .unwrap_or_else(|| "the current commit".into())
    }

    /// The name a remote branch has on its remote ("feature" for
    /// "origin/feature"), with the remote.
    fn on_remote(&self, b: &Branch) -> Option<(String, String)> {
        split_remote_branch(&b.name, &self.remotes)
    }

    fn branch_menu_entries(&self, b: &Branch, cx: &Context<Self>) -> Vec<MenuEntry> {
        let weak = cx.entity().downgrade();
        let current = self.current_name();
        let x = &b.name;
        let local_name = if b.remote {
            self.on_remote(b).map(|(_, n)| n).unwrap_or_else(|| x.clone())
        } else {
            x.clone()
        };
        let mut entries = Vec::new();
        for action in actions(b) {
            let (label, icon, enabled) = match action {
                Action::Separator => {
                    entries.push(MenuEntry::Separator);
                    continue;
                }
                Action::Switch => (format!("Switch to {local_name}"), IconName::ArrowRightLeft, true),
                Action::NewFrom => (format!("New Branch from {x}…"), IconName::GitBranchPlus, true),
                Action::Merge => (format!("Merge {x} into {current}"), IconName::GitMerge, true),
                Action::Rebase => (format!("Rebase {current} onto {x}"), IconName::GitPullRequestArrow, true),
                Action::PushCurrent | Action::Push => (
                    if unpublished(b) { format!("Publish {x}") } else { format!("Push {x}") },
                    IconName::CloudUpload,
                    has_to_push(b) && !self.remotes.is_empty(),
                ),
                Action::Rename => (format!("Rename {x}…"), IconName::PencilLine, true),
                Action::Delete => (format!("Delete {x}…"), IconName::Trash, true),
                Action::DeleteRemote => {
                    let label = match self.on_remote(b) {
                        Some((remote, name)) => format!("Delete {name} on {remote}…"),
                        None => format!("Delete {x}…"),
                    };
                    (label, IconName::Trash, self.on_remote(b).is_some())
                }
            };
            let weak = weak.clone();
            let branch = b.clone();
            let mut item = CnMenuItem::new(format!("branch-{action:?}"), label)
                .icon(icon)
                .disabled(!enabled)
                .on_select(move |window, cx| {
                    let branch = branch.clone();
                    let _ = weak.update(cx, |this, cx| this.branch_action(action, branch, window, cx));
                });
            if matches!(action, Action::Delete | Action::DeleteRemote) {
                item = item.destructive();
            }
            entries.push(MenuEntry::Item(item));
        }
        entries
    }

    fn branch_action(&mut self, action: Action, b: Branch, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Switch => self.switch_branch(b, window, cx),
            Action::NewFrom => self.new_branch(Some(b.name), cx),
            Action::Merge => self.integrate(b, false, window, cx),
            Action::Rebase => self.integrate(b, true, window, cx),
            Action::PushCurrent => self.network_op(NetworkOp::Push { set_upstream: None }, window, cx),
            Action::Push => self.push_branch(&b, window, cx),
            Action::Rename => self.rename_branch(b, cx),
            Action::Delete => self.delete_branch(b, false, cx),
            Action::DeleteRemote => self.confirm_delete_remote(b, cx),
            Action::Separator => {}
        }
    }

    /// Run `op` in the background, then `then` with its result (errors
    /// are reported), then refresh.
    fn run_then<T: Send + 'static>(
        &mut self,
        label: &str,
        op: impl FnOnce(git::Git, PathBuf) -> anyhow::Result<T> + Send + 'static,
        then: impl FnOnce(&mut Self, T, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.repo_root(cx) else {
            return;
        };
        let git = model(cx).read(cx).git();
        self.busy = Some(label.to_owned());
        cx.notify();
        let task = cx.background_spawn({
            let root = root.clone();
            async move { op(git, root) }
        });
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match result {
                    Ok(value) => then(this, value, root, window, cx),
                    Err(e) => this.report(e, cx),
                }
                this.after_change(window, cx);
            });
        }));
    }

    /// Switch, taking uncommitted changes along (through the stash when
    /// git can't carry them itself).
    fn switch_branch(&mut self, b: Branch, window: &mut Window, cx: &mut Context<Self>) {
        let target = if b.remote {
            self.on_remote(&b).map(|(_, n)| n).unwrap_or(b.name)
        } else {
            b.name
        };
        let name = target.clone();
        self.run_then(
            "Switching…",
            move |git, root| git.switch_keeping(&root, &target),
            move |_, switched, root, _, cx| match switched {
                Switched::Done => {}
                Switched::Carried => cx.emit(WorkspaceEvent::Toast(
                    format!("Switched to {name}. Your uncommitted changes came along.").into(),
                )),
                Switched::Clashed(files) => {
                    let prompt = clash_prompt_for(
                        cx.entity().downgrade(),
                        root,
                        files,
                        &format!("Switched to {name}, but some of your changes clash"),
                        &format!(
                            "You are on {name} and your uncommitted changes are back, except where you and {name} changed the same lines"
                        ),
                    );
                    cx.emit(WorkspaceEvent::Prompt(prompt));
                }
            },
            window,
            cx,
        );
    }

    /// Merge `b` into the current branch, or rebase the current branch
    /// onto it. Uncommitted changes are kept.
    fn integrate(&mut self, b: Branch, rebase: bool, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.current_branch().cloned();
        let cur = self.current_name();
        let x = b.name.clone();
        let offer = !rebase && offer_delete(&b, current.as_ref());
        self.run_then(
            if rebase { "Rebasing…" } else { "Merging…" },
            {
                let x = x.clone();
                move |git, root| if rebase { git.rebase_onto(&root, &x) } else { git.merge_branch(&root, &x) }
            },
            move |this, result, root, window, cx| match result {
                Integrated::Done | Integrated::UpToDate if offer => {
                    this.offer_delete_merged(b, &cur, result == Integrated::Done, cx)
                }
                Integrated::Done | Integrated::UpToDate => {
                    let text = match (rebase, result == Integrated::Done) {
                        (false, true) => format!("Merged {x} into {cur}."),
                        (true, true) => format!("Rebased {cur} onto {x}."),
                        (_, false) => format!("{cur} is already up to date with {x}."),
                    };
                    cx.emit(WorkspaceEvent::Toast(text.into()));
                }
                Integrated::Stopped => {
                    let (what, button) = if rebase { ("Rebasing", "Continue") } else { ("Merging", "Commit Merge") };
                    cx.emit(WorkspaceEvent::Prompt(Prompt::message(
                        format!("{what} stopped at conflicts"),
                        format!(
                            "{x} and {cur} changed the same lines. Resolve the files under Conflicts in Git ▸ Changes (click one to merge it), then click {button} in the bar at the top of the panel; Abort there puts everything back as it was.\n\nYour uncommitted changes are put aside until then, and come back when it is finished or aborted."
                        ),
                    )));
                    this.show_view(View::Changes, window, cx);
                }
                Integrated::ChangesClash(files) => {
                    let done = if rebase { format!("{cur} is rebased onto {x}") } else { format!("{x} is merged into {cur}") };
                    let prompt = clash_prompt_for(
                        cx.entity().downgrade(),
                        root,
                        files,
                        if rebase { "Rebased, but some of your changes clash" } else { "Merged, but some of your changes clash" },
                        &format!("{done} and your uncommitted changes are back, except where you and {x} changed the same lines"),
                    );
                    cx.emit(WorkspaceEvent::Prompt(prompt));
                }
            },
            window,
            cx,
        );
    }

    /// "Merged X into C. Delete X?" — a local branch is deleted only when
    /// git agrees it is merged; a remote one is deleted on its remote.
    fn offer_delete_merged(&mut self, b: Branch, current: &str, moved: bool, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let x = b.name.clone();
        let title = if moved { format!("Merged {x} into {current}") } else { format!("{current} already has {x}") };
        let (body, button) = match self.on_remote(&b).filter(|_| b.remote) {
            Some((remote, name)) => (
                format!("Everything on {x} is now in {current}. Delete {name} on {remote}? It is deleted there for everyone."),
                format!("Delete on {remote}"),
            ),
            None => (
                format!("Everything on {x} is now in {current}. Delete the branch {x}? Its commits stay in {current}."),
                format!("Delete {x}"),
            ),
        };
        let prompt = Prompt::new(title, body)
            .button("Keep", ButtonStyle::Outline, |_, _, _| Ok(()))
            .button(button, ButtonStyle::Destructive, move |_, window, cx| {
                let b = b.clone();
                let _ = weak.update(cx, |this, cx| {
                    if b.remote {
                        this.delete_remote(&b, window, cx)
                    } else {
                        this.do_delete(b, false, window, cx)
                    }
                });
                Ok(())
            });
        cx.emit(WorkspaceEvent::Prompt(prompt));
    }

    /// Push a local branch that isn't checked out (publishing it when it
    /// has no upstream).
    fn push_branch(&mut self, b: &Branch, window: &mut Window, cx: &mut Context<Self>) {
        let upstream = b
            .upstream
            .as_deref()
            .filter(|_| !b.upstream_gone)
            .and_then(|u| split_remote_branch(u, &self.remotes));
        let op = match upstream {
            // Pushed to the branch it tracks, whatever its name there.
            Some((remote, name)) => NetworkOp::PushBranch {
                remote,
                branch: if name == b.name { name } else { format!("{}:{name}", b.name) },
                set_upstream: false,
            },
            None => {
                let Some(remote) = self.remotes.iter().find(|r| *r == "origin").or(self.remotes.first()) else {
                    return;
                };
                NetworkOp::PushBranch {
                    remote: remote.clone(),
                    branch: b.name.clone(),
                    set_upstream: true,
                }
            }
        };
        self.network_op(op, window, cx);
    }

    fn confirm_delete_remote(&mut self, b: Branch, cx: &mut Context<Self>) {
        let Some((remote, name)) = self.on_remote(&b) else {
            return;
        };
        let weak = cx.entity().downgrade();
        let prompt = Prompt::new(
            format!("Delete {name} on {remote}?"),
            format!("The branch is deleted on {remote} for everyone who uses it. Local branches are kept."),
        )
        .cancel()
        .button("Delete", ButtonStyle::Destructive, move |_, window, cx| {
            let b = b.clone();
            let _ = weak.update(cx, |this, cx| this.delete_remote(&b, window, cx));
            Ok(())
        });
        cx.emit(WorkspaceEvent::Prompt(prompt));
    }

    fn delete_remote(&mut self, b: &Branch, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((remote, branch)) = self.on_remote(b) {
            self.network_op(NetworkOp::DeleteRemoteBranch { remote, branch }, window, cx);
        }
    }

    fn open_branch_menu(&mut self, b: &Branch, at: gpui_kit::Point<gpui_kit::Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.branch_menu_entries(b, cx);
        self.branch_menu
            .update(cx, |menu, cx| menu.open(entries, MenuAnchor::Point(at), window, cx));
    }

    pub(super) fn render_branches(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let mut list = div().flex().flex_col().child(
            div().flex().items_center().gap_2().px_2().py_1().child(
                Button::new("new-branch")
                    .outline()
                    .size(ButtonSize::Sm)
                    .icon(Icon::from(IconName::GitBranchPlus))
                    .label("New Branch…")
                    .on_click(cx.listener(|this, _, _, cx| this.new_branch(None, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child("Click a branch for its actions"),
            ),
        );
        let now = now_millis();
        for remote in [false, true] {
            let branches: Vec<Branch> = self.branches.iter().filter(|b| b.remote == remote).cloned().collect();
            if branches.is_empty() {
                continue;
            }
            list = list.child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_0p5()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child(if remote { "Remote" } else { "Local" }),
            );
            for (i, b) in branches.into_iter().enumerate() {
                let mut badges = div().flex().flex_none().items_center().gap_1().text_xs();
                if b.current {
                    badges = badges.child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .bg(c.primary.opacity(0.15))
                            .text_color(c.primary)
                            .child("current"),
                    );
                }
                if b.ahead > 0 {
                    badges = badges.child(div().text_color(c.muted_foreground).child(format!("↑{}", b.ahead)));
                }
                if b.behind > 0 {
                    badges = badges.child(div().text_color(c.muted_foreground).child(format!("↓{}", b.behind)));
                }
                if !b.remote && b.upstream.is_some() && b.upstream_gone {
                    badges = badges.child(div().text_color(c.muted_foreground).child("upstream gone"));
                }
                let left = b.clone();
                let right = b.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("br-{remote}-{i}")))
                        .px_2()
                        .py_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .when(b.current, |el| el.bg(c.selected_row))
                        .hover(|el| el.bg(c.accent.opacity(0.5)))
                        .child(
                            Icon::from(IconName::GitBranch)
                                .size_3p5()
                                .text_color(if b.current { c.primary } else { c.muted_foreground }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .text_sm()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .when(b.current, |el| el.font_weight(gpui_kit::FontWeight::SEMIBOLD))
                                                .child(b.name.clone()),
                                        )
                                        .child(badges),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(c.muted_foreground)
                                        .truncate()
                                        .child(format!("{} · {}", relative(b.time * 1000, now), b.subject)),
                                ),
                        )
                        .child(Icon::from(IconName::Ellipsis).size_3p5().text_color(c.muted_foreground))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &gpui_kit::MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.open_branch_menu(&left, ev.position, window, cx);
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &gpui_kit::MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.open_branch_menu(&right, ev.position, window, cx);
                            }),
                        ),
                );
            }
        }
        // The menu's panels are drawn by a context menu around the list
        // (its own right-click opens nothing: the rows open the menu).
        gpui_cn::ContextMenu::new("branch-menu", &self.branch_menu)
            .child(list)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch(name: &str, remote: bool, current: bool, upstream: Option<&str>) -> Branch {
        Branch {
            name: name.into(),
            remote,
            current,
            upstream: upstream.map(str::to_owned),
            sha: String::new(),
            time: 0,
            subject: String::new(),
            ahead: 0,
            behind: 0,
            upstream_gone: false,
        }
    }

    #[test]
    fn menus_and_delete_offers() -> anyhow::Result<()> {
        let current = branch("feature", false, true, Some("origin/feature"));
        assert!(!actions(&current).contains(&Action::Switch));
        assert!(!actions(&current).contains(&Action::Delete));
        assert!(actions(&current).contains(&Action::PushCurrent));
        let other = branch("bugfix/login", false, false, None);
        assert_eq!(actions(&other).first(), Some(&Action::Switch));
        assert!(actions(&other).contains(&Action::Merge) && actions(&other).contains(&Action::Delete));
        let remote = branch("origin/feature", true, false, None);
        assert!(actions(&remote).contains(&Action::DeleteRemote) && !actions(&remote).contains(&Action::Rename));
        // Publishing / pushing.
        assert!(unpublished(&other) && has_to_push(&other));
        let mut pushed = branch("x", false, false, Some("origin/x"));
        assert!(!has_to_push(&pushed));
        pushed.ahead = 2;
        assert!(has_to_push(&pushed));
        pushed.upstream_gone = true;
        assert!(unpublished(&pushed));
        // Delete offers after a merge.
        assert!(offer_delete(&other, Some(&current)));
        assert!(!offer_delete(&branch("main", false, false, None), Some(&current)));
        assert!(!offer_delete(&branch("origin/master", true, false, None), Some(&current)));
        assert!(!offer_delete(&remote, Some(&current)), "merging the upstream is a pull");
        assert!(offer_delete(&branch("origin/topic", true, false, None), None));
        Ok(())
    }
}
