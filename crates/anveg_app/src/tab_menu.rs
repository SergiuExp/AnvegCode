//! The right-click menu of the document tabs (files, diffs, commits, pull
//! requests…): Close, Close Other Tabs, Close Tabs to the Left / Right,
//! Close All Diff Tabs and Close All Tabs, as in IntelliJ IDEA. The Claude
//! and Terminal tabs are not document tabs and are never closed by it.
//!
//! Closing several tabs saves what autosave can, closes the rest straight
//! away, and asks once about files whose edits it couldn't save.
//!
//! Also the ⌄ list at the end of the file tabs' row, of every open tab.

use anveg_core::config::DocKey;
use gpui_cn::prelude::*;
use gpui_cn::{MenuEntry, MenuItem as CnMenuItem};
use gpui_kit::assets::IconName;
use gpui_kit::{Context, Entity, Window};

use crate::project_window::{ProjectWindow, Tab};
use crate::workspace::{ButtonStyle, Prompt};

/// Which tabs a menu item closes, around the one right-clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    This,
    Others,
    Left,
    Right,
    Diffs,
    All,
}

/// A tab that shows changes: a file's git diff, a commit, a compare.
pub fn is_diff(key: &DocKey) -> bool {
    matches!(key, DocKey::GitDiff { .. } | DocKey::Commit { .. } | DocKey::Compare { .. })
}

/// The icon of a document tab: the file's type for a file, a diff icon
/// for changes, a page otherwise.
pub fn doc_icon(key: &DocKey) -> IconName {
    match key {
        DocKey::File { path } => {
            crate::file_icons::file_icon(&path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default())
        }
        key if is_diff(key) => IconName::FileDiff,
        DocKey::History { folder: true, .. } => IconName::FolderClock,
        DocKey::History { .. } => IconName::FileClock,
        _ => IconName::FileText,
    }
}

/// The tabs `which` closes, `at` being the right-clicked one, in tab order.
pub fn pick(keys: &[DocKey], at: usize, which: Which) -> Vec<DocKey> {
    keys.iter()
        .enumerate()
        .filter(|(i, key)| match which {
            Which::This => *i == at,
            Which::Others => *i != at,
            Which::Left => *i < at,
            Which::Right => *i > at,
            Which::Diffs => is_diff(key),
            Which::All => true,
        })
        .map(|(_, key)| key.clone())
        .collect()
}

impl ProjectWindow {
    /// The ⌄ list of every open tab, the shown one checked, then Close All
    /// Tabs.
    pub fn open_files_menu(&self, this: &Entity<ProjectWindow>, cx: &gpui_kit::App) -> Vec<MenuEntry> {
        let mut entries: Vec<MenuEntry> = self
            .docs
            .iter()
            .enumerate()
            .map(|(i, doc)| {
                let weak = this.downgrade();
                let key = doc.key.clone();
                MenuEntry::Item(
                    CnMenuItem::new(format!("open-tab-{i}"), doc.title(cx))
                        .icon(doc_icon(&doc.key))
                        .checked(self.tab == Tab::Doc(i))
                        .on_select(move |window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                // By key: the list may be older than the tabs.
                                if let Some(i) = this.docs.iter().position(|d| d.key == key) {
                                    this.show_doc(i, window, cx);
                                }
                            });
                        }),
                )
            })
            .collect();
        if let Some(first) = self.docs.first() {
            let weak = this.downgrade();
            let key = first.key.clone();
            entries.push(MenuEntry::Separator);
            entries.push(MenuEntry::Item(
                CnMenuItem::new("open-tabs-close-all", "Close All Tabs")
                    .icon(IconName::CopyX)
                    .on_select(move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.close_tabs_around(&key, Which::All, window, cx));
                    }),
            ));
        }
        entries
    }

    /// The menu for the tab of `key`, built as it opens.
    pub fn doc_tab_menu(&self, key: &DocKey, this: &Entity<ProjectWindow>) -> Vec<MenuEntry> {
        let keys: Vec<DocKey> = self.docs.iter().map(|d| d.key.clone()).collect();
        let Some(at) = keys.iter().position(|k| k == key) else {
            return Vec::new();
        };
        let n = keys.len();
        let item = |id: &str, label: &str, icon: IconName, which: Which, enabled: bool| {
            let weak = this.downgrade();
            let key = key.clone();
            MenuEntry::Item(CnMenuItem::new(id.to_owned(), label.to_owned()).icon(icon).disabled(!enabled).on_select(
                move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.close_tabs_around(&key, which, window, cx));
                },
            ))
        };
        // A file's tab, or its diff's: its history.
        let file = match key {
            DocKey::File { path } => Some(path.clone()),
            DocKey::GitDiff { repo, path, .. } | DocKey::Merge { repo, path } => Some(repo.join(path)),
            _ => None,
        };
        let mut entries = Vec::new();
        if let Some(path) = file {
            let weak = this.downgrade();
            entries.push(MenuEntry::Item(
                CnMenuItem::new("tab-history", "Show History").icon(IconName::FileClock).on_select(
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.show_history(&path, None, window, cx));
                    },
                ),
            ));
            entries.push(MenuEntry::Separator);
        }
        entries.extend([
            item("tab-close", "Close", IconName::Close, Which::This, true),
            item("tab-close-others", "Close Other Tabs", IconName::SquareX, Which::Others, n > 1),
            MenuEntry::Separator,
            item("tab-close-left", "Close Tabs to the Left", IconName::ArrowLeftToLine, Which::Left, at > 0),
            item("tab-close-right", "Close Tabs to the Right", IconName::ArrowRightToLine, Which::Right, at + 1 < n),
            MenuEntry::Separator,
            item("tab-close-diffs", "Close All Diff Tabs", IconName::FileDiff, Which::Diffs, keys.iter().any(is_diff)),
            item("tab-close-all", "Close All Tabs", IconName::CopyX, Which::All, true),
        ]);
        entries
    }

    /// Close the tabs `which` picks around the tab of `key`. If the tab
    /// being looked at goes and `key` stays, `key` is shown.
    fn close_tabs_around(&mut self, key: &DocKey, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let keys: Vec<DocKey> = self.docs.iter().map(|d| d.key.clone()).collect();
        let Some(at) = keys.iter().position(|k| k == key) else {
            return;
        };
        if which == Which::This {
            return self.close_doc(at, window, cx);
        }
        let closing = pick(&keys, at, which);
        let shown_goes = match self.tab {
            Tab::Doc(i) => self.docs.get(i).is_some_and(|d| closing.contains(&d.key)),
            _ => false,
        };
        self.close_docs(closing, window, cx);
        if shown_goes && let Some(i) = self.doc_index(key) {
            self.show_doc(i, window, cx);
        }
    }

    /// Close several tabs. Unsaved edits are saved where autosave can;
    /// for the others it asks once (one file: the usual question).
    pub fn close_docs(&mut self, keys: Vec<DocKey>, window: &mut Window, cx: &mut Context<Self>) {
        for key in &keys {
            if let Some(i) = self.doc_index(key)
                && let Some(e) = self.docs[i].editor(cx)
                && let Some(task) = e.update(cx, |e, cx| e.autosave_now(cx))
            {
                task.detach();
            }
        }
        let (ask, quiet): (Vec<DocKey>, Vec<DocKey>) = keys
            .into_iter()
            .partition(|key| self.doc_index(key).is_some_and(|i| self.docs[i].needs_asking(cx)));
        for key in &quiet {
            if let Some(i) = self.doc_index(key) {
                self.remove_doc(i, window, cx);
            }
        }
        match ask.as_slice() {
            [] => {}
            [one] => {
                if let Some(i) = self.doc_index(one) {
                    self.close_doc(i, window, cx);
                }
            }
            many => {
                let titles: Vec<String> = many
                    .iter()
                    .filter_map(|k| self.doc_index(k).map(|i| self.docs[i].title(cx)))
                    .collect();
                let mut body = String::new();
                for t in &titles {
                    body.push_str(&format!("  {t}\n"));
                }
                body.push_str("\nYour changes are lost if you don't save them.");
                let weak = cx.entity().downgrade();
                let (weak2, ask2) = (weak.clone(), many.to_vec());
                let ask = many.to_vec();
                let prompt = Prompt::new(format!("Save changes to {} files?", titles.len()), body)
                    .cancel()
                    .button("Don't Save", ButtonStyle::Outline, move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            for key in &ask {
                                if let Some(i) = this.doc_index(key) {
                                    this.remove_doc(i, window, cx);
                                }
                            }
                            this.save_soon(cx);
                        });
                        Ok(())
                    })
                    .button("Save All", ButtonStyle::Primary, move |_, window, cx| {
                        let _ = weak2.update(cx, |this, cx| {
                            for key in &ask2 {
                                if let Some(i) = this.doc_index(key) {
                                    if let Some(e) = this.docs[i].editor(cx) {
                                        e.update(cx, |e, cx| e.save(window, cx));
                                    }
                                    this.remove_doc(i, window, cx);
                                }
                            }
                            this.save_soon(cx);
                        });
                        Ok(())
                    });
                self.show_prompt(prompt, window, cx);
            }
        }
        self.save_soon(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn file(name: &str) -> DocKey {
        DocKey::File { path: PathBuf::from(format!("/p/{name}")) }
    }

    fn diff(name: &str) -> DocKey {
        DocKey::GitDiff {
            repo: PathBuf::from("/p"),
            path: name.into(),
            diff: anveg_core::git::DiffKind::Unstaged,
        }
    }

    #[test]
    fn picks_around_the_clicked_tab() {
        let keys = vec![file("a"), diff("b"), file("c"), diff("d")];
        assert_eq!(pick(&keys, 2, Which::This), vec![file("c")]);
        assert_eq!(pick(&keys, 2, Which::Others), vec![file("a"), diff("b"), diff("d")]);
        assert_eq!(pick(&keys, 2, Which::Left), vec![file("a"), diff("b")]);
        assert_eq!(pick(&keys, 2, Which::Right), vec![diff("d")]);
        assert_eq!(pick(&keys, 2, Which::Diffs), vec![diff("b"), diff("d")]);
        assert_eq!(pick(&keys, 2, Which::All), keys);
    }

    #[test]
    fn nothing_beyond_the_ends() {
        let keys = vec![file("a"), file("b")];
        assert!(pick(&keys, 0, Which::Left).is_empty());
        assert!(pick(&keys, 1, Which::Right).is_empty());
        assert!(pick(&keys, 0, Which::Diffs).is_empty());
    }

    #[test]
    fn commits_and_compares_are_diff_tabs() {
        assert!(is_diff(&DocKey::Commit { repo: PathBuf::from("/p"), sha: "abc".into(), title: String::new() }));
        assert!(is_diff(&DocKey::Compare { path: PathBuf::from("/p/a") }));
        assert!(!is_diff(&file("a")));
        assert!(!is_diff(&DocKey::Merge { repo: PathBuf::from("/p"), path: "a".into() }));
    }
}
