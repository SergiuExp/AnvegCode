//! Keeps tooltips hidden after a click until the pointer moves away, in
//! every window (a plugin on gpui-base's [`Root`]).
//!
//! gpui-cn's buttons hide their tooltip on mouse down, but ask for it again
//! on their next hover change. A button that its click disables while the
//! work runs reports a hover-leave, then a hover-enter when it is enabled
//! again, and so asks for its tooltip again. If the button is then removed
//! from under the pointer (a bar that closes once its work is done, a row
//! that goes away), it never reports the leave and the tooltip stays on
//! screen, even after the pointer moves off. macOS also keeps a tooltip
//! hidden after a click until the pointer moves; this does the same: from a
//! mouse press until the pointer has moved a few points, any tooltip the
//! window's overlay is asked to show is hidden again at once.

use gpui_kit::base::{Root, RootPlugin, TooltipOverlay};
use gpui_kit::{
    App, Context, DispatchPhase, Entity, IntoElement, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, Pixels, Point, Render, Styled as _, Subscription, Window, canvas, px,
};

/// How far the pointer may move after a press, in points, and still count
/// as resting on what it clicked (a hand on a trackpad drifts a little).
const SLOP: f32 = 6.;

/// Adds the guard to every window opened from now on. Call once, at start.
pub fn init(cx: &mut App) {
    Root::register_plugin(cx, TooltipGuard::new);
    // gpui-component's widgets (the editor's Find bar, ...) send their
    // tooltips to gpui-component's own window overlay, which this app
    // doesn't install. Our patched copy sends them to gpui-cn's instead, so
    // they show, and this guard covers them too.
    gpui_kit::component::set_tooltip_overlay_fallback(gpui_cn::TooltipHost::overlay, cx);
}

struct TooltipGuard {
    /// Where the last press was, while the pointer has not moved away.
    pressed_at: Option<Point<Pixels>>,
    overlay: Option<Entity<TooltipOverlay>>,
    _observe: Option<Subscription>,
}

impl TooltipGuard {
    fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self {
            pressed_at: None,
            overlay: None,
            _observe: None,
        }
    }

    fn hide(&self, cx: &mut App) {
        if let Some(overlay) = &self.overlay {
            overlay.update(cx, |overlay, cx| overlay.hide(cx));
        }
    }
}

impl RootPlugin for TooltipGuard {
    /// Finds the window's overlay on the first render, so the guard does not
    /// depend on being registered after gpui-cn's plugin (which makes the
    /// overlay; `anveg_term::init` registers it).
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_some() {
            return;
        }
        let Some(overlay) = gpui_cn::TooltipHost::overlay(window, cx) else {
            return;
        };
        // The overlay notifies when it shows a tooltip (right away, or after
        // its delay). Hiding it then, in the same update, means it is never
        // drawn. Hiding notifies once more, and the second hide changes
        // nothing, so this does not loop.
        self._observe = Some(cx.observe(&overlay, |this, overlay, cx| {
            if this.pressed_at.is_some() {
                overlay.update(cx, |overlay, cx| overlay.hide(cx));
            }
        }));
        self.overlay = Some(overlay);
    }
}

impl Render for TooltipGuard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let guard = cx.weak_entity();
        // Window-wide listeners, in the capture phase so a press that an
        // element stops still counts. Nothing here is drawn, so the guard
        // never notifies.
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let down = guard.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        _ = down.update(cx, |guard, cx| {
                            guard.pressed_at = Some(event.position);
                            guard.hide(cx);
                        });
                    }
                });
                let moved = guard.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        _ = moved.update(cx, |guard, _| {
                            if guard.pressed_at.is_some_and(|at| {
                                let d = at - event.position;
                                d.x.abs() > px(SLOP) || d.y.abs() > px(SLOP)
                            }) {
                                guard.pressed_at = None;
                            }
                        });
                    }
                });
                let left = guard.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        _ = left.update(cx, |guard, _| guard.pressed_at = None);
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }
}
