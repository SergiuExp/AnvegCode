//! Cursor blink cadence tied to painted frames.
//!
//! Derived from Herdr (Apache-2.0).

use std::time::Duration;

use gpui_kit::{Context, Task};

/// Half period of the cursor blink.
const PHASE: Duration = Duration::from_millis(530);

/// Anveg patch: how many times the cursor blinks off and on with nothing
/// new on the terminal (about 10 seconds) before it stays on. Every blink
/// redraws the window, so a cursor that blinks forever keeps an idle app
/// busy.
const IDLE_BLINKS: usize = 10;

/// Retained blink state for one terminal.
///
/// The next tick is scheduled from `sync`, which runs during paint, so a
/// terminal that is not painting (hidden, occluded, in an inactive window)
/// stops the cadence on its own instead of holding a free-running timer.
pub(crate) struct Blink {
    pub(crate) visible: bool,
    task: Option<Task<()>>,
    /// Anveg patch: how often it came back on since `activity` changed.
    blinks: usize,
    /// Anveg patch: the terminal's frame revision when last painted.
    activity: u64,
}

impl Blink {
    pub(crate) fn new() -> Self {
        Self {
            visible: true,
            task: None,
            blinks: 0,
            activity: 0,
        }
    }

    pub(crate) fn stop(&mut self) {
        self.task = None;
        self.visible = true;
        self.blinks = 0;
    }

    /// Called once per painted frame. Starts, continues or stops the cadence
    /// to match whether the cursor should blink.
    ///
    /// Anveg patch: a change of `activity` (the terminal's frame revision)
    /// starts the blinks over; after [`IDLE_BLINKS`] the cursor stays on.
    pub(crate) fn sync<T: 'static>(
        &mut self,
        blinking: bool,
        activity: u64,
        cx: &mut Context<T>,
        on_tick: fn(&mut T, &mut Context<T>),
    ) {
        if !blinking {
            self.stop();
            return;
        }
        if self.keep_still(activity) || self.task.is_some() {
            return;
        }
        self.task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(PHASE).await;
            let _ = view.update(cx, on_tick);
        }));
    }

    /// Advance the phase. The next tick is scheduled by the following paint.
    pub(crate) fn tick(&mut self) {
        self.task = None;
        self.visible = !self.visible;
        if self.visible {
            self.blinks += 1;
        }
    }

    /// Anveg patch: whether the terminal has been quiet long enough for the
    /// cursor to stay on. It is on at that point, so nothing needs a redraw.
    fn keep_still(&mut self, activity: u64) -> bool {
        if self.activity != activity {
            self.activity = activity;
            self.blinks = 0;
        }
        self.visible && self.blinks >= IDLE_BLINKS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_terminals_cursor_stays_on_until_something_happens() {
        let mut blink = Blink::new();
        let mut ticks = 0;
        while !blink.keep_still(7) {
            blink.tick();
            ticks += 1;
            assert!(ticks <= IDLE_BLINKS * 2);
        }
        assert_eq!(ticks, IDLE_BLINKS * 2);
        assert!(blink.visible);
        assert!(blink.keep_still(7));

        // Output, or a typed key's echo.
        assert!(!blink.keep_still(8));
        // Losing and regaining the focus.
        while !blink.keep_still(8) {
            blink.tick();
        }
        blink.stop();
        assert!(!blink.keep_still(8));
    }
}
