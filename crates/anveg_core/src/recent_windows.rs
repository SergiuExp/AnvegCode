//! `recent-windows.json`: app windows with several project tabs that were
//! closed, so File ▸ Open Recent and the welcome window can bring one back
//! whole (its tabs, their layout, its name and frame), besides reopening
//! each project on its own.
//!
//! Only closing a window adds one (quitting keeps windows in `state.json`
//! instead). Reopening a window takes it off the list; closing it again
//! puts it back at the top.

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::atomic;
use crate::config::{ProjectStore, SavedBounds, WindowState};

/// How many closed windows are kept.
pub const MAX: usize = 10;

/// A closed app window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecentWindow {
    pub id: Uuid,
    /// The name the user gave it; `None` names it after its projects.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub bounds: Option<SavedBounds>,
    /// Each project tab's state (open files, sidebar tab, split…), in tab
    /// order.
    pub projects: Vec<WindowState>,
    /// The tab that was shown (`projects[active]`).
    #[serde(default)]
    pub active: usize,
    /// Unix milliseconds.
    pub closed_at: i64,
}

impl RecentWindow {
    pub fn project_ids(&self) -> Vec<Uuid> {
        self.projects.iter().map(|p| p.project_id).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentWindows {
    /// Most recently closed first.
    pub windows: Vec<RecentWindow>,
}

impl RecentWindows {
    pub fn load(path: &Path) -> Self {
        atomic::read_json_or_default(path)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        atomic::write_json(path, self)
    }

    /// A window was closed. Kept when it had at least two project tabs
    /// (one project is just a recent project). Its sessions were stopped,
    /// so none is resumed when it comes back. The same projects closed
    /// again replace the older entry. True when the list changed.
    pub fn record(&mut self, mut window: RecentWindow) -> bool {
        if window.projects.len() < 2 {
            return false;
        }
        for p in &mut window.projects {
            p.running_sessions.clear();
        }
        window.active = window.active.min(window.projects.len() - 1);
        let mut ids = window.project_ids();
        ids.sort_unstable();
        self.windows.retain(|w| {
            let mut other = w.project_ids();
            other.sort_unstable();
            other != ids
        });
        self.windows.insert(0, window);
        self.windows.truncate(MAX);
        true
    }

    /// Take a window off the list, to reopen it.
    pub fn take(&mut self, id: Uuid) -> Option<RecentWindow> {
        let i = self.windows.iter().position(|w| w.id == id)?;
        Some(self.windows.remove(i))
    }

    /// Remove a window from the list. True when it was there.
    pub fn forget(&mut self, id: Uuid) -> bool {
        self.take(id).is_some()
    }

    /// The windows worth listing: those with at least two projects still
    /// known (a project removed from the recent list is gone from them).
    pub fn listed<'a>(&'a self, projects: &'a ProjectStore) -> impl Iterator<Item = &'a RecentWindow> {
        self.windows.iter().filter(move |w| {
            w.projects
                .iter()
                .filter(|p| projects.get(p.project_id).is_some())
                .count()
                >= 2
        })
    }

    /// Drop the windows that can no longer be listed. True when any was.
    pub fn prune(&mut self, projects: &ProjectStore) -> bool {
        let keep: Vec<Uuid> = self.listed(projects).map(|w| w.id).collect();
        let before = self.windows.len();
        self.windows.retain(|w| keep.contains(&w.id));
        self.windows.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Project;

    fn window(ids: &[Uuid], closed_at: i64) -> RecentWindow {
        RecentWindow {
            id: Uuid::new_v4(),
            name: None,
            bounds: None,
            projects: ids.iter().map(|id| WindowState::new(*id)).collect(),
            active: 1,
            closed_at,
        }
    }

    #[test]
    fn records_windows_with_several_projects() {
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut list = RecentWindows::default();
        // One project: that's a recent project, not a window.
        assert!(!list.record(window(&[a], 1)));
        let mut w = window(&[a, b], 2);
        w.projects[0].running_sessions = vec!["s1".into()];
        assert!(list.record(w));
        assert!(list.windows[0].projects[0].running_sessions.is_empty());
        list.record(window(&[c, a], 3));
        // The same projects again, in another order: replaces the older.
        list.record(window(&[b, a], 4));
        let closed: Vec<i64> = list.windows.iter().map(|w| w.closed_at).collect();
        assert_eq!(closed, vec![4, 3]);
        for i in 0..20 {
            list.record(window(&[Uuid::new_v4(), Uuid::new_v4()], 10 + i));
        }
        assert_eq!(list.windows.len(), MAX);
        assert_eq!(list.windows[0].closed_at, 29);
    }

    #[test]
    fn lists_only_windows_with_two_known_projects() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = ProjectStore::default();
        let a = Project::new(dir.path().join("a"));
        let b = Project::new(dir.path().join("b"));
        let (ida, idb) = (a.id, b.id);
        store.projects = vec![a, b];
        let gone = Uuid::new_v4();
        let mut list = RecentWindows::default();
        list.record(window(&[ida, gone], 1));
        list.record(window(&[ida, idb, gone], 2));
        let listed: Vec<i64> = list.listed(&store).map(|w| w.closed_at).collect();
        assert_eq!(listed, vec![2]);
        assert!(list.prune(&store));
        assert_eq!(list.windows.len(), 1);
        let id = list.windows[0].id;

        let path = dir.path().join("recent-windows.json");
        list.save(&path)?;
        assert_eq!(RecentWindows::load(&path), list);
        assert!(list.take(id).is_some());
        assert!(list.windows.is_empty());
        assert!(!list.forget(id));
        Ok(())
    }
}
