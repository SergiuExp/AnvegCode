# gpui-cn 0.9.0, patched for Anveg Code

This is the published `gpui-cn` 0.9.0 crate (Apache-2.0; portions derived from Muxy are MIT, see `LICENSE-MUXY`), unchanged except for the change described here. The workspace's `Cargo.toml` uses it in place of the crates.io copy through `[patch.crates-io]`. It is excluded from the workspace, so the app's lints and tests don't run over it. The patched code is marked "Anveg patch".

## The change: ⌘K clears the screen and the scrollback, as Ghostty's does

gpui-cn's `Clear` action only sent a form feed (^L) to the program. A shell then redraws its prompt at the top, but everything above stays in the scrollback, and a program that isn't a shell may ignore ^L or take it as a key. Nothing in gpui-cn's public API could erase the scrollback.

The patch does what Ghostty's `clear_screen` does (its termio `clearScreen` with history), inside the engine:

- on the alternate screen (vim, less, a full-screen program): nothing;
- at a shell prompt (known from the shell's OSC 133 marks, which gpui-cn's shell integration sets up): erase the screen and the scrollback, then send the shell a form feed so it draws its prompt, and what was typed, again;
- anywhere else: scroll the cursor's line up to the top (the lines above it go), then erase the scrollback.

Files:
- `src/terminal/input.rs`: a `TerminalInput::ClearScreen` variant.
- `src/terminal/core.rs`: its handling in `Core::input`, and three tests (`clear_screen_*`: away from a prompt, at a prompt, on the alternate screen).
- `src/terminal/state.rs`: `TerminalState::clear_screen`, which also drops the selection.
- `src/terminal/element.rs`: the `Clear` action calls `clear_screen` (it called `clear`, the form feed, which is still there).
- `src/terminal/mod.rs`: the `Clear` action's description.

Run the crate's tests with the `ghostty` feature, outside the workspace's target directory, and delete it afterwards (it takes about 3 GB):

```bash
cd vendor/gpui-cn && CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=../../target/vendor-test cargo test --features ghostty --lib
```

All 256 pass with the patch.

## Removing it

When gpui-cn is upgraded:
1. check whether its `Clear` erases the scrollback now; if it doesn't, patch again;
2. delete `vendor/gpui-cn`;
3. remove its `[patch.crates-io]` entry and its `exclude` entry from `Cargo.toml`, and its row from `THIRD_PARTY.md`;
4. check ⌘K and the terminal's right-click Clear (docs/PROGRESS.md has the checklist).
