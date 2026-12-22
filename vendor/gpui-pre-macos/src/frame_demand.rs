//! Anveg patch: when a window may stop asking for frames.
//!
//! No platform code in here, so its tests run anywhere (see PATCHED.md).

use std::cell::Cell;

/// How many display refreshes in a row may go by with nothing to draw
/// before the window leaves the display link: a quarter of a second at
/// 120 Hz, half a second at 60 Hz. Joining and leaving start and stop the
/// link's thread, so typing or a spinner should not do it for every frame.
const IDLE_TICKS: u32 = 30;

/// Counts the display refreshes since GPUI last wanted a frame.
#[derive(Default)]
pub(crate) struct FrameDemand {
    idle_ticks: Cell<u32>,
}

impl FrameDemand {
    /// GPUI asked for a frame, or presented one.
    pub(crate) fn wanted(&self) {
        self.idle_ticks.set(0);
    }

    /// A refresh is about to be handed to GPUI. A demand that comes in while
    /// GPUI handles it counts as new.
    pub(crate) fn begin_tick(&self) {
        self.idle_ticks.set(self.idle_ticks.get().saturating_add(1));
    }

    /// Whether the window has been idle long enough to stop.
    pub(crate) fn is_idle(&self) -> bool {
        self.idle_ticks.get() >= IDLE_TICKS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One refresh; `work` is what GPUI does with it.
    fn tick(demand: &FrameDemand, work: impl FnOnce(&FrameDemand)) -> bool {
        demand.begin_tick();
        work(demand);
        demand.is_idle()
    }

    #[test]
    fn stops_only_after_enough_idle_ticks_in_a_row() {
        let demand = FrameDemand::default();
        for _ in 1..IDLE_TICKS {
            assert!(!tick(&demand, |_| {}));
        }
        // A frame, or a retry asked for while handling one, starts over.
        assert!(!tick(&demand, |d| d.wanted()));
        for _ in 1..IDLE_TICKS {
            assert!(!tick(&demand, |_| {}));
        }
        assert!(tick(&demand, |_| {}));
        // A refresh already on its way when the link stopped changes nothing.
        assert!(tick(&demand, |_| {}));
        demand.wanted();
        assert!(!demand.is_idle());
        assert!(!tick(&demand, |_| {}));
    }

    #[test]
    fn steady_drawing_never_stops() {
        let demand = FrameDemand::default();
        for i in 0..IDLE_TICKS * 10 {
            // Every tenth refresh draws, as a spinner does.
            assert!(!tick(&demand, |d| if i % 10 == 0 { d.wanted() }));
        }
    }
}
