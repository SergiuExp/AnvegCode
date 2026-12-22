//! Temporary: Anveg Code ▸ Measure Idle Use… measures what the app costs
//! while it is left alone, with GPUI's pausing of idle windows on and off in
//! turn, and offers the result as text to copy
//! ([`anveg_core::idle_report`]). Remove it, with that module and the
//! patch's counters, once the display-link patch is decided.
//!
//! While it measures, nothing of its own is on screen or running but one
//! timer: anything else would be measured too.

use std::time::Duration;

use anveg_core::idle_report::{self, Frames, Part, Sample};
use anveg_core::status::SessionStatus;
use gpui_kit::{AnyWindowHandle, App, AsyncApp, ClipboardItem, Global, PromptLevel};

use crate::model::model;

/// Before the first part: longer than carets keep blinking (10 seconds).
const FIRST_WAIT: Duration = Duration::from_secs(15);
/// After each switch, for the windows to follow it.
const WAIT: Duration = Duration::from_secs(5);
const PART: Duration = Duration::from_secs(30);
/// On and off twice, so a slow change in the background shows up as a
/// difference between two parts of the same kind.
const PARTS: [bool; 4] = [true, false, true, false];

/// Set while a measurement runs.
struct Measuring;
impl Global for Measuring {}

/// Ask first, then measure.
pub fn start(cx: &mut App) {
    if cx.has_global::<Measuring>() {
        return tell(
            "Already measuring",
            "The report appears when it's finished. Leave the app alone until then.",
            cx,
        );
    }
    let Some(window) = front_window(cx) else { return };
    let answer = window.update(cx, |_, window, cx| {
        window.prompt(
            PromptLevel::Info,
            "Measure idle use?",
            Some(
                "This takes about 2½ minutes. Let running sessions finish first.\n\n\
                 Until the report appears, keep this window in view and in front, and don't touch the \
                 mouse or the keyboard. Nothing is shown while it measures.",
            ),
            &["Start", "Cancel"],
            cx,
        )
    });
    let Ok(answer) = answer else { return };
    cx.spawn(async move |cx| {
        if !matches!(answer.await, Ok(0)) {
            return;
        }
        let started = cx.update(|cx| {
            let free = !cx.has_global::<Measuring>();
            cx.set_global(Measuring);
            free
        });
        if started {
            let text = measure(cx).await;
            tracing::info!("{text}");
            cx.update(|cx| {
                cx.remove_global::<Measuring>();
                show(text, cx);
            });
        }
    })
    .detach();
}

async fn measure(cx: &mut AsyncApp) -> String {
    let before = cx.update(|cx| about(cx));
    let mut parts = Vec::new();
    let mut normal = None;
    for pausing in PARTS {
        let was = set_pausing(pausing);
        let first = normal.is_none();
        normal.get_or_insert(was);
        // A paused window notices at its next frame.
        cx.update(|cx| cx.refresh_windows());
        cx.background_executor()
            .timer(if first { FIRST_WAIT } else { WAIT })
            .await;
        let (start, clock) = (sample(), std::time::Instant::now());
        cx.background_executor().timer(PART).await;
        parts.push(Part {
            pausing,
            time: clock.elapsed(),
            start,
            end: sample(),
        });
    }
    set_pausing(normal.unwrap_or(true));
    let after = cx.update(|cx| {
        cx.refresh_windows();
        about(cx)
    });
    let mut lines = vec![
        ("App", app_version()),
        ("System", idle_report::system()),
        ("Open", before.clone()),
    ];
    if after != before {
        lines.push(("Open at the end", after));
    }
    idle_report::report(&lines, &parts)
}

fn app_version() -> String {
    let build = if cfg!(debug_assertions) { "debug" } else { "release" };
    format!("{} ({build})", env!("CARGO_PKG_VERSION"))
}

/// What is open, in numbers: it explains the result, and holds no names.
fn about(cx: &App) -> String {
    let m = model(cx).read(cx);
    let (mut live, mut working) = (0, 0);
    for view in m.windows.iter().filter_map(|w| w.view.upgrade()) {
        for running in view.read(cx).running.values().filter(|r| r.is_live()) {
            live += 1;
            working += usize::from(running.status == SessionStatus::Working);
        }
    }
    let blink = if m.settings.terminal.cursor_blink { "on" } else { "off" };
    format!(
        "{} windows, {} projects, {live} running sessions ({working} working), terminal cursor blink {blink}, app in front: {}",
        cx.windows().len(),
        m.windows.len(),
        if cx.active_window().is_some() { "yes" } else { "no" },
    )
}

fn show(text: String, cx: &mut App) {
    let Some(window) = front_window(cx) else { return };
    let trusted = !text.contains("\nWarning: ");
    let answer = window.update(cx, |_, window, cx| {
        window.prompt(
            PromptLevel::Info,
            "The idle report is ready",
            Some(if trusted {
                "Copy it and paste it to Claude. It holds numbers only: no names, paths or accounts."
            } else {
                "This run may not be usable: the window wasn't in view, or the app was busy. The report says \
                 which. Copy it anyway, or measure again."
            }),
            &["Copy Report", "Close"],
            cx,
        )
    });
    let Ok(answer) = answer else { return };
    cx.spawn(async move |cx| {
        if matches!(answer.await, Ok(0)) {
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
        }
    })
    .detach();
}

fn tell(title: &str, body: &str, cx: &mut App) {
    if let Some(window) = front_window(cx) {
        let _ = window.update(cx, |_, window, cx| {
            drop(window.prompt(PromptLevel::Info, title, Some(body), &["OK"], cx));
        });
    }
}

fn front_window(cx: &App) -> Option<AnyWindowHandle> {
    cx.active_window().or_else(|| cx.windows().first().copied())
}

fn sample() -> Sample {
    Sample {
        frames: frames(),
        ..idle_report::sample()
    }
}

#[cfg(target_os = "macos")]
fn frames() -> Option<Frames> {
    let s = gpui_macos::frame_stats();
    Some(Frames {
        refreshes: s.refreshes,
        drawn: s.presented,
        joins: s.joins,
    })
}

#[cfg(not(target_os = "macos"))]
fn frames() -> Option<Frames> {
    None
}

/// Whether idle windows pause; returns what it was.
#[cfg(target_os = "macos")]
fn set_pausing(on: bool) -> bool {
    !gpui_macos::set_keep_display_link(!on)
}

/// Only the macOS backend pauses.
#[cfg(not(target_os = "macos"))]
fn set_pausing(_: bool) -> bool {
    true
}
