//! Rollback, as in IntelliJ: put files back as they are in the last
//! commit, throwing away staged and unstaged changes. For one file, a
//! folder (with every repository inside it) or a whole repository, from the
//! Files tab's menu and the Git tab.
//!
//! New files added to git are unstaged but kept, files not in git are left
//! alone, and conflicts are left for the Git tab. A copy of every file that
//! is overwritten goes to the Trash first ([`anveg_core::git::Git::rollback`]).

use std::path::{Path, PathBuf};

use anveg_core::git::RolledBack;
use gpui_kit::{App, AppContext as _, Context, EventEmitter};

use crate::git_panel::GitStore;
use crate::model::model;
use crate::workspace::{ButtonStyle, Prompt, WorkspaceEvent};

/// How many paths the confirmation lists by name.
const LISTED: usize = 8;

/// The paths to roll back in one repository.
#[derive(Clone, Debug)]
pub struct Target {
    pub repo: PathBuf,
    pub paths: Vec<String>,
}

/// What a Rollback would do.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub targets: Vec<Target>,
    /// Conflicted files it leaves alone.
    pub conflicts: usize,
}

impl Plan {
    /// Rollback of `path` (a file, a folder, a project folder): the changes
    /// under it in the repository it is in, and in every repository inside
    /// it. Empty while the status is not known.
    pub fn of(store: &GitStore, path: &Path) -> Self {
        let mut plan = Self::default();
        let innermost = store
            .repos
            .iter()
            .filter(|r| path.starts_with(&r.root))
            .max_by_key(|r| r.root.as_os_str().len());
        if let Some(repo) = innermost
            && let Some(status) = &repo.status
            && let Ok(rel) = path.strip_prefix(&repo.root)
        {
            let rel = rel.to_string_lossy();
            let rel = if rel.is_empty() { "." } else { rel.as_ref() };
            plan.add(repo.root.clone(), status.rollback_paths(rel), status.conflicts_under(rel));
        }
        for repo in &store.repos {
            if repo.root != path
                && repo.root.starts_with(path)
                && let Some(status) = &repo.status
            {
                plan.add(repo.root.clone(), status.rollback_paths("."), status.conflicts_under("."));
            }
        }
        plan
    }

    /// Rollback of everything in one repository.
    pub fn repo(store: &GitStore, root: &Path) -> Self {
        let mut plan = Self::default();
        if let Some(status) = store.repos.iter().find(|r| r.root == root).and_then(|r| r.status.as_ref()) {
            plan.add(root.to_path_buf(), status.rollback_paths("."), status.conflicts_under("."));
        }
        plan
    }

    fn add(&mut self, repo: PathBuf, paths: Vec<String>, conflicts: usize) {
        self.conflicts += conflicts;
        if !paths.is_empty() {
            self.targets.push(Target { repo, paths });
        }
    }

    /// How many files it would put back or unstage.
    pub fn files(&self) -> usize {
        self.targets.iter().map(|t| t.paths.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    /// The confirmation's text: what goes back, then what is kept.
    fn body(&self) -> String {
        let several = self.targets.len() > 1;
        let names: Vec<String> = self
            .targets
            .iter()
            .flat_map(|t| {
                let repo = t.repo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                t.paths.iter().map(move |p| if several { format!("{repo}/{p}") } else { p.clone() })
            })
            .collect();
        if let [name] = names.as_slice() {
            let mut body = format!(
                "{name} goes back to how it is in the last commit, throwing away your changes, staged or not. \
                 If you added it to git since, it is only unstaged and stays on disk. \
                 A copy goes to the Trash first, so you can get it back."
            );
            self.add_conflicts(&mut body);
            return body;
        }
        let mut body = String::from(
            "These go back to how they are in the last commit, throwing away your changes, staged or not:\n",
        );
        for name in names.iter().take(LISTED) {
            body.push_str(&format!("  {name}\n"));
        }
        if names.len() > LISTED {
            body.push_str(&format!("  … and {} more\n", names.len() - LISTED));
        }
        body.push_str(
            "\nNew files you added to git are unstaged but kept. Files not in git are left alone. \
             A copy of each changed file goes to the Trash first, so you can get it back.",
        );
        self.add_conflicts(&mut body);
        body
    }

    fn add_conflicts(&self, body: &mut String) {
        if self.conflicts > 0 {
            body.push_str(&format!(
                "\n\n{} conflicted {} left as {}: resolve or abort in the Git tab.",
                self.conflicts,
                if self.conflicts == 1 { "file is" } else { "files are" },
                if self.conflicts == 1 { "it is" } else { "they are" },
            ));
        }
    }
}

/// Ask, then roll back `plan` in the background. `what` names what was
/// picked ("a.txt", "src", "the project"). `emitter` reports the outcome
/// (a toast, or the error) and asks for a git refresh.
pub fn confirm<T: EventEmitter<WorkspaceEvent>>(plan: Plan, what: String, cx: &mut Context<T>) {
    if plan.is_empty() {
        return;
    }
    let n = plan.files();
    let single = plan.targets.first().and_then(|t| t.paths.first()).filter(|_| n == 1);
    let title = match single {
        Some(path) => format!("Rollback {path}?"),
        None => format!("Rollback {n} files in {what}?"),
    };
    let weak = cx.entity().downgrade();
    let body = plan.body();
    let prompt = Prompt::new(title, body).cancel().button(
        "Rollback",
        ButtonStyle::Destructive,
        move |_, _, cx: &mut App| {
            let plan = plan.clone();
            let weak = weak.clone();
            let git = model(cx).read(cx).git();
            let task = cx.background_spawn(async move {
                let mut done = RolledBack::default();
                for t in &plan.targets {
                    let r = git.rollback(&t.repo, &t.paths, true).map_err(|e| (t.repo.clone(), e))?;
                    done.restored += r.restored;
                    done.unstaged += r.unstaged;
                }
                Ok::<_, (PathBuf, anyhow::Error)>(done)
            });
            cx.spawn(async move |cx| {
                let result = task.await;
                let _ = weak.update(cx, |_, cx| {
                    match result {
                        Ok(done) => cx.emit(WorkspaceEvent::Toast(toast(done).into())),
                        Err((repo, e)) => cx.emit(WorkspaceEvent::Prompt(Prompt::message(
                            "Could not roll back",
                            format!("In {}: {e:#}", repo.display()),
                        ))),
                    }
                    // Also after an error: an earlier repository may be done.
                    cx.emit(WorkspaceEvent::GitChanged);
                });
            })
            .detach();
            Ok(())
        },
    );
    cx.emit(WorkspaceEvent::Prompt(prompt));
}

fn toast(done: RolledBack) -> String {
    let files = |n: usize| if n == 1 { "1 file".to_owned() } else { format!("{n} files") };
    match (done.restored, done.unstaged) {
        (r, 0) => format!("Rolled back {}. Copies are in the Trash.", files(r)),
        (0, u) => format!("Unstaged {} (kept on disk).", files(u)),
        (r, u) => format!(
            "Rolled back {} and unstaged {} (kept on disk). Copies are in the Trash.",
            files(r),
            files(u)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_names_what_happened() {
        let t = |restored, unstaged| toast(RolledBack { restored, unstaged });
        assert_eq!(t(1, 0), "Rolled back 1 file. Copies are in the Trash.");
        assert_eq!(t(0, 2), "Unstaged 2 files (kept on disk).");
        assert_eq!(
            t(3, 1),
            "Rolled back 3 files and unstaged 1 file (kept on disk). Copies are in the Trash."
        );
    }

    #[test]
    fn body_lists_a_few_and_counts_the_rest() {
        let plan = Plan {
            targets: vec![Target {
                repo: PathBuf::from("/p/app"),
                paths: (0..10).map(|i| format!("f{i}.rs")).collect(),
            }],
            conflicts: 1,
        };
        let body = plan.body();
        assert!(body.contains("  f7.rs\n"));
        assert!(!body.contains("f8.rs"));
        assert!(body.contains("… and 2 more"));
        assert!(body.contains("1 conflicted file is left as it is"));
        assert_eq!(plan.files(), 10);
    }

    #[test]
    fn body_for_one_file_names_it() {
        let plan = Plan {
            targets: vec![Target {
                repo: PathBuf::from("/p/app"),
                paths: vec!["README.md".into()],
            }],
            conflicts: 0,
        };
        let body = plan.body();
        assert!(body.starts_with("README.md goes back to how it is in the last commit"));
        assert!(!body.contains("conflicted"));
    }
}
