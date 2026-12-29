//! Diff tabs follow the Git status: after a commit, stage, unstage or
//! rollback, a diff tab whose change is gone is closed (even the one being
//! looked at), and one whose change only moved (a file staged from Changes,
//! a new file added to git) becomes a diff of where it went.
//!
//! A side-by-side diff with edits not on disk yet is left as it is.

use anveg_core::config::DocKey;
use anveg_core::git::{DiffKind, Section};
use gpui_kit::{Context, Window};

use crate::docs::{DocTab, DocView};
use crate::project_window::{ProjectWindow, Tab};

/// What happens to a diff tab after a status refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Keep,
    Switch(DiffKind),
    Close,
}

fn section_of(kind: DiffKind) -> Section {
    match kind {
        DiffKind::Staged => Section::Staged,
        DiffKind::Unstaged => Section::Changes,
        DiffKind::Untracked => Section::Untracked,
    }
}

/// Where a change of `kind` can go, most likely first: staging moves
/// Changes to Staged, unstaging moves Staged back (to Untracked for a new
/// file), `git add` moves Untracked to Staged.
fn moves(kind: DiffKind) -> [DiffKind; 2] {
    match kind {
        DiffKind::Unstaged => [DiffKind::Staged, DiffKind::Untracked],
        DiffKind::Staged => [DiffKind::Unstaged, DiffKind::Untracked],
        DiffKind::Untracked => [DiffKind::Staged, DiffKind::Unstaged],
    }
}

/// A `kind` diff tab of a file now in `now` (its sections in the status),
/// and in `before` at the previous refresh (`None`: not known yet).
///
/// A change that leaves Staged went to Changes (or Untracked) only if the
/// file was not there before: with staged and unstaged edits, committing
/// closes the Staged tab instead of turning it into a diff of the other
/// edits. A change that leaves Changes or Untracked for Staged was staged.
pub fn fate(kind: DiffKind, before: Option<&[Section]>, now: &[Section]) -> Fate {
    if now.contains(&section_of(kind)) || now.contains(&Section::Conflicts) {
        return Fate::Keep;
    }
    let new_here = |k: DiffKind| {
        let s = section_of(k);
        now.contains(&s) && (k == DiffKind::Staged || !before.is_some_and(|b| b.contains(&s)))
    };
    match moves(kind).into_iter().find(|k| new_here(*k)) {
        Some(k) => Fate::Switch(k),
        None => Fate::Close,
    }
}

impl ProjectWindow {
    /// Close or switch git diff tabs whose change is gone or moved; reload
    /// the rest. Called after every Git status refresh.
    pub fn tidy_git_diffs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut todo: Vec<(DocKey, Fate)> = Vec::new();
        for doc in &mut self.docs {
            let DocKey::GitDiff { repo, path, diff } = &doc.key else {
                continue;
            };
            let store = self.git_store.read(cx);
            // Its repository is gone (a removed worktree).
            if store.discovered
                && !store.repos.iter().any(|r| &r.root == repo)
                && !anveg_core::git::is_repo_root(repo)
            {
                let unsaved = matches!(&doc.view, Some(DocView::SplitDiff(d)) if d.read(cx).has_unsaved_edits());
                if !unsaved {
                    todo.push((doc.key.clone(), Fate::Close));
                }
                continue;
            }
            // Status not known (still loading, or git failed): leave it.
            let Some(status) = store.repos.iter().find(|r| &r.root == repo).and_then(|r| r.status.as_ref())
            else {
                continue;
            };
            let now: Vec<Section> =
                status.entries.iter().filter(|e| &e.path == path).map(|e| e.section).collect();
            let f = fate(*diff, doc.git_seen.as_deref(), &now);
            doc.git_seen = Some(now);
            let unsaved = matches!(&doc.view, Some(DocView::SplitDiff(d)) if d.read(cx).has_unsaved_edits());
            if f != Fate::Keep && !unsaved {
                todo.push((doc.key.clone(), f));
            }
        }
        let changed = !todo.is_empty();
        for (key, f) in todo {
            let Some(i) = self.doc_index(&key) else {
                continue;
            };
            let DocKey::GitDiff { repo, path, .. } = &key else {
                continue;
            };
            match f {
                Fate::Keep => {}
                Fate::Close => self.remove_doc(i, window, cx),
                Fate::Switch(kind) => {
                    let to = DocKey::GitDiff { repo: repo.clone(), path: path.clone(), diff: kind };
                    self.switch_diff_tab(i, to, window, cx);
                }
            }
        }
        // What is left shows the new state.
        self.reload_git_docs(window, cx);
        if changed {
            self.save_soon(cx);
        }
    }

    /// Turn tab `i` into `to`, in its place; or, when `to` is already
    /// open, close `i` and show that one if `i` was being looked at.
    fn switch_diff_tab(&mut self, i: usize, to: DocKey, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.docs[i].key.clone();
        let shown = self.tab == Tab::Doc(i);
        let in_split = matches!(&self.split, Some(anveg_core::config::PaneContent::Doc { doc }) if *doc == from);
        if self.doc_index(&to).is_some() {
            self.remove_doc(i, window, cx);
            if shown && let Some(j) = self.doc_index(&to) {
                self.show_doc(j, window, cx);
            }
            return;
        }
        let seen = self.docs[i].git_seen.take();
        self.docs[i] = DocTab::placeholder(to.clone());
        self.docs[i].git_seen = seen;
        if in_split {
            self.split = Some(anveg_core::config::PaneContent::Doc { doc: to });
        }
        if shown || in_split {
            self.ensure_doc_view(i, window, cx);
        }
        self.show_current(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DiffKind as K;
    use Section as S;

    #[test]
    fn a_change_still_there_keeps_its_tab() {
        assert_eq!(fate(K::Unstaged, None, &[S::Changes]), Fate::Keep);
        assert_eq!(fate(K::Staged, Some(&[S::Staged]), &[S::Staged, S::Changes]), Fate::Keep);
        assert_eq!(fate(K::Untracked, None, &[S::Untracked]), Fate::Keep);
        // A conflict: the Git tab deals with it, the tab stays.
        assert_eq!(fate(K::Staged, Some(&[S::Staged]), &[S::Conflicts]), Fate::Keep);
    }

    #[test]
    fn a_committed_or_rolled_back_change_closes_its_tab() {
        assert_eq!(fate(K::Staged, Some(&[S::Staged]), &[]), Fate::Close);
        assert_eq!(fate(K::Unstaged, Some(&[S::Changes]), &[]), Fate::Close);
        // The stale Untracked tab after committing a new file.
        assert_eq!(fate(K::Untracked, Some(&[S::Staged]), &[]), Fate::Close);
        assert_eq!(fate(K::Untracked, None, &[]), Fate::Close);
    }

    #[test]
    fn a_moved_change_switches_its_tab() {
        // Staging a file from Changes.
        assert_eq!(fate(K::Unstaged, Some(&[S::Changes]), &[S::Staged]), Fate::Switch(K::Staged));
        // Unstaging it again.
        assert_eq!(fate(K::Staged, Some(&[S::Staged]), &[S::Changes]), Fate::Switch(K::Unstaged));
        // Unstaging a new file.
        assert_eq!(fate(K::Staged, Some(&[S::Staged]), &[S::Untracked]), Fate::Switch(K::Untracked));
        // Adding an untracked file.
        assert_eq!(fate(K::Untracked, Some(&[S::Untracked]), &[S::Staged]), Fate::Switch(K::Staged));
        // Not known before (a restored tab): a move all the same.
        assert_eq!(fate(K::Unstaged, None, &[S::Staged]), Fate::Switch(K::Staged));
    }

    #[test]
    fn a_change_that_was_already_elsewhere_did_not_move_there() {
        // Staged and unstaged edits, then a commit: the Staged tab closes
        // rather than becoming a second Changes tab.
        assert_eq!(fate(K::Staged, Some(&[S::Staged, S::Changes]), &[S::Changes]), Fate::Close);
        // Staging the rest of a partly staged file is still staging.
        assert_eq!(fate(K::Unstaged, Some(&[S::Staged, S::Changes]), &[S::Staged]), Fate::Switch(K::Staged));
    }
}
