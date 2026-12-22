//! Document tabs on the right side (next phases, 0.1): files, diffs, pull
//! requests and CI runs, next to the Claude and Terminal tabs.
//!
//! Tabs restored on launch are placeholders: their view is created the
//! first time they are shown (lazy restore).

use std::path::PathBuf;

use anveg_core::config::{DocKey, PaneContent};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, IntoElement,
    SharedString, Subscription, Window,
};

use crate::activity_view::ActivityView;
use crate::commands_view::CommandsView;
use crate::publish_view::PublishView;
use crate::session_buttons_view::SessionButtonsView;
use crate::diff_view::{DiffSource, DiffView};
use crate::history_view::HistoryView;
use crate::merge_view::MergeView;
use crate::split_diff_view::SplitDiffView;
use crate::editor_view::EditorView;
use crate::image_view::ImageView;
use crate::github::{CreatePrView, LogView, PrView, RunView};
use crate::project_window::{ProjectWindow, Tab};
use crate::workspace::{ButtonStyle, Column, Prompt, WorkspaceEvent};

/// A loaded document view.
#[derive(Clone)]
pub enum DocView {
    Editor(Entity<EditorView>),
    Image(Entity<ImageView>),
    Diff(Entity<DiffView>),
    SplitDiff(Entity<SplitDiffView>),
    Merge(Entity<MergeView>),
    Pr(Entity<PrView>),
    Run(Entity<RunView>),
    Log(Entity<LogView>),
    CreatePr(Entity<CreatePrView>),
    Commands(Entity<CommandsView>),
    Publish(Entity<PublishView>),
    Activity(Entity<ActivityView>),
    SessionButtons(Entity<SessionButtonsView>),
    History(Entity<HistoryView>),
}

impl DocView {
    /// The text editor in this view: an editor tab, or an SVG's source.
    pub fn editor(&self, cx: &App) -> Option<Entity<EditorView>> {
        match self {
            Self::Editor(e) => Some(e.clone()),
            Self::Image(v) => v.read(cx).editor(),
            _ => None,
        }
    }

    /// Open the Find bar of the text this view shows; false when it has
    /// none (an image, a PR, a settings page…).
    pub fn open_find(&self, replace: bool, window: &mut Window, cx: &mut App) -> bool {
        match self {
            Self::Editor(v) => v.update(cx, |v, cx| v.open_find(replace, window, cx)),
            Self::SplitDiff(v) => v.update(cx, |v, cx| v.open_find(replace, window, cx)),
            Self::Merge(v) => v.update(cx, |v, cx| v.open_find(replace, window, cx)),
            _ => false,
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Editor(v) => v.read(cx).focus_handle(cx),
            Self::Image(v) => v.read(cx).focus_handle(cx),
            Self::Diff(v) => v.read(cx).focus_handle(cx),
            Self::SplitDiff(v) => v.read(cx).focus_handle(cx),
            Self::Merge(v) => v.read(cx).focus_handle(cx),
            Self::Pr(v) => v.read(cx).focus_handle(cx),
            Self::Run(v) => v.read(cx).focus_handle(cx),
            Self::Log(v) => v.read(cx).focus_handle(cx),
            Self::CreatePr(v) => v.read(cx).focus_handle(cx),
            Self::Commands(v) => v.read(cx).focus_handle(cx),
            Self::Publish(v) => v.read(cx).focus_handle(cx),
            Self::Activity(v) => v.read(cx).focus_handle(cx),
            Self::SessionButtons(v) => v.read(cx).focus_handle(cx),
            Self::History(v) => v.read(cx).focus_handle(cx),
        }
    }

    pub fn element(&self) -> AnyElement {
        match self {
            Self::Editor(v) => v.clone().into_any_element(),
            Self::Image(v) => v.clone().into_any_element(),
            Self::Diff(v) => v.clone().into_any_element(),
            Self::SplitDiff(v) => v.clone().into_any_element(),
            Self::Merge(v) => v.clone().into_any_element(),
            Self::Pr(v) => v.clone().into_any_element(),
            Self::Run(v) => v.clone().into_any_element(),
            Self::Log(v) => v.clone().into_any_element(),
            Self::CreatePr(v) => v.clone().into_any_element(),
            Self::Commands(v) => v.clone().into_any_element(),
            Self::Publish(v) => v.clone().into_any_element(),
            Self::Activity(v) => v.clone().into_any_element(),
            Self::SessionButtons(v) => v.clone().into_any_element(),
            Self::History(v) => v.clone().into_any_element(),
        }
    }
}

/// One document tab.
pub struct DocTab {
    pub key: DocKey,
    pub view: Option<DocView>,
    _sub: Option<Subscription>,
    /// A git diff tab: the file's sections at the last status refresh.
    pub git_seen: Option<Vec<anveg_core::git::Section>>,
}

impl DocTab {
    pub fn placeholder(key: DocKey) -> Self {
        Self {
            key,
            view: None,
            _sub: None,
            git_seen: None,
        }
    }

    pub fn editor(&self, cx: &App) -> Option<Entity<EditorView>> {
        self.view.as_ref().and_then(|v| v.editor(cx))
    }

    pub fn is_dirty(&self, cx: &App) -> bool {
        self.editor(cx).is_some_and(|e| e.read(cx).is_dirty())
    }

    /// Unsaved edits that autosave won't take care of.
    pub fn needs_asking(&self, cx: &App) -> bool {
        self.editor(cx).is_some_and(|e| e.read(cx).needs_asking(cx))
    }

    pub fn title(&self, cx: &App) -> String {
        match (&self.view, &self.key) {
            (Some(DocView::Editor(e)), _) => e.read(cx).title(),
            (Some(DocView::Image(v)), _) => v.read(cx).title(),
            (Some(DocView::Diff(d)), DocKey::GitDiff { .. } | DocKey::Compare { .. }) => {
                d.read(cx).title()
            }
            (Some(DocView::SplitDiff(d)), _) => d.read(cx).title(),
            (Some(DocView::Merge(m)), _) => m.read(cx).title(),
            (Some(DocView::Activity(a)), _) => a.read(cx).title(),
            (_, key) => key_title(key),
        }
    }
}

/// A tab's title before its view exists.
pub fn key_title(key: &DocKey) -> String {
    let file_name = |p: &std::path::Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.display().to_string())
    };
    match key {
        DocKey::File { path } => file_name(path),
        DocKey::GitDiff { path, .. } => {
            format!("{} (diff)", path.rsplit('/').next().unwrap_or(path))
        }
        DocKey::Commit { title, sha, .. } => {
            if title.is_empty() {
                format!("Commit {}", &sha[..sha.len().min(8)])
            } else {
                title.clone()
            }
        }
        DocKey::PullRequest { number, title, .. } => format!("#{number} {title}"),
        DocKey::Run { title, .. } => format!("Run: {title}"),
        DocKey::RunLog { title, .. } => format!("Log: {title}"),
        DocKey::CreatePullRequest { .. } => "New Pull Request".into(),
        DocKey::Commands => "Toolbar Commands".into(),
        DocKey::RangeDiff { title, .. } => title.clone(),
        DocKey::PublishToGitHub => "Publish to GitHub".into(),
        DocKey::ActivityDetails { title, .. } => title.clone(),
        DocKey::SessionButtons => "Session Buttons".into(),
        DocKey::Compare { path } => format!("{} ↔ disk", file_name(path)),
        DocKey::Merge { path, .. } => {
            format!("{} (merge)", path.rsplit('/').next().unwrap_or(path))
        }
        DocKey::History { repo, path, .. } => {
            format!("History: {}", crate::history_view::name_of(repo, path))
        }
    }
}

impl ProjectWindow {
    pub fn doc_index(&self, key: &DocKey) -> Option<usize> {
        self.docs.iter().position(|d| &d.key == key)
    }

    /// Open (or show) a document tab.
    pub fn open_doc(&mut self, key: DocKey, window: &mut Window, cx: &mut Context<Self>) {
        let i = match self.doc_index(&key) {
            Some(i) => i,
            None => {
                self.docs.push(DocTab::placeholder(key));
                self.docs.len() - 1
            }
        };
        self.show_doc(i, window, cx);
    }

    /// Open a file, optionally at a line.
    pub fn open_file(
        &mut self,
        path: PathBuf,
        line: Option<u32>,
        column: Option<Column>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = self.docs.iter().position(|d| {
            matches!(&d.key, DocKey::File { path: p } if crate::editor_view::same_file(p, &path))
        });
        let i = match existing {
            Some(i) => i,
            None => {
                self.docs.push(DocTab::placeholder(DocKey::File { path }));
                self.docs.len() - 1
            }
        };
        self.show_doc(i, window, cx);
        if let (Some(line), Some(DocView::Editor(e))) = (line, &self.docs[i].view) {
            e.update(cx, |e, cx| e.jump_to(line, column, window, cx));
        }
    }

    pub fn show_doc(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i >= self.docs.len() {
            return;
        }
        self.ensure_doc_view(i, window, cx);
        self.tab = Tab::Doc(i);
        self.show_current(window, cx);
    }

    /// Create a document's view the first time it is shown.
    pub fn ensure_doc_view(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(i) else {
            return;
        };
        if doc.view.is_some() {
            return;
        }
        let key = doc.key.clone();
        let project = self.project_id;
        let roots = self.roots(cx);
        let view = match &key {
            DocKey::File { path } => {
                let path = path.clone();
                if anveg_core::images::kind_for(&path).is_some() {
                    DocView::Image(cx.new(|cx| ImageView::new(path, project, roots, window, cx)))
                } else {
                    DocView::Editor(cx.new(|cx| EditorView::new(path, project, roots, window, cx)))
                }
            }
            DocKey::GitDiff { repo, path, diff } => {
                if self.model.read(cx).settings.diff_split {
                    let (repo, path, kind) = (repo.clone(), path.clone(), *diff);
                    DocView::SplitDiff(
                        cx.new(|cx| SplitDiffView::new(repo, path, kind, window, cx)),
                    )
                } else {
                    let source = DiffSource::GitFile {
                        repo: repo.clone(),
                        path: path.clone(),
                        kind: *diff,
                    };
                    DocView::Diff(cx.new(|cx| DiffView::new(source, window, cx)))
                }
            }
            DocKey::Merge { repo, path } => {
                let (repo, path) = (repo.clone(), path.clone());
                DocView::Merge(cx.new(|cx| MergeView::new(repo, path, window, cx)))
            }
            DocKey::Commit { repo, sha, .. } => {
                let source = DiffSource::Commit {
                    repo: repo.clone(),
                    sha: sha.clone(),
                };
                DocView::Diff(cx.new(|cx| DiffView::new(source, window, cx)))
            }
            DocKey::Compare { path } => {
                let mine = self
                    .docs
                    .iter()
                    .find_map(|d| match (&d.key, &d.view) {
                        (DocKey::File { path: p }, Some(DocView::Editor(e))) if p == path => {
                            Some(e.read(cx).text(cx).to_string())
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                let relative = anveg_core::files::relative_to_roots(path, &roots)
                    .unwrap_or_else(|| path.clone())
                    .display()
                    .to_string();
                let source = DiffSource::Compare {
                    path: path.clone(),
                    relative,
                    mine,
                };
                DocView::Diff(cx.new(|cx| DiffView::new(source, window, cx)))
            }
            DocKey::PullRequest { repo, number, .. } => {
                let (repo, number) = (repo.clone(), *number);
                DocView::Pr(cx.new(|cx| PrView::new(repo, number, window, cx)))
            }
            DocKey::Run { repo, id, title } => {
                let (repo, id, title) = (repo.clone(), *id, title.clone());
                DocView::Run(cx.new(|cx| RunView::new(repo, id, title, window, cx)))
            }
            DocKey::RunLog { repo, id, title } => {
                let (repo, id, title) = (repo.clone(), *id, title.clone());
                DocView::Log(cx.new(|cx| LogView::new(repo, id, title, window, cx)))
            }
            DocKey::RangeDiff {
                repo,
                from,
                to,
                title,
            } => {
                let source = DiffSource::Range {
                    repo: repo.clone(),
                    from: from.clone(),
                    to: to.clone(),
                    title: title.clone(),
                };
                DocView::Diff(cx.new(|cx| DiffView::new(source, window, cx)))
            }
            DocKey::ActivityDetails { id, .. } => {
                let entry = self
                    .git_store
                    .read(cx)
                    .activity
                    .iter()
                    .find(|e| &e.id == id)
                    .cloned();
                DocView::Activity(cx.new(|cx| ActivityView::new(entry, window, cx)))
            }
            DocKey::PublishToGitHub => {
                let root = roots.first().cloned().unwrap_or_default();
                DocView::Publish(cx.new(|cx| PublishView::new(root, window, cx)))
            }
            DocKey::Commands => {
                DocView::Commands(cx.new(|cx| CommandsView::new(project, window, cx)))
            }
            DocKey::SessionButtons => {
                DocView::SessionButtons(cx.new(|cx| SessionButtonsView::new(window, cx)))
            }
            DocKey::CreatePullRequest { repo } => {
                let repo = repo.clone();
                DocView::CreatePr(cx.new(|cx| CreatePrView::new(repo, window, cx)))
            }
            DocKey::History { repo, path, folder } => {
                let (repo, path, folder) = (repo.clone(), path.clone(), *folder);
                let head = self.repo_head(&repo, cx);
                DocView::History(cx.new(|cx| HistoryView::new(repo, path, folder, head, window, cx)))
            }
        };
        let sub = match &view {
            DocView::Editor(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::Image(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::Diff(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::SplitDiff(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::Merge(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::Pr(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::Run(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::Log(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::CreatePr(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::Commands(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::Publish(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::Activity(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::SessionButtons(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
            DocView::History(v) => cx.subscribe_in(v, window, Self::on_workspace_event),
        };
        if let Some(doc) = self.docs.get_mut(i) {
            doc.view = Some(view);
            doc._sub = Some(sub);
        }
    }

    /// Close document tab `i`, asking first when it has unsaved changes.
    pub fn close_doc(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(i) else {
            return;
        };
        // Autosave: save and close, no question.
        if let Some(e) = doc.editor(cx)
            && let Some(task) = e.update(cx, |e, cx| e.autosave_now(cx))
        {
            task.detach();
        }
        let Some(doc) = self.docs.get(i) else {
            return;
        };
        if doc.needs_asking(cx) {
            let title = doc.title(cx);
            let key = doc.key.clone();
            let weak = cx.entity().downgrade();
            let weak2 = weak.clone();
            let key2 = key.clone();
            let prompt = Prompt::new(
                format!("Save changes to {title}?"),
                "Your changes are lost if you don't save them.",
            )
            .cancel()
            .button("Don't Save", ButtonStyle::Outline, move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(i) = this.doc_index(&key) {
                        this.remove_doc(i, window, cx);
                    }
                });
                Ok(())
            })
            .button("Save", ButtonStyle::Primary, move |_, window, cx| {
                let _ = weak2.update(cx, |this, cx| {
                    if let Some(i) = this.doc_index(&key2)
                        && let Some(e) = this.docs[i].editor(cx)
                    {
                        e.update(cx, |e, cx| e.save(window, cx));
                        this.remove_doc(i, window, cx);
                    }
                });
                Ok(())
            });
            self.show_prompt(prompt, window, cx);
            return;
        }
        self.remove_doc(i, window, cx);
    }

    pub fn remove_doc(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i >= self.docs.len() {
            return;
        }
        let doc = self.docs.remove(i);
        if let Some(e) = doc.editor(cx) {
            e.update(cx, |e, cx| e.closed(cx));
        }
        if matches!(&self.split, Some(PaneContent::Doc { doc: k }) if *k == doc.key) {
            self.split = None;
        }
        self.tab = match self.tab {
            Tab::Doc(t) if t == i => {
                if self.docs.is_empty() {
                    Tab::Claude
                } else {
                    Tab::Doc(i.min(self.docs.len() - 1))
                }
            }
            Tab::Doc(t) if t > i => Tab::Doc(t - 1),
            other => other,
        };
        if let Tab::Doc(t) = self.tab {
            self.ensure_doc_view(t, window, cx);
        }
        self.show_current(window, cx);
    }

    /// ⌘S on a window whose editor is not focused, and File ▸ Save All.
    pub fn save_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for doc in &self.docs {
            if let Some(e) = doc.editor(cx)
                && e.read(cx).is_dirty()
            {
                e.update(cx, |e, cx| e.save(window, cx));
            }
        }
    }

    /// Start the autosaves of every editor that has some pending. The
    /// writes finish even if the window closes; quitting awaits them.
    pub fn autosave_all(&mut self, cx: &mut Context<Self>) -> Vec<gpui_kit::Task<()>> {
        let editors: Vec<_> = self
            .docs
            .iter()
            .filter_map(|d| d.editor(cx))
            .collect();
        editors
            .into_iter()
            .filter_map(|e| e.update(cx, |e, cx| e.autosave_now(cx)))
            .collect()
    }

    /// Files with unsaved changes that closing must ask about (autosave
    /// covers the rest).
    pub fn dirty_doc_names(&self, cx: &App) -> Vec<String> {
        self.docs
            .iter()
            .filter(|d| d.needs_asking(cx))
            .map(|d| d.title(cx))
            .collect()
    }

    /// Refresh git-based documents after a git operation.
    /// Split or unified diffs: save the choice and rebuild open diff tabs.
    pub fn set_diff_layout(&mut self, split: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.model
            .update(cx, |m, cx| m.update_settings(cx, |s| s.diff_split = split));
        for i in 0..self.docs.len() {
            let rebuild = matches!(self.docs[i].key, DocKey::GitDiff { .. })
                || matches!(&self.docs[i].view, Some(DocView::Diff(_) | DocView::History(_)));
            if !rebuild || self.docs[i].view.is_none() {
                continue;
            }
            match &self.docs[i].view {
                // Commits, pull requests: the same view switches its mode.
                Some(DocView::Diff(d)) if !matches!(self.docs[i].key, DocKey::GitDiff { .. }) => {
                    d.update(cx, |d, cx| d.set_split(split, cx));
                }
                Some(DocView::History(h)) => h.update(cx, |h, cx| h.set_split(split, cx)),
                _ => {
                    self.docs[i].view = None;
                    self.docs[i]._sub = None;
                    self.ensure_doc_view(i, window, cx);
                }
            }
        }
        self.show_current(window, cx);
        cx.notify();
    }

    pub fn reload_git_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for doc in &self.docs {
            match &doc.view {
                Some(DocView::History(h)) => {
                    let head = self.repo_head(h.read(cx).repo(), cx);
                    h.update(cx, |h, cx| h.head_changed(head, window, cx));
                }
                Some(DocView::Diff(d)) if matches!(d.read(cx).source, DiffSource::GitFile { .. }) => {
                    d.update(cx, |d, cx| d.reload(window, cx))
                }
                Some(DocView::SplitDiff(d)) => d.update(cx, |d, cx| d.load(window, cx)),
                Some(DocView::Editor(e)) => e.update(cx, |e, cx| e.git_changed(cx)),
                _ => {}
            }
        }
    }

    /// Everything a panel or document asks for.
    pub fn on_workspace_event<E>(
        &mut self,
        _: &Entity<E>,
        event: &WorkspaceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            WorkspaceEvent::OpenFile { path, line, column } => {
                self.open_file(path, line, column, window, cx)
            }
            WorkspaceEvent::OpenDoc(key) => {
                // A compare is rebuilt each time with the latest buffer.
                if matches!(key, DocKey::Compare { .. })
                    && let Some(i) = self.doc_index(&key)
                {
                    self.docs[i] = DocTab::placeholder(key.clone());
                }
                self.open_doc(key, window, cx)
            }
            WorkspaceEvent::CloseDoc(key) => {
                if let Some(i) = self.doc_index(&key) {
                    self.remove_doc(i, window, cx);
                }
            }
            WorkspaceEvent::TitleChanged => {
                self.save_soon(cx);
                cx.notify();
            }
            WorkspaceEvent::TypeIntoClaude(text) => self.type_into_claude(&text, window, cx),
            WorkspaceEvent::AskClaude(request) => self.open_ask(*request, window, cx),
            WorkspaceEvent::RunInTerminal(args) => self.run_in_terminal(args, window, cx),
            WorkspaceEvent::Toast(text) => self.toast(text, cx),
            WorkspaceEvent::Prompt(prompt) => self.show_prompt(prompt, window, cx),
            // The store refreshes, and then the git diff tabs reload.
            WorkspaceEvent::GitChanged => self.git_changed(cx),
            WorkspaceEvent::RunCommand(id) => self.run_project_command(&id, window, cx),
            WorkspaceEvent::SetDiffLayout { split } => self.set_diff_layout(split, window, cx),
            WorkspaceEvent::GitActivity(entry) => {
                self.git_store.update(cx, |s, cx| s.add_activity(*entry, cx))
            }
            WorkspaceEvent::ShowHistory(path) => self.show_history(&path, None, window, cx),
            WorkspaceEvent::ShowHistoryAt(path, sha) => self.show_history(&path, Some(sha), window, cx),
            WorkspaceEvent::GetRevision(request) => self.get_revision(*request, window, cx),
        }
    }

    /// The commit `repo` is at, as its last status refresh saw it.
    fn repo_head(&self, repo: &std::path::Path, cx: &App) -> Option<String> {
        self.git_store
            .read(cx)
            .repos
            .iter()
            .find(|r| r.root == repo)
            .and_then(|r| r.status.as_ref())
            .and_then(|s| s.branch.oid.clone())
    }

    /// Show History of a file or folder: a tab listing the commits that
    /// changed it, in the innermost repository it is in.
    pub fn show_history(
        &mut self,
        path: &std::path::Path,
        sha: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repo = self
            .git_store
            .read(cx)
            .repos
            .iter()
            .filter(|r| path.starts_with(&r.root))
            .max_by_key(|r| r.root.as_os_str().len())
            .map(|r| r.root.clone());
        let Some(repo) = repo else {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.toast(format!("{name} is not in a git repository, so it has no history."), cx);
            return;
        };
        let rel = path.strip_prefix(&repo).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
        let rel = if rel.is_empty() { ".".to_owned() } else { rel };
        let folder = rel == "." || path.is_dir();
        let key = DocKey::History { repo, path: rel, folder };
        self.open_doc(key.clone(), window, cx);
        if let Some(sha) = sha
            && let Some(i) = self.doc_index(&key)
            && let Some(DocView::History(h)) = &self.docs[i].view
        {
            h.update(cx, |h, cx| h.select_sha(sha, window, cx));
        }
    }

    /// Carry out a confirmed Get: save the open editors (so no autosave
    /// lands on top afterwards), then put the files back in the
    /// background.
    fn get_revision(
        &mut self,
        request: crate::history_view::GetRevision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saves = self.autosave_all(cx);
        let git = self.model.read(cx).git();
        cx.spawn_in(window, async move |this, cx| {
            for save in saves {
                save.await;
            }
            let r = request.clone();
            let result = cx
                .background_spawn(async move { git.get_revision(&r.repo, &r.sha, &r.path, r.from.as_deref(), true) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(plan) if plan.is_empty() => {
                        this.toast(format!("{} is already as in {}.", request.name, request.short), cx)
                    }
                    Ok(plan) => this.toast(crate::history_view::done_toast(&request, &plan), cx),
                    Err(e) => this.show_prompt(
                        Prompt::message(format!("Could not get {}", request.name), format!("{e:#}")),
                        window,
                        cx,
                    ),
                }
                this.git_changed(cx);
            });
        })
        .detach();
    }

    /// Type `text` into the shown Claude session's prompt (never Enter).
    pub fn type_into_claude(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .selected
            .clone()
            .filter(|id| self.running.get(id).is_some_and(|r| r.is_live()));
        let Some(id) = target else {
            self.toast(
                SharedString::from("Select a running Claude session first, then try again."),
                cx,
            );
            return;
        };
        if let Some(r) = self.running.get(&id) {
            let view = r.view.clone();
            view.update(cx, |v, cx| v.paste_text(text.to_owned(), cx));
        }
        self.tab = Tab::Claude;
        self.show_current(window, cx);
    }
}
