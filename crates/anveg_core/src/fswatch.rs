//! `FsWatchService`: one shared file watcher (next phases, 0.3).
//!
//! Callers subscribe to a path and get the changed paths under it, in
//! debounced batches. Only what is visible or needed is watched: expanded
//! folders (non-recursive), open files (their folder, non-recursive) and
//! open repositories (recursive). Subscriptions are reference counted per
//! watched path; dropping a [`Subscription`] unwatches the path when nobody
//! else needs it. A path is watched once, recursively if any subscription
//! needs that.
//!
//! Bursts (Claude rewriting many files, a build) collapse into one batch per
//! debounce period, so the CPU does not spin, and with nothing changing
//! nothing runs (see [`crate::debounce`]).
//!
//! On macOS this is FSEvents, through one stream for all paths. `notify`
//! ends that stream and starts a new one, from "now", for every path added
//! or removed, so a change in between is never reported. After each restart
//! every subscriber is told to look again (it gets its own path).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::Result;
use notify::RecursiveMode;

use crate::debounce::Debouncer;

/// The debounce delay.
pub const DEBOUNCE: Duration = Duration::from_millis(150);

/// Receives batches of changed paths.
pub type Callback = Arc<dyn Fn(&[PathBuf]) + Send + Sync>;

struct Sub {
    root: PathBuf,
    /// `root` with symbolic links resolved: macOS reports such paths.
    real: PathBuf,
    recursive: bool,
    /// The watched path this subscription counts towards.
    target: Option<PathBuf>,
    callback: Callback,
}

struct Inner {
    debouncer: Option<Debouncer>,
    subs: HashMap<u64, Sub>,
    watched: HashMap<PathBuf, Watched>,
    /// Changing what is watched can lose events (macOS, see above).
    lossy: bool,
}

/// One watched path.
#[derive(Default)]
struct Watched {
    /// How many subscriptions need everything below it, and how many only
    /// its direct children.
    recursive: usize,
    flat: usize,
    /// How it is watched now; `None` when it isn't (it doesn't exist).
    mode: Option<RecursiveMode>,
}

impl Watched {
    fn wanted(&self) -> Option<RecursiveMode> {
        if self.recursive > 0 {
            Some(RecursiveMode::Recursive)
        } else if self.flat > 0 {
            Some(RecursiveMode::NonRecursive)
        } else {
            None
        }
    }

    fn count(&mut self, recursive: bool) -> &mut usize {
        if recursive { &mut self.recursive } else { &mut self.flat }
    }
}

impl Inner {
    /// Watch `path` the way its subscriptions need. The system's watcher
    /// keeps one mode per path, so this changes it instead of adding to it.
    fn sync(&mut self, path: &Path) {
        let Some(watched) = self.watched.get_mut(path) else {
            return;
        };
        let wanted = watched.wanted();
        if watched.mode != wanted
            && let Some(d) = self.debouncer.as_mut()
        {
            let mut restarted = false;
            if watched.mode.take().is_some() {
                restarted = true;
                // Fails when the folder is gone: then it isn't watched.
                let _ = d.unwatch(path);
            }
            if let Some(mode) = wanted
                && path.exists()
            {
                match d.watch(path, mode) {
                    Ok(()) => {
                        restarted = true;
                        watched.mode = Some(mode);
                    }
                    Err(error) => {
                        tracing::warn!(path = %path.display(), %error, "could not watch")
                    }
                }
            }
            if restarted && self.lossy {
                d.look_again();
            }
        }
        if wanted.is_none() {
            self.watched.remove(path);
        }
    }
}

/// The shared watcher.
pub struct FsWatchService {
    inner: Arc<Mutex<Inner>>,
    next_id: AtomicU64,
}

/// Keeps a subscription alive; dropping it unsubscribes.
pub struct Subscription {
    id: u64,
    service: Weak<Mutex<Inner>>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(inner) = self.service.upgrade() {
            unsubscribe(&inner, self.id);
        }
    }
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription").field("id", &self.id).finish()
    }
}

impl FsWatchService {
    pub fn new() -> Result<Self> {
        Self::with_loss(cfg!(target_os = "macos"))
    }

    fn with_loss(lossy: bool) -> Result<Self> {
        let inner = Arc::new(Mutex::new(Inner {
            debouncer: None,
            subs: HashMap::new(),
            watched: HashMap::new(),
            lossy,
        }));
        let weak = Arc::downgrade(&inner);
        let debouncer = Debouncer::new(DEBOUNCE, move |batch| {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            // Collect the matching callbacks, then call them without the lock
            // (a callback may subscribe or unsubscribe).
            let calls: Vec<(Callback, Vec<PathBuf>)> = match inner.lock() {
                Ok(inner) => inner
                    .subs
                    .values()
                    .filter_map(|sub| {
                        if batch.rescan {
                            // Events were lost: have it look again.
                            return Some((sub.callback.clone(), vec![sub.root.clone()]));
                        }
                        let hits: Vec<PathBuf> = batch
                            .paths
                            .iter()
                            .filter_map(|p| hit(sub, p))
                            .collect();
                        (!hits.is_empty()).then(|| (sub.callback.clone(), hits))
                    })
                    .collect(),
                Err(_) => return,
            };
            for (callback, hits) in calls {
                callback(&hits);
            }
        })?;
        if let Ok(mut i) = inner.lock() {
            i.debouncer = Some(debouncer);
        }
        Ok(Self {
            inner,
            next_id: AtomicU64::new(1),
        })
    }

    /// Watch `path` (a folder, or a file: then its folder is watched and only
    /// that file is reported). `recursive` covers everything below a folder.
    pub fn subscribe(
        &self,
        path: &Path,
        recursive: bool,
        callback: impl Fn(&[PathBuf]) + Send + Sync + 'static,
    ) -> Subscription {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let is_file = path.is_file();
        let target = if is_file {
            path.parent().map(Path::to_path_buf)
        } else {
            Some(path.to_path_buf())
        };
        let recursive = recursive && !is_file;
        let real = real_path(path, is_file);
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(target) = &target {
                *inner.watched.entry(target.clone()).or_default().count(recursive) += 1;
                inner.sync(target);
            }
            inner.subs.insert(
                id,
                Sub {
                    root: path.to_path_buf(),
                    real,
                    recursive,
                    target,
                    callback: Arc::new(callback),
                },
            );
        }
        Subscription {
            id,
            service: Arc::downgrade(&self.inner),
        }
    }

    /// How many distinct paths are watched (for tests and diagnostics).
    pub fn watched_count(&self) -> usize {
        self.inner.lock().map(|i| i.watched.len()).unwrap_or(0)
    }
}

fn unsubscribe(inner: &Mutex<Inner>, id: u64) {
    let Ok(mut inner) = inner.lock() else {
        return;
    };
    let Some(sub) = inner.subs.remove(&id) else {
        return;
    };
    let Some(target) = sub.target else {
        return;
    };
    if let Some(watched) = inner.watched.get_mut(&target) {
        let count = watched.count(sub.recursive);
        *count = count.saturating_sub(1);
    }
    inner.sync(&target);
}

/// `path` as the system reports it. A file that is itself a link keeps its
/// name: it's its folder that is watched.
fn real_path(path: &Path, is_file: bool) -> PathBuf {
    let real = if is_file {
        path.parent()
            .zip(path.file_name())
            .and_then(|(folder, name)| Some(folder.canonicalize().ok()?.join(name)))
    } else {
        path.canonicalize().ok()
    };
    real.unwrap_or_else(|| path.to_path_buf())
}

/// A changed path the subscription covers, spelled as under its own path.
fn hit(sub: &Sub, path: &Path) -> Option<PathBuf> {
    if covers(&sub.root, sub.recursive, path) {
        return Some(path.to_path_buf());
    }
    if !covers(&sub.real, sub.recursive, path) {
        return None;
    }
    let rest = path.strip_prefix(&sub.real).ok()?;
    Some(if rest.as_os_str().is_empty() {
        sub.root.clone()
    } else {
        sub.root.join(rest)
    })
}

fn covers(root: &Path, recursive: bool, path: &Path) -> bool {
    if path == root {
        return true;
    }
    if recursive {
        return path.starts_with(root);
    }
    // Non-recursive folder: direct children. File: only itself (above).
    path.parent() == Some(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn recv(rx: &mpsc::Receiver<Vec<PathBuf>>) -> Option<Vec<PathBuf>> {
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }

    #[test]
    fn folder_file_and_recursive_subscriptions() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        std::fs::create_dir(root.join("sub"))?;
        std::fs::write(root.join("a.txt"), "a")?;
        let service = FsWatchService::new()?;

        let (tx, rx) = mpsc::channel();
        let folder = service.subscribe(&root, false, move |p| {
            let _ = tx.send(p.to_vec());
        });
        let (ftx, frx) = mpsc::channel();
        let file = service.subscribe(&root.join("a.txt"), false, move |p| {
            let _ = ftx.send(p.to_vec());
        });
        // The folder and the file share one watch.
        assert_eq!(service.watched_count(), 1);

        std::fs::write(root.join("b.txt"), "b")?;
        let got = recv(&rx).unwrap_or_default();
        assert!(got.contains(&root.join("b.txt")));
        // The file subscription is not told about b.txt.
        assert!(frx.recv_timeout(Duration::from_millis(400)).is_err());

        std::fs::write(root.join("a.txt"), "changed")?;
        let got = recv(&frx).unwrap_or_default();
        assert_eq!(got, vec![root.join("a.txt")]);

        // Non-recursive: nothing from sub/.
        while rx.try_recv().is_ok() {}
        std::fs::write(root.join("sub/c.txt"), "c")?;
        let deep = rx.recv_timeout(Duration::from_millis(600)).unwrap_or_default();
        assert!(!deep.contains(&root.join("sub/c.txt")));

        let (rtx, rrx) = mpsc::channel();
        let recursive = service.subscribe(&root, true, move |p| {
            let _ = rtx.send(p.to_vec());
        });
        assert_eq!(service.watched_count(), 1);
        std::fs::write(root.join("sub/d.txt"), "d")?;
        let got = recv(&rrx).unwrap_or_default();
        assert!(got.contains(&root.join("sub/d.txt")));

        // The folder is still watched when the recursive one goes.
        drop(recursive);
        while rx.try_recv().is_ok() {}
        std::fs::write(root.join("e.txt"), "e")?;
        assert!(recv(&rx).unwrap_or_default().contains(&root.join("e.txt")));

        drop(file);
        assert_eq!(service.watched_count(), 1);
        drop(folder);
        assert_eq!(service.watched_count(), 0);
        Ok(())
    }

    /// The Git panel watches a repository, the Files tab its top folder.
    #[test]
    fn a_flat_watch_leaves_a_recursive_one_alone() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        std::fs::create_dir(root.join("sub"))?;
        let service = FsWatchService::new()?;
        let (tx, rx) = mpsc::channel();
        let _repo = service.subscribe(&root, true, move |p| {
            let _ = tx.send(p.to_vec());
        });
        for (i, keep) in [true, false].into_iter().enumerate() {
            let folder = service.subscribe(&root, false, |_| {});
            let folder = keep.then_some(folder);
            for file in [format!("top{i}.txt"), format!("sub/deep{i}.txt")] {
                while rx.try_recv().is_ok() {}
                let path = root.join(file);
                std::fs::write(&path, "x")?;
                assert!(recv(&rx).unwrap_or_default().contains(&path), "{}", path.display());
            }
            drop(folder);
        }
        Ok(())
    }

    /// On macOS each change of what is watched can swallow an event.
    #[test]
    fn a_new_watch_makes_the_others_look_again() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let (one, two) = (root.join("one"), root.join("two"));
        std::fs::create_dir(&one)?;
        std::fs::create_dir(&two)?;
        for lossy in [true, false] {
            let service = FsWatchService::with_loss(lossy)?;
            let (tx, rx) = mpsc::channel();
            let _first = service.subscribe(&one, false, move |p| {
                let _ = tx.send(p.to_vec());
            });
            let quiet = || {
                std::thread::sleep(Duration::from_millis(400));
                rx.try_iter().collect::<Vec<_>>()
            };
            quiet();
            let second = service.subscribe(&two, false, |_| {});
            let told = if lossy { vec![vec![one.clone()]] } else { Vec::new() };
            assert_eq!(quiet(), told);
            // The folder is watched already: nothing restarts.
            let third = service.subscribe(&two, false, |_| {});
            drop(third);
            assert!(quiet().is_empty());
            drop(second);
            assert_eq!(quiet(), told);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn real_paths_match_a_subscription_through_a_link() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let (real, link) = (root.join("real"), root.join("link"));
        std::fs::create_dir(&real)?;
        std::fs::write(real.join("a.txt"), "a")?;
        std::os::unix::fs::symlink(&real, &link)?;
        let sub = |path: PathBuf, recursive: bool| Sub {
            real: real_path(&path, path.is_file()),
            root: path,
            recursive,
            target: None,
            callback: Arc::new(|_| {}),
        };
        let folder = sub(link.clone(), false);
        assert_eq!(hit(&folder, &real.join("new.txt")), Some(link.join("new.txt")));
        assert_eq!(hit(&folder, &real), Some(link.clone()));
        assert_eq!(hit(&folder, &link.join("new.txt")), Some(link.join("new.txt")));
        assert_eq!(hit(&folder, &real.join("deep/new.txt")), None);
        let file = sub(link.join("a.txt"), false);
        assert_eq!(hit(&file, &real.join("a.txt")), Some(link.join("a.txt")));
        assert_eq!(hit(&file, &real.join("b.txt")), None);
        let all = sub(link.clone(), true);
        assert_eq!(hit(&all, &real.join("deep/new.txt")), Some(link.join("deep/new.txt")));
        Ok(())
    }

    #[test]
    fn bursts_are_batched() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let service = FsWatchService::new()?;
        let (tx, rx) = mpsc::channel();
        let _sub = service.subscribe(&root, true, move |p| {
            let _ = tx.send(p.len());
        });
        for i in 0..200 {
            std::fs::write(root.join(format!("f{i}.txt")), "x")?;
        }
        std::thread::sleep(Duration::from_millis(800));
        let batches: Vec<usize> = rx.try_iter().collect();
        assert!(!batches.is_empty());
        assert!(batches.len() < 20, "{} batches", batches.len());
        Ok(())
    }
}
