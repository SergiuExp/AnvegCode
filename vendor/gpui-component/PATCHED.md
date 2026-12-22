# gpui-component 0.8.1, patched for Anveg Code

This is the published `gpui-component` 0.8.1 crate (Apache-2.0, https://github.com/longbridge/gpui-kit), unchanged except for the changes described here. The workspace's `Cargo.toml` uses it in place of the crates.io copy through `[patch.crates-io]`. It is excluded from the workspace, so the app's lints and tests don't run over it. The patched code is marked "Anveg patch".

## Change 1: tooltips in windows without gpui-component's window state

gpui-component's tooltips (`Button::tooltip`, and every widget built on its `ManagedTooltipExt`) are shown through gpui-component's own `WindowState`, a plugin on gpui-base's `Root`. Anveg Code doesn't install that plugin: gpui-cn's plugin draws the window's overlays, including tooltips. So every gpui-component tooltip was dropped silently. That included the editor's Find bar, whose buttons also had no tooltips at all.

- `src/root.rs`: `set_tooltip_overlay_fallback` registers a function that finds another tooltip overlay (a `gpui_base::TooltipOverlay`) for a window. `WindowState::tooltip_overlay` and `tooltip_overlay_for_trigger` use it when the window has no gpui-component state. The fallback remembers which trigger is hovered in each window, so leaving an old trigger after entering a new one doesn't hide the new tooltip. Exported from `src/lib.rs`.
- `src/input/search.rs`: the Find bar's buttons get tooltips: Match case, Replace (⌘R), Previous match (⇧↩), Next match (↩), Close (Esc).

The app calls `set_tooltip_overlay_fallback(gpui_cn::TooltipHost::overlay, cx)` at start (`crates/anveg_app/src/tooltip_guard.rs`).

Not covered: gpui-component's own press-to-dismiss state lives in its `WindowState`, so in such windows it's a no-op. A click still hides the tooltip (gpui-component hides the overlay on mouse down), and the app's tooltip guard keeps it hidden until the pointer moves away.

## Change 2: typing in a large file doesn't walk every function

After each key, the editor asks the syntax tree which foldable blocks the edit touched. `extract_fold_ranges_in_range` looked at every top-level item in the file to find out: 6 ms per key in a 5 MB Rust file.

- `src/highlighter/input_adapter.rs`: it now goes straight to the first item that reaches the edited range and stops after the last one (2 µs in the same file). The result is the same.

## Tests

The crate's own tests can't run from this copy: they read icons, fixtures and theme files from the gpui-kit repository that aren't part of the published crate (`include_str!("../../../../themes/…")` and similar). The changes are covered by the app's build and checked by hand (see docs/PROGRESS.md).

## Removing it

When gpui-kit is upgraded:
1. delete `vendor/gpui-component`;
2. remove its `[patch.crates-io]` entry and its `exclude` entry from `Cargo.toml`;
3. remove the row from `THIRD_PARTY.md` and the `set_tooltip_overlay_fallback` call from `tooltip_guard.rs`;
4. check that the editor's Find bar buttons show tooltips, and that typing in a 5 MB source file is as quick as in a small one, or patch again.
