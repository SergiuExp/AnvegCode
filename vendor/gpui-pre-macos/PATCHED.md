# gpui-pre-macos 0.3.10, patched for Anveg Code

This is the published `gpui-pre-macos` 0.3.10 crate (Apache-2.0, the macOS part of GPUI, https://github.com/zed-industries/zed), unchanged except for the change described here. The workspace's `Cargo.toml` uses it in place of the crates.io copy through `[patch.crates-io]`. It is excluded from the workspace, so the app's lints and tests don't run over it.

## The change: an idle window stops asking for frames

A visible window followed its display's `CVDisplayLink` all the time, so the display link's thread and the app's main thread woke at every screen refresh, 60 to 120 times a second, even with nothing to draw.

GPUI already tells the platform when it needs a frame, through `PlatformWindow::frame_waker` (a change, an animation) and `schedule_frame` (also a drawn frame that only needs presenting). This crate didn't implement either. The patch does:

- `src/frame_demand.rs` (new): `FrameDemand` counts the refreshes in a row in which GPUI neither presented nor asked for a frame. After 30 the window is idle.
- `src/display_link.rs`: `WindowFrames` wraps the window's `WindowFrameSource`. An idle window leaves the display link; the link stops when no window follows it (the registry already did that). A wake joins it again, and also runs the frame callback once from the main queue, so the first frame doesn't wait for the link to start. It's kept outside the window state's lock, because GPUI may wake a window while that lock is held.
- `src/window.rs`: `MacWindow` uses `WindowFrames` for starting, stopping and closing, and implements `frame_waker` and `schedule_frame`. `draw` and `step` report presents and refreshes. Becoming visible, changing screens, resizing and activating still start the link as before.

The patched code is marked "Anveg patch". Starting the app with `ANVEG_KEEP_DISPLAY_LINK=1` turns it off.

For the app's temporary idle report (Anveg Code ▸ Measure Idle Use…), the crate also exports `set_keep_display_link`, which does the same while the app runs, and `frame_stats`, which counts refreshes, drawn frames and rejoins.

Test: `src/frame_demand.rs` has no platform code, so its tests run anywhere:

    rustc --edition 2024 --test -A dead_code -o /tmp/frame-demand vendor/gpui-pre-macos/src/frame_demand.rs && /tmp/frame-demand

`scripts/check-macos.sh` type-checks the rest.

## Removing it

gpui-pre-macos 0.3.11 and later implement `frame_waker` themselves on macOS 14 and up, with a `CADisplayLink` that pauses. When gpui-kit is upgraded to one of those:
1. delete `vendor/gpui-pre-macos`;
2. remove the `[patch.crates-io]` entry and the `exclude` entry from `Cargo.toml`;
3. remove the row from `THIRD_PARTY.md`;
4. check with `scripts/measure-idle.sh` that an idle window uses almost no CPU.
