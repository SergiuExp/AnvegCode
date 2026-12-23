//! File events in batches, without polling.
//!
//! A thread sleeps on a channel until the system reports a change, collects
//! what else arrives within the delay, and hands over the batch. With
//! nothing changing it never wakes. (`notify-debouncer-full`, used before,
//! wakes every quarter of its delay forever, and on macOS walks and keeps a
//! list of every file under a watched folder.)

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::Result;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher as _};

/// What changed within one delay.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    pub paths: BTreeSet<PathBuf>,
    /// The system dropped events: anything watched may have changed.
    pub rescan: bool,
}

impl Batch {
    fn is_empty(&self) -> bool {
        self.paths.is_empty() && !self.rescan
    }

    fn add(&mut self, event: notify::Result<Event>) {
        match event {
            Ok(event) => {
                if event.need_rescan() {
                    self.rescan = true;
                }
                // Reading a file is reported as an access event on Linux;
                // reacting to it would refresh forever.
                if is_change(&event.kind) {
                    self.paths.extend(event.paths);
                }
            }
            Err(error) => tracing::warn!(%error, "file watcher error"),
        }
    }
}

/// Whether an event is a real change (not just a read).
fn is_change(kind: &notify::EventKind) -> bool {
    !matches!(kind, notify::EventKind::Access(_))
}

/// A file watcher that reports changes in batches. Dropping it stops it.
pub struct Debouncer {
    // These own the sending ends of the channel: when they go, the thread
    // ends.
    watcher: RecommendedWatcher,
    tx: Sender<notify::Result<Event>>,
}

impl Debouncer {
    /// `on_batch` runs on the debouncer's own thread, `delay` after the
    /// first change of a burst; changes after that make the next batch.
    pub fn new(delay: Duration, on_batch: impl FnMut(Batch) + Send + 'static) -> Result<Self> {
        let (tx, rx) = channel();
        let events = tx.clone();
        let watcher = notify::recommended_watcher(move |event| {
            let _ = events.send(event);
        })?;
        std::thread::Builder::new()
            .name("anveg-fs-events".to_owned())
            .spawn(move || run(&rx, delay, on_batch))?;
        Ok(Self { watcher, tx })
    }

    pub fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        self.watcher.watch(path, mode)
    }

    pub fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        self.watcher.unwatch(path)
    }

    /// Report a [`Batch::rescan`], as when the system dropped events.
    pub fn look_again(&self) {
        let event = Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan);
        let _ = self.tx.send(Ok(event));
    }
}

fn run(rx: &Receiver<notify::Result<Event>>, delay: Duration, mut on_batch: impl FnMut(Batch)) {
    while let Ok(first) = rx.recv() {
        let mut batch = Batch::default();
        batch.add(first);
        if batch.is_empty() {
            continue;
        }
        let deadline = Instant::now() + delay;
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(event) => batch.add(event),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // A steady stream must not hold the batch back.
            if Instant::now() >= deadline {
                break;
            }
        }
        on_batch(batch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, Flag};
    use notify::EventKind;

    fn created(path: &str) -> notify::Result<Event> {
        Ok(Event::new(EventKind::Create(CreateKind::File)).add_path(path.into()))
    }

    #[test]
    fn reads_are_not_changes() {
        assert!(!is_change(&EventKind::Access(AccessKind::Any)));
        assert!(is_change(&EventKind::Create(CreateKind::File)));
    }

    #[test]
    fn collects_a_burst_and_ends_with_the_sender() -> Result<()> {
        let (tx, rx) = channel();
        let (out, batches) = channel();
        let thread = std::thread::spawn(move || {
            run(&rx, Duration::from_millis(50), move |b| {
                let _ = out.send(b);
            })
        });
        // A read alone makes no batch.
        tx.send(Ok(Event::new(EventKind::Access(AccessKind::Any)).add_path("/r".into())))?;
        for p in ["/a", "/b", "/a"] {
            tx.send(created(p))?;
        }
        let batch = batches.recv_timeout(Duration::from_secs(5))?;
        assert_eq!(batch.paths, BTreeSet::from(["/a".into(), "/b".into()]));
        assert!(!batch.rescan);
        // Lost events are reported even though they name no path.
        tx.send(Ok(Event::new(EventKind::Other).set_flag(Flag::Rescan)))?;
        assert!(batches.recv_timeout(Duration::from_secs(5))?.rescan);
        drop(tx);
        assert!(thread.join().is_ok());
        Ok(())
    }

    #[test]
    fn a_steady_stream_still_reports() -> Result<()> {
        let (tx, rx) = channel();
        let (out, batches) = channel();
        std::thread::spawn(move || {
            run(&rx, Duration::from_millis(50), move |b| {
                let _ = out.send(b);
            })
        });
        let end = Instant::now() + Duration::from_millis(400);
        while Instant::now() < end {
            tx.send(created("/a"))?;
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(batches.try_iter().count() >= 3);
        Ok(())
    }
}
