//! Keeps gpui-component's theme in step with gpui-cn's.
//!
//! The app is styled by gpui-cn. gpui-component is used only for the code
//! editor, the diff view and the Markdown renderer (Phase 4), which read
//! gpui-component's own theme global. This copies gpui-cn's mode, fonts and
//! main colors into it, then lets gpui-cn project its theme onto gpui-base
//! again (both libraries write that projection; gpui-cn's must win so the
//! scrollbars and resize handles look the same everywhere).

use gpui_cn::ActiveTheme as _;
use gpui_kit::App;
use gpui_kit::component::{Theme as CTheme, ThemeMode};

/// Copy gpui-cn's appearance into gpui-component's theme. Cheap when
/// nothing changed.
pub fn sync(cx: &mut App) {
    let t = cx.theme();
    let dark = t.is_dark();
    let colors = [
        t.background(),
        t.foreground(),
        t.border(),
        t.muted(),
        t.muted_foreground(),
        t.accent(),
        t.accent_foreground(),
        t.primary(),
        t.primary_foreground(),
        t.secondary(),
        t.secondary_foreground(),
        t.destructive(),
        t.input(),
        t.ring(),
        t.selection(),
    ];
    let font = t.font_family().clone();
    let mono = t.mono_font_family().clone();
    let [
        background,
        foreground,
        border,
        muted,
        muted_foreground,
        accent,
        accent_foreground,
        primary,
        primary_foreground,
        secondary,
        secondary_foreground,
        destructive,
        input,
        ring,
        selection,
    ] = colors;

    let mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    let current = CTheme::global(cx);
    let up_to_date = current.mode == mode
        && current.background == background
        && current.font_family == font
        && current.mono_font_family == mono;
    if up_to_date {
        return;
    }
    if current.mode != mode {
        CTheme::change(mode, None, cx);
    }
    CTheme::update(cx, |c| {
        c.font_family = font;
        c.mono_font_family = mono;
        c.mono_font_size = gpui_kit::px(13.);
        c.background = background;
        c.foreground = foreground;
        c.border = border;
        c.muted = muted;
        c.muted_foreground = muted_foreground;
        c.accent = accent;
        c.accent_foreground = accent_foreground;
        c.primary = primary;
        c.primary_foreground = primary_foreground;
        c.secondary = secondary;
        c.secondary_foreground = secondary_foreground;
        c.danger = destructive;
        c.input = input;
        c.ring = ring;
        c.selection = selection;
        c.popover = background;
        c.popover_foreground = foreground;
        c.list_hover = accent;
        c.list_active = selection;
        c.caret = foreground;
    });
    // gpui-cn owns the gpui-base projection.
    gpui_cn::Theme::update(cx, |_| {});
}

/// Apply the Appearance setting. gpui-cn follows macOS in System mode;
/// the observer installed by [`follow`] copies the result on.
pub fn apply(appearance: anveg_core::config::Appearance, cx: &mut App) {
    use anveg_core::config::Appearance;
    // The development override (ANVEG_THEME, see main.rs) wins.
    if cfg!(debug_assertions) && std::env::var_os("ANVEG_THEME").is_some_and(|v| !v.is_empty()) {
        return;
    }
    let mode = match appearance {
        Appearance::System => gpui_cn::ThemeMode::System,
        Appearance::Light => gpui_cn::ThemeMode::Light,
        Appearance::Dark => gpui_cn::ThemeMode::Dark,
    };
    if gpui_cn::Theme::global(cx).mode != mode {
        gpui_cn::Theme::change(mode, cx);
    }
}

/// Keep gpui-component in step whenever gpui-cn's theme changes: the
/// Appearance setting, or macOS switching between light and dark.
pub fn follow(cx: &mut App) {
    sync(cx);
    // Only when light/dark or the colors change: `sync` itself updates
    // gpui-cn's theme (which calls this again), and gpui-component renames
    // the UI font to the one it resolves, so its own check never settles.
    let mut last = (cx.theme().is_dark(), cx.theme().background());
    cx.observe_global::<gpui_cn::Theme>(move |cx| {
        let now = (cx.theme().is_dark(), cx.theme().background());
        if now != last {
            last = now;
            sync(cx);
        }
    })
    .detach();
}
