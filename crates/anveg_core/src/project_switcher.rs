//! The project switcher (the dropdown left of the project tabs): which
//! projects match what is typed, and what to offer for a project that is
//! not open.

use uuid::Uuid;

use crate::config::{Project, ProjectStore};
use crate::recent_windows::RecentWindows;

/// Whether a project matches the filter: every word typed appears in its
/// name or folder, ignoring case. An empty filter matches everything.
pub fn matches(query: &str, name: &str, folder: &str) -> bool {
    let name = name.to_lowercase();
    let folder = folder.to_lowercase();
    query
        .split_whitespace()
        .map(str::to_lowercase)
        .all(|word| name.contains(&word) || folder.contains(&word))
}

/// What the switcher offers for a project that is not open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// It was closed from a window that is still open: add it back to
    /// that window, or open it in a new one.
    AddToWindow(Uuid),
    /// It was closed together with its window, which had other projects
    /// that aren't open now: reopen that whole window (`window` is its id
    /// in the recent windows), or just this project.
    ReopenWindow { window: Uuid, others: Vec<Uuid> },
    /// Open it here, or in a new window.
    Open,
}

/// The offer for `project`, given the app windows open now (`open_windows`)
/// and the projects open in them (`open_projects`).
pub fn offer(
    project: &Project,
    open_windows: &[Uuid],
    open_projects: &[Uuid],
    recent: &RecentWindows,
    store: &ProjectStore,
) -> Offer {
    if let Some(window) = project.last_window
        && open_windows.contains(&window)
    {
        return Offer::AddToWindow(window);
    }
    // The most recently closed window it was in, if that brings back
    // more than this project.
    let closed_with = recent.listed(store).find_map(|w| {
        let ids = w.project_ids();
        if !ids.contains(&project.id) {
            return None;
        }
        let others: Vec<Uuid> = ids
            .into_iter()
            .filter(|id| *id != project.id && store.get(*id).is_some() && !open_projects.contains(id))
            .collect();
        (!others.is_empty()).then_some(Offer::ReopenWindow { window: w.id, others })
    });
    closed_with.unwrap_or(Offer::Open)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WindowState;
    use crate::recent_windows::RecentWindow;
    use std::path::PathBuf;

    #[test]
    fn filter_words_match_name_or_folder() {
        assert!(matches("", "api", "/x"));
        assert!(matches("API", "api-server", "/work/api"));
        assert!(matches("ser work", "api-server", "/work/api"));
        assert!(!matches("web", "api-server", "/work/api"));
    }

    #[test]
    fn offers_by_where_the_project_was() {
        let mut store = ProjectStore::default();
        let mut a = Project::new(PathBuf::from("/p/a"));
        let b = Project::new(PathBuf::from("/p/b"));
        let c = Project::new(PathBuf::from("/p/c"));
        let (ida, idb, idc) = (a.id, b.id, c.id);
        let window = Uuid::new_v4();
        a.last_window = Some(window);
        store.projects = vec![a.clone(), b, c];
        let mut recent = RecentWindows::default();
        recent.record(RecentWindow {
            id: Uuid::new_v4(),
            name: None,
            bounds: None,
            projects: [ida, idb, idc].into_iter().map(WindowState::new).collect(),
            active: 0,
            closed_at: 1,
        });
        let recent_id = recent.windows[0].id;

        // Its window is open: add it back there.
        assert_eq!(offer(&a, &[window], &[], &recent, &store), Offer::AddToWindow(window));
        // Its window is gone, but it was closed with b and c.
        assert_eq!(
            offer(&a, &[], &[], &recent, &store),
            Offer::ReopenWindow { window: recent_id, others: vec![idb, idc] }
        );
        // b and c are open again: the window would bring back nothing more.
        assert_eq!(offer(&a, &[], &[idb, idc], &recent, &store), Offer::Open);
        // Never in a window of several projects.
        let lone = Project::new(PathBuf::from("/p/d"));
        assert_eq!(offer(&lone, &[window], &[], &recent, &store), Offer::Open);
    }
}
