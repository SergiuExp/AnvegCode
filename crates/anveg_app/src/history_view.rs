//! Show History, as in IntelliJ: the commits that changed a file or a
//! folder, newest first, and the selected commit's change to it beside
//! them. A file's history follows renames.
//!
//! **Get** puts the file or folder on disk as it was in a commit without
//! touching git: the index, the branch and the history stay as they are,
//! so the result shows as changes to commit or roll back. A folder comes
//! back whole: files from then are written or brought back, and files in
//! git now that weren't there then go; files not in git are left alone. A
//! copy of every file overwritten or removed goes to the Trash first
//! ([`anveg_core::git::Git::get_revision`]).

use std::ops::Range;
use std::path::PathBuf;

use anveg_core::config::DocKey;
use anveg_core::git::{PathCommit, RevisionPlan};
use anveg_core::time::{now_millis, relative};
use gpui_cn::prelude::*;
use gpui_cn::{ContextMenu, MenuEntry, MenuItem as CnMenuItem, MenuState};
use gpui_kit::assets::IconName;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render, ScrollStrategy,
    SharedString, Styled as _, Subscription, Task, UniformListScrollHandle, Window,
    div, px, uniform_list,
};

use crate::diff_view::{DiffSource, DiffView};
use crate::model::model;
use crate::ui::Colors;
use crate::workspace::{ButtonStyle, Prompt, WorkspaceEvent};

/// How many commits the list loads.
pub const LIMIT: usize = 1000;
/// The commit list's width.
const LIST_WIDTH: f32 = 320.;
const ROW: f32 = 44.;
/// How many names the Get question lists.
const LISTED: usize = 8;

/// A Get the user confirmed, for the project window to carry out (it
/// saves open editors first, so no pending autosave lands afterwards).
#[derive(Clone, Debug)]
pub struct GetRevision {
    pub repo: PathBuf,
    pub sha: String,
    pub short: String,
    /// What is put back, relative to the repository ("." for all of it).
    pub path: String,
    /// The file's name in that commit, when it had another one then.
    pub from: Option<String>,
    /// How the toast names it.
    pub name: String,
}

pub struct HistoryView {
    repo: PathBuf,
    /// Relative to the repository; "." for the whole repository.
    path: String,
    folder: bool,
    commits: Vec<PathCommit>,
    selected: Option<usize>,
    diff: Option<Entity<DiffView>>,
    loading: bool,
    error: Option<SharedString>,
    /// HEAD when the list was loaded: a refresh reloads only once it moves.
    head: Option<String>,
    busy: bool,
    /// A commit to select once the list is loaded (from blame).
    wanted: Option<String>,
    scroll: UniformListScrollHandle,
    menu: Entity<MenuState>,
    focus: FocusHandle,
    _diff_sub: Option<Subscription>,
    _menu_sub: Subscription,
    _task: Option<Task<()>>,
}

impl EventEmitter<WorkspaceEvent> for HistoryView {}

impl Focusable for HistoryView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl HistoryView {
    pub fn new(
        repo: PathBuf,
        path: String,
        folder: bool,
        head: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let menu = cx.new(MenuState::new);
        let menu_sub = cx.observe(&menu, |_, _, cx| cx.notify());
        let mut this = Self {
            repo,
            path,
            folder,
            commits: Vec::new(),
            selected: None,
            diff: None,
            loading: true,
            error: None,
            head,
            busy: false,
            wanted: None,
            scroll: UniformListScrollHandle::new(),
            menu,
            focus: cx.focus_handle(),
            _diff_sub: None,
            _menu_sub: menu_sub,
            _task: None,
        };
        this.load(window, cx);
        this
    }

    pub fn repo(&self) -> &std::path::Path {
        &self.repo
    }

    /// What the history is of: the file's or folder's name, or the
    /// repository's.
    pub fn name(&self) -> String {
        name_of(&self.repo, &self.path)
    }

    /// After a git refresh: load the list again if HEAD moved (a commit,
    /// a pull, a switch).
    pub fn head_changed(&mut self, head: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if head != self.head {
            self.head = head;
            self.load(window, cx);
        }
    }

    /// Select commit `sha`: now, or once the list has loaded.
    pub fn select_sha(&mut self, sha: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            self.wanted = Some(sha);
            return;
        }
        match self.commits.iter().position(|c| c.commit.sha == sha) {
            Some(i) => self.select(i, window, cx),
            None => {
                let short = sha.get(..7).unwrap_or(&sha);
                cx.emit(WorkspaceEvent::Toast(
                    format!("Commit {short} is not in the first {LIMIT} commits of this history.").into(),
                ));
            }
        }
    }

    /// The diff layout setting changed.
    pub fn set_split(&mut self, split: bool, cx: &mut Context<Self>) {
        if let Some(d) = &self.diff {
            d.update(cx, |d, cx| d.set_split(split, cx));
        }
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (repo, path, file) = (self.repo.clone(), self.path.clone(), !self.folder);
        let git = model(cx).read(cx).git();
        let task = cx.background_spawn(async move { git.path_log(&repo, &path, file, LIMIT) });
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.loading = false;
                match result {
                    Ok(commits) => {
                        this.error = None;
                        let shown = this.selected_commit().map(|c| c.commit.sha.clone());
                        this.commits = commits;
                        let keep = shown.and_then(|sha| this.commits.iter().position(|c| c.commit.sha == sha));
                        if let Some(sha) = this.wanted.take() {
                            // Loaded now: the list isn't, so this selects.
                            this.loading = false;
                            this.select_sha(sha, window, cx);
                            if this.selected.is_some() {
                                cx.notify();
                                return;
                            }
                        }
                        match keep {
                            // The same commit: keep its diff as it is.
                            Some(i) => this.selected = Some(i),
                            None if this.commits.is_empty() => {
                                this.selected = None;
                                this.diff = None;
                                this._diff_sub = None;
                            }
                            None => this.select(0, window, cx),
                        }
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            });
        }));
    }

    fn selected_commit(&self) -> Option<&PathCommit> {
        self.commits.get(self.selected?)
    }

    /// The paths the selected commit's diff is limited to: the folder, or
    /// the file under its name then (and its old name, for a rename).
    fn diff_paths(&self, commit: &PathCommit) -> Vec<String> {
        if self.folder {
            return vec![self.path.clone()];
        }
        match commit.file() {
            Some(change) => change.old_path.iter().cloned().chain([change.path.clone()]).collect(),
            None => vec![self.path.clone()],
        }
    }

    fn select(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(commit) = self.commits.get(i) else {
            return;
        };
        if self.selected == Some(i) && self.diff.is_some() {
            return;
        }
        self.selected = Some(i);
        let source = DiffSource::CommitPaths {
            repo: self.repo.clone(),
            sha: commit.commit.sha.clone(),
            paths: self.diff_paths(commit),
        };
        let diff = cx.new(|cx| DiffView::new(source, window, cx));
        // Opening a file at a line, the layout switch, prompts: the
        // project window's business.
        self._diff_sub = Some(cx.subscribe(&diff, |_, _, event: &WorkspaceEvent, cx| cx.emit(event.clone())));
        self.diff = Some(diff);
        self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        if m.platform || m.control || m.alt || m.function || self.commits.is_empty() {
            return;
        }
        let last = self.commits.len() - 1;
        let at = self.selected.unwrap_or(0);
        let to = match event.keystroke.key.as_str() {
            "down" => (at + 1).min(last),
            "up" => at.saturating_sub(1),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        self.select(to, window, cx);
        cx.stop_propagation();
    }

    /// Why Get can't be used on commit `i`, if it can't.
    fn get_blocked(&self, i: usize) -> Option<&'static str> {
        let commit = self.commits.get(i)?;
        (!self.folder && commit.file().is_some_and(|c| c.status == 'D'))
            .then_some("The file was deleted in this commit")
    }

    /// Get…: work out what it would change, then ask.
    fn get(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(commit) = self.commits.get(i).cloned() else {
            return;
        };
        if self.get_blocked(i).is_some() || self.busy {
            return;
        }
        let from = if self.folder {
            None
        } else {
            commit.file().map(|c| c.path.clone()).filter(|p| *p != self.path)
        };
        let request = GetRevision {
            repo: self.repo.clone(),
            sha: commit.commit.sha.clone(),
            short: commit.commit.short.clone(),
            path: self.path.clone(),
            from,
            name: self.name(),
        };
        let git = model(cx).read(cx).git();
        let r = request.clone();
        let task =
            cx.background_spawn(async move { git.revision_plan(&r.repo, &r.sha, &r.path, r.from.as_deref()) });
        self.busy = true;
        cx.notify();
        let folder = self.folder;
        self._task = Some(cx.spawn(async move |this, cx| {
            let plan = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                cx.notify();
                let plan = match plan {
                    Ok(plan) => plan,
                    Err(e) => {
                        cx.emit(WorkspaceEvent::Prompt(Prompt::message("Could not read the commit", format!("{e:#}"))));
                        return;
                    }
                };
                if plan.is_empty() {
                    let toast = format!("{} is already as in {}.", request.name, request.short);
                    cx.emit(WorkspaceEvent::Toast(toast.into()));
                    return;
                }
                let title = format!("Get {} from {}?", request.name, request.short);
                let body = question(&request, &commit, &plan, folder);
                let weak = cx.entity().downgrade();
                let prompt = Prompt::new(title, body).cancel().button("Get", ButtonStyle::Primary, move |_, _, cx| {
                    let request = request.clone();
                    let _ = weak.update(cx, |_, cx| cx.emit(WorkspaceEvent::GetRevision(Box::new(request))));
                    Ok(())
                });
                cx.emit(WorkspaceEvent::Prompt(prompt));
            });
        }));
    }

    fn open_commit(&self, i: usize, cx: &mut Context<Self>) {
        if let Some(c) = self.commits.get(i) {
            cx.emit(WorkspaceEvent::OpenDoc(DocKey::Commit {
                repo: self.repo.clone(),
                sha: c.commit.sha.clone(),
                title: c.commit.subject.clone(),
            }));
        }
    }

    fn row_menu(&self, i: usize, this: &Entity<Self>) -> Vec<MenuEntry> {
        let Some(commit) = self.commits.get(i) else {
            return Vec::new();
        };
        let weak = this.downgrade();
        let w = weak.clone();
        let blocked = self.get_blocked(i).is_some();
        let sha = commit.commit.sha.clone();
        vec![
            MenuEntry::Item(
                CnMenuItem::new("history-get", "Get This Revision…")
                    .icon(IconName::ArchiveRestore)
                    .disabled(blocked || self.busy)
                    .on_select(move |_, cx| {
                        let _ = w.update(cx, |this, cx| this.get(i, cx));
                    }),
            ),
            MenuEntry::Item(CnMenuItem::new("history-commit", "Show Whole Commit").icon(IconName::GitCommitHorizontal).on_select(
                move |_, cx| {
                    let _ = weak.update(cx, |this, cx| this.open_commit(i, cx));
                },
            )),
            MenuEntry::Separator,
            MenuEntry::Item(CnMenuItem::new("history-hash", "Copy Commit Hash").icon(IconName::Hash).on_select(
                move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(sha.clone())),
            )),
        ]
    }

    fn render_rows(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let c = Colors::of(cx);
        let now = now_millis();
        let this = cx.entity();
        range
            .filter_map(|i| {
                let commit = self.commits.get(i)?;
                let selected = self.selected == Some(i);
                let mut meta = format!(
                    "{} · {} · {}",
                    commit.commit.short,
                    commit.commit.author,
                    relative(commit.commit.time * 1000, now)
                );
                if let Some(note) = row_note(commit, self.folder) {
                    meta.push_str(" · ");
                    meta.push_str(&note);
                }
                let row = div()
                    .id(SharedString::from(format!("hist-{i}")))
                    .h(px(ROW))
                    .px_2()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .border_l_2()
                    .border_color(if selected { c.selected_bar } else { gpui_kit::transparent_black() })
                    .when(selected, |el| el.bg(c.selected_row))
                    .when(!selected, |el| el.hover(|el| el.bg(c.accent.opacity(0.5))))
                    .cursor_pointer()
                    .child(div().text_sm().truncate().child(commit.commit.subject.clone()))
                    .child(div().text_xs().truncate().text_color(c.muted_foreground).child(meta))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.focus(&this.focus, cx);
                            this.select(i, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, window, cx| this.select(i, window, cx)),
                    );
                let this = this.clone();
                Some(
                    ContextMenu::new(SharedString::from(format!("hist-menu-{i}")), &self.menu)
                        .items(move |_, cx| this.read(cx).row_menu(i, &this))
                        .child(row)
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let count = match (self.loading, self.commits.len()) {
            (true, _) => "Loading…".to_owned(),
            (false, 1) => "1 commit".to_owned(),
            (false, n) if n >= LIMIT => format!("the latest {n} commits"),
            (false, n) => format!("{n} commits"),
        };
        let what = if self.path == "." {
            "the repository".to_owned()
        } else {
            self.path.clone()
        };
        div()
            .flex_shrink_0()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(c.border)
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).truncate().child(format!("History of {what}")))
            .child(div().text_xs().text_color(c.muted_foreground).child(count))
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let c = Colors::of(cx);
        let (Some(i), Some(commit)) = (self.selected, self.selected_commit()) else {
            let text = if self.loading {
                ""
            } else if self.folder {
                "No commit changed anything in this folder yet."
            } else {
                "No commit changed this file yet."
            };
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(c.muted_foreground)
                .child(text)
                .into_any_element();
        };
        let now = now_millis();
        let blocked = self.get_blocked(i);
        let get_tip = blocked.map(str::to_owned).unwrap_or_else(|| {
            format!("Put {} on disk as it was in this commit. Nothing in git changes.", self.name())
        });
        let bar = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(c.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).truncate().child(commit.commit.subject.clone()))
                    .child(div().text_xs().text_color(c.muted_foreground).truncate().child(format!(
                        "{} · {} · {}",
                        commit.commit.short,
                        commit.commit.author,
                        relative(commit.commit.time * 1000, now)
                    ))),
            )
            .child(
                Button::new("history-get")
                    .outline()
                    .size(ButtonSize::Sm)
                    .icon(IconName::ArchiveRestore)
                    .label("Get…")
                    .tooltip(get_tip)
                    .disabled(blocked.is_some() || self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.get(i, cx))),
            )
            .child(
                Button::new("history-commit")
                    .ghost()
                    .size(ButtonSize::Sm)
                    .icon(IconName::GitCommitHorizontal)
                    .label("Whole Commit")
                    .tooltip("Show everything this commit changed")
                    .on_click(cx.listener(move |this, _, _, cx| this.open_commit(i, cx))),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(div().flex_1().min_h_0().children(self.diff.clone()))
            .into_any_element()
    }
}

impl Render for HistoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let list: gpui_kit::AnyElement = if let Some(e) = &self.error {
            div().p_2().text_sm().text_color(c.muted_foreground).child(e.clone()).into_any_element()
        } else {
            uniform_list(
                "history-rows",
                self.commits.len(),
                cx.processor(|this, range: Range<usize>, window, cx| this.render_rows(range, window, cx)),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .into_any_element()
        };
        div()
            .id("history-view")
            .size_full()
            .flex()
            .child(
                div()
                    .id("history-list")
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.on_key(event, window, cx)))
                    .w(px(LIST_WIDTH))
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .border_r_1()
                    .border_color(c.border)
                    .child(self.render_header(cx))
                    .child(list),
            )
            .child(div().flex_1().min_w_0().h_full().child(self.render_detail(cx)))
    }
}

/// A tab's or the question's name for `path` in `repo`.
pub fn name_of(repo: &std::path::Path, path: &str) -> String {
    if path == "." {
        return repo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "repository".into());
    }
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

/// The end of a row's second line: a rename or deletion for a file, how
/// many files changed for a folder.
fn row_note(commit: &PathCommit, folder: bool) -> Option<String> {
    if folder {
        return match commit.changes.len() {
            0 => None,
            1 => Some("1 file".into()),
            n => Some(format!("{n} files")),
        };
    }
    let change = commit.file()?;
    match change.status {
        'A' => Some("added".into()),
        'D' => Some("deleted".into()),
        'R' | 'C' => change.old_path.as_ref().map(|old| {
            let old = old.rsplit('/').next().unwrap_or(old);
            format!("{} {old}", if change.status == 'R' { "renamed from" } else { "copied from" })
        }),
        _ => None,
    }
}

/// The Get question's text.
fn question(request: &GetRevision, commit: &PathCommit, plan: &RevisionPlan, folder: bool) -> String {
    let when = format!("commit {} “{}”", request.short, commit.commit.subject);
    let keep = "Nothing in git changes: the result shows as changes you can commit or roll back.";
    if !folder {
        let what = if plan.create.is_empty() {
            format!("{} gets its content from {when}.", request.path)
        } else {
            format!("{} comes back as it was in {when}.", request.path)
        };
        let mut body = format!("{what} {keep}");
        if !plan.overwrite.is_empty() {
            body.push_str(" A copy of the current file goes to the Trash first.");
        }
        return body;
    }
    let what = if request.path == "." { "Everything in the repository".to_owned() } else { format!("Everything in {}", request.path) };
    let mut body = format!("{what} goes back to how it was in {when}:\n");
    let mut section = |label: &str, paths: &[String]| {
        if paths.is_empty() {
            return;
        }
        body.push_str(&format!("\n{label} ({}):\n", paths.len()));
        for p in paths.iter().take(LISTED) {
            body.push_str(&format!("  {p}\n"));
        }
        if paths.len() > LISTED {
            body.push_str(&format!("  … and {} more\n", paths.len() - LISTED));
        }
    };
    section("Changed", &plan.overwrite);
    section("Brought back", &plan.create);
    section("Removed, as they were not there then", &plan.remove);
    body.push_str(&format!("\nFiles not in git are left alone. {keep}"));
    if !plan.overwrite.is_empty() || !plan.remove.is_empty() {
        body.push_str(" A copy of each file changed or removed goes to the Trash first.");
    }
    body
}

/// The toast after a Get.
pub fn done_toast(request: &GetRevision, plan: &RevisionPlan) -> String {
    let files = |n: usize| if n == 1 { "1 file".to_owned() } else { format!("{n} files") };
    let mut parts = Vec::new();
    if !plan.overwrite.is_empty() {
        parts.push(format!("changed {}", files(plan.overwrite.len())));
    }
    if !plan.create.is_empty() {
        parts.push(format!("brought back {}", files(plan.create.len())));
    }
    if !plan.remove.is_empty() {
        parts.push(format!("removed {}", files(plan.remove.len())));
    }
    let mut text = format!("Got {} from {}: {}.", request.name, request.short, parts.join(", "));
    if !plan.overwrite.is_empty() || !plan.remove.is_empty() {
        text.push_str(" Copies are in the Trash.");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use anveg_core::git::{Commit, PathChange};

    fn commit(changes: Vec<PathChange>) -> PathCommit {
        PathCommit {
            commit: Commit {
                sha: "abcdef1234".into(),
                short: "abcdef1".into(),
                author: "T".into(),
                time: 0,
                subject: "Fix it".into(),
            },
            changes,
        }
    }

    fn change(status: char, path: &str, old: Option<&str>) -> PathChange {
        PathChange { status, path: path.into(), old_path: old.map(str::to_owned) }
    }

    fn request(path: &str) -> GetRevision {
        GetRevision {
            repo: PathBuf::from("/p/app"),
            sha: "abcdef1234".into(),
            short: "abcdef1".into(),
            path: path.into(),
            from: None,
            name: name_of(std::path::Path::new("/p/app"), path),
        }
    }

    #[test]
    fn rows_say_what_happened_to_the_file() {
        assert_eq!(row_note(&commit(vec![change('R', "b.rs", Some("src/a.rs"))]), false).as_deref(), Some("renamed from a.rs"));
        assert_eq!(row_note(&commit(vec![change('D', "b.rs", None)]), false).as_deref(), Some("deleted"));
        assert_eq!(row_note(&commit(vec![change('M', "b.rs", None)]), false), None);
        let two = commit(vec![change('M', "d/a", None), change('A', "d/b", None)]);
        assert_eq!(row_note(&two, true).as_deref(), Some("2 files"));
        assert_eq!(name_of(std::path::Path::new("/p/app"), "."), "app");
        assert_eq!(name_of(std::path::Path::new("/p/app"), "src/lib.rs"), "lib.rs");
    }

    #[test]
    fn the_question_lists_what_a_folder_get_does() {
        let plan = RevisionPlan {
            overwrite: (0..10).map(|i| format!("d/f{i}.rs")).collect(),
            create: vec!["d/old.rs".into()],
            remove: vec!["d/new.rs".into()],
        };
        let body = question(&request("d"), &commit(Vec::new()), &plan, true);
        assert!(body.starts_with("Everything in d goes back to how it was in commit abcdef1 “Fix it”"));
        assert!(body.contains("Changed (10):\n  d/f0.rs\n"));
        assert!(body.contains("… and 2 more"));
        assert!(body.contains("Brought back (1):\n  d/old.rs"));
        assert!(body.contains("Removed, as they were not there then (1):\n  d/new.rs"));
        assert!(body.contains("Nothing in git changes"));
        assert_eq!(
            done_toast(&request("d"), &plan),
            "Got d from abcdef1: changed 10 files, brought back 1 file, removed 1 file. Copies are in the Trash."
        );
    }

    #[test]
    fn the_question_for_a_file_names_it() {
        let plan = RevisionPlan { overwrite: vec!["src/lib.rs".into()], ..Default::default() };
        let body = question(&request("src/lib.rs"), &commit(Vec::new()), &plan, false);
        assert!(body.starts_with("src/lib.rs gets its content from commit abcdef1 “Fix it”."));
        assert!(body.ends_with("A copy of the current file goes to the Trash first."));
        let plan = RevisionPlan { create: vec!["src/lib.rs".into()], ..Default::default() };
        assert_eq!(done_toast(&request("src/lib.rs"), &plan), "Got lib.rs from abcdef1: brought back 1 file.");
    }
}
