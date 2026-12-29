# Progress

Newest entries at the bottom. Each milestone lists what was done, the decisions taken, known issues, and a manual test checklist.

---

## Pinned versions

| Component | Version | Source |
|---|---|---|
| Rust toolchain | **1.98.1** (pinned in `rust-toolchain.toml`; GPUI's macOS backend needs ≥ 1.98) | rustup |
| GPUI | `gpui-pre` **=0.3.10** (snapshot of Zed's `crates/gpui`, Apache-2.0) | crates.io, pinned by gpui-kit 0.8.1 |
| gpui-kit (Longbridge) | **=0.8.1**, `default-features = false`, `features = ["assets", "component", "tree-sitter-*"]` (Phase 4: gpui-component's editor, diff view, Markdown and 16 grammars) | crates.io |
| gpui-component | 0.8.1 (via gpui-kit, from Phase 4) | crates.io |
| lsp-types | **=0.97.0** (the version gpui-base's editor uses) | crates.io |
| gpui-base | 0.8.1 (via gpui-kit) | crates.io |
| gpui-cn | **=0.9.0**, `default-features = false`, `features = ["ghostty"]` | crates.io |
| libghostty-vt | 1.0.1, Ghostty commit `108cacb17ed8990840cd14abfce43d8ed8503ca1` (`ghostty-vt` / `ghostty-vt-sys` 0.9.0+ghostty-vt.1.0.1) | prebuilt XCFramework on macOS, SHA-256-checked |
| Zig | 0.17 (source builds only; not needed on macOS) | |

There are no git dependencies: everything comes from crates.io with exact `=` pins, and `Cargo.lock` is committed.

Other notable crates: `ignore` 0.4 (ignore rules in the Files tab and quick open), `nucleo-matcher` 0.3 (fuzzy matching), `similar` 2.7 (Compare), `notify` 8 (file watching), `trash` 5, `sysinfo` 0.37 (memory display), and `objc2` 0.6 / `objc2-app-kit` / `objc2-user-notifications` 0.3 (Dock badge, notifications; macOS only).

---

## M0 — Skeleton (2026-11-23)

**Done**
- Cargo workspace: `anveg_core` (no GPUI), `anveg_term`, and `anveg_app` (binary `anveg-code`).
- `deny.toml` with the section 3.2 allow-list. It checks only the macOS targets, the only ones that ship.
- Logging with `tracing` to `~/Library/Logs/Anveg Code/anveg-code.log` and stderr. GPUI's `log` records are bridged in. Startup logs `first window opened elapsed_ms=…` to measure cold start.
- `anveg_core::paths`: the app's directories (section 11), with tests.
- A GPUI window with a transparent title bar (gpui-cn `TitleBar`), using gpui-cn's theme. It follows the system light or dark mode.

**Decisions**
1. **Component library: gpui-base + gpui-cn, not Longbridge's gpui-component.** *(Confirmed by the owner on 2026-11-23.)*
   - Longbridge's library is now `gpui-kit` (gpui-base + gpui-component + assets). gpui-cn's terminal requires gpui-kit **0.8.x**, so gpui-kit is pinned at 0.8.1, not the latest 0.11.
   - gpui-component and gpui-cn each install their own theme and their own `Root` plugin (tooltip overlay, window surface). Running both would mean two competing themes in one window.
   - gpui-cn is a complete styled library on top of gpui-base: sidebar, dialogs, menus and context menus, tabs, inputs, a command palette, and folder and file pickers. It is also where the terminal lives.
   - So the app uses gpui-base (behavior) + gpui-cn (styling), and gpui-component is turned off. This also removes an MPL/0BSD dependency (`enum-iterator`) and makes the binary smaller.
   - Cost: the plan's later code editor (Phases 4–7) was going to come from gpui-component. Revisit then; gpui-kit can re-enable `component` if the theme clash can be managed.
   - **Revisited in M19 (Phase 4):** gpui-component is now on, for its editor, diff view and Markdown renderer only. gpui-cn still styles the app; gpui-component's theme is kept in step with gpui-cn's (`component_theme.rs`), and gpui-cn keeps ownership of the gpui-base theme. The owner approved the one new license this needs (0BSD, `enum-iterator`).
2. **Linux removed from the plan** (owner's request). It now sits in section 12 (Deferred) of `docs/build-plan.md`, next to Windows. The code still compiles on Linux, because the cloud containers that run `cargo build/clippy/test` are Linux. That is a development convenience, not a supported target.

---

## M1 — Terminal spike (2026-11-23)

> The owner asked to continue through every phase without stopping at this gate. The checklist below has not been run on a Mac yet. It now applies to the full app: the spike window was replaced by the real project window in M3.

**Choice: option 1, gpui-cn with the `ghostty` feature.** It compiled against our pinned GPUI on the first try.

**Done**
- `anveg_term::TerminalView` wraps the engine. The rest of the app uses only `TerminalView`, `TerminalSettings`, `TerminalViewEvent`, `RunState` and `ExitInfo`, never gpui-cn's terminal types, so the engine can be replaced later (for example, `alacritty_terminal` for Windows).
- `anveg_core::launcher::LaunchSpec`: an engine-independent description of what to run (program, args, cwd, env, login).
- The spike window has two tabs:
  - **Claude** runs `claude` in the current directory. Override with `ANVEG_CLAUDE` and `ANVEG_SPIKE_DIR`.
  - **Terminal** runs the login shell and starts lazily the first time it is shown.
  - ⌘T toggles between them. When the program exits, a dimmed "Session ended / Exit code N" overlay appears, with a start-again button.
- Hidden terminals keep parsing output but publish no frames (`set_visible(false)`), so they are never drawn.
- **Option as Meta** (`TerminalSettings::option_as_meta`, default on): Option+letter, Option+Enter and Option+Backspace send ESC + key. The engine on its own would send the composed character (Option+a → "å"). Unit-tested.
- **Key bindings, ⌘ only:** copy, paste, select all, scroll (⌘↑ / ⌘↓ to top and bottom, ⌘PgUp / ⌘PgDn), font zoom (⌘= ⌘- ⌘0). gpui-cn's defaults also took Shift+↑/↓, Shift+PgUp/PgDn and Shift+Home/End; we drop those so the keys reach Claude Code.
- Smoke-tested in the Linux container under Xvfb with software rendering:
  - the window opens (first window 642 ms, debug build, software GPU);
  - typing reaches the PTY;
  - 24-bit color renders;
  - `exit 3` shows the overlay with "Exit code 3";
  - ⌘T starts the shell tab.

**How the plan's requirements map onto gpui-cn's engine**

| Plan | gpui-cn engine | Note |
|---|---|---|
| `TerminalEngine` trait (feed/resize/snapshot/encode) | Not needed as a trait. gpui-cn's `Engine` and `Terminal` element do all of it; our seam is the `TerminalView` API instead. | The engine owns the PTY (`portable-pty`), parsing, and drawing. |
| `pty_host.rs` in `anveg_core` | The PTY is owned by gpui-cn's `LocalPty`. `anveg_core` keeps the pure parts: `LaunchSpec` now, the claude command-line builder in M5. | Keeps the core GUI-free. |
| `TERM=xterm-256color` | `TERM=xterm-ghostty`, with Ghostty's terminfo shipped, plus `TERM_PROGRAM=ghostty`, `COLORTERM=truecolor`, and `LANG=en_US.UTF-8` if unset | More accurate than xterm-256color. Claude Code knows Ghostty, including Shift+Enter via the kitty keyboard protocol. |
| Stop: SIGHUP → up to 3 s → SIGKILL | SIGHUP → 250 ms → SIGTERM → 250 ms → SIGKILL, to every process in the PTY's session | Shorter than 3 s. Claude Code writes its transcript continuously, so this should be safe. Revisit in M5 if a resumed session ever loses its last message. |
| PTY resize debounce ~16 ms | Handled by the engine | |
| Idle CPU | Output is event-driven (no polling), hidden terminals publish no frames, cursor blink is off by default | gpui-cn also "parks" terminals idle for 60 s (frees the parser's memory). |

**Known issues / open questions**
- **Licenses (resolved 2026-11-23):** the owner approved adding MPL-2.0 and CDLA-Permissive-2.0 to the allow-list for these crates (details in `THIRD_PARTY.md`):
  - MPL-2.0: `nucleo-matcher` (inside gpui-cn, ships), `option-ext` (via `dirs`/`directories`, ships), `cbindgen` (build tool only).
  - CDLA-Permissive-2.0: `webpki-root-certs` (build tool only).
  - None of these can be avoided while gpui-cn is used. `option-ext` arrives through `ghostty-vt` → `dirs` even without our own `directories` dependency.
- The release download of libghostty-vt needs `release.files.ghostty.org` on the first build.

**Manual checklist for the owner (macOS)** — the terminal gate (plan 5.5). Build with `cargo build --release`, start `./target/release/anveg-code`, open a project (⌘O), and start a session (⌘N). Then check each item:

- [ ] The window follows light or dark mode, and has native traffic lights over a transparent title bar. The terminal palette switches live with it.
- [ ] 24-bit color: Claude's UI colors look right. In the Terminal tab: `printf "\e[38;2;255;100;0mtruecolor\e[0m\n"`.
- [ ] Alternate screen: `vim` or `less` in the Terminal tab, then quit; the previous screen comes back.
- [ ] Unicode and emoji widths: `echo "日本語 ✓ 🎉 é"` lines up, and Claude's box drawing is clean.
- [ ] Synchronized output: ask Claude for a long answer; no flicker or tearing while it streams.
- [ ] Bracketed paste: copy 500 lines (`seq 500 | pbcopy`), then ⌘V into Claude's prompt. It arrives as one paste ("[Pasted text …]").
- [ ] Enter submits. **Shift+Enter** inserts a newline. **Option+Enter** inserts a newline.
- [ ] These reach Claude: Esc, Esc Esc (rewind menu), Ctrl+C, Ctrl+R, **Shift+Tab** (cycles permission mode), arrow keys, Tab.
- [ ] **Ctrl+V** reaches Claude: copy an image (⌘⇧⌃4 screenshot to clipboard), then Ctrl+V in Claude's prompt attaches it.
- [ ] Option as Meta: in the Terminal tab (bash or zsh), type a few words, then Option+B / Option+F jump by word and Option+Backspace deletes a word.
- [ ] Mouse wheel scrolls Claude's view. In the Terminal tab, `seq 3000`, then wheel up: scrollback works. ⌘↑ / ⌘↓ jump to top and bottom.
- [ ] Select text with the mouse, ⌘C, then paste elsewhere: correct text.
- [ ] Resize the window quickly: content reflows without garbage. Claude redraws to the new width.
- [ ] ⌘-click a URL (e.g. `echo https://example.com`) opens the browser.
- [ ] ⌘T toggles Claude and Terminal. Switching is instant, and the hidden one keeps its state.
- [ ] `/exit` in Claude shows "Session ended". **Resume** continues the same session.
- [ ] ⌘Q quits, and no `claude` or shell processes are left (`pgrep -fl claude`).
- [ ] Feel and performance: typing latency, idle CPU (`top -pid $(pgrep anveg-code)`, ≈0% while idle), memory (`ps -o rss= -p $(pgrep anveg-code)`).
- [ ] Log file exists: `~/Library/Logs/Anveg Code/anveg-code.log` contains `first window opened elapsed_ms=…`. Note the number from a `--release` build.

---

## M2 — Core config (2026-11-23)

**Done** (all in `anveg_core`, unit-tested)
- `atomic.rs`: JSON files are written to a temp file and renamed over the original. A file that can't be parsed is moved aside as `*.json.corrupt`, and the app starts with defaults.
- `config.rs`: `Settings` (every setting in 6.8 plus the Phase 2 ones), `ProjectStore` (`projects.json`; opening a folder canonicalizes it, so `/tmp/x` and `/private/tmp/x` are one project), and `AppState` (`state.json`: windows, bounds, selection, tab, sidebar width, running sessions, terminal tabs, split). Missing or unknown fields are tolerated.
- `claude_env.rs`:
  - Login-shell environment capture: `$SHELL -l -i -c`, with a marker before `env -0`, a 5 s timeout, then a retry without `-i`, then the app's own environment.
  - Finding `claude`: the Settings path, else `PATH`, else common install locations.
  - `claude --version`, and the config directory from `claude auth status` → `configDirectory` (verified with 2.1.330), else `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
  - `claude agents --json` parsing (shape verified with 2.1.330).
- `time.rs`: RFC 3339 parsing, "5 min ago", and UTC formatting, with no date crate.

**Finding:** when Anveg Code is started from inside a Claude Code terminal, `claude` inherits `CLAUDE_CODE_CHILD_SESSION` and similar markers, and then **turns transcript saving off** (observed with 2.1.330). The app removes these markers from every child's environment (`INHERITED_CLAUDE_MARKERS`).

---

## M3 — Projects and windows (2026-11-23)

**Done**
- **Welcome window** (when no project window is open): Claude Code's version, or install help when it is missing; **Open Folder…**; recent projects (click to open, × to remove).
- **⌘O** opens a folder picker; a folder that is already a project focuses its window. **File ▸ Open Recent** has the 15 most recent projects plus **Clear Menu**.
- **One window per project**, titled with the project's name.
- **Project Settings** (gear icon in the sidebar header, or File ▸ Project Settings…): rename the project, see the main folder, add or remove extra folders, with a note that folder changes apply to sessions started afterwards.
- **Restore on launch** from `state.json`: bounds, selected session, tab, sidebar width, number of terminal tabs, split. Saved 500 ms after changes and on quit.
- A missing main folder shows a banner with **Locate…** and **Remove Project**.

**Manual checks**
- [ ] First launch shows the welcome window. **Open Folder…** opens a project window titled with the folder's name.
- [ ] Open the same folder again (⌘O, or a symlinked path): the existing window comes to the front.
- [ ] Gear icon → rename the project. The title changes, and so does File ▸ Open Recent.
- [ ] Add an extra folder; start a session; `ps -o args= -p $(pgrep -n claude)` shows `--add-dir <folder>`.
- [ ] Move or resize the window, quit (⌘Q), and relaunch: same place and size, same selected session, same tab.
- [ ] Rename the project's folder in Finder, then relaunch: the banner appears. **Locate…** fixes it; **Remove Project** closes the window and drops the project from Recent.
- [ ] Close the last project window: the welcome window appears.

---

## M4 — Session index (2026-11-23)

**Fixtures.** Four real sessions were recorded with Claude Code 2.1.330 (haiku, in a throwaway `CLAUDE_CONFIG_DIR`), then sanitized into `tests/fixtures/transcripts/`: a session named with `--name`, one renamed with `/rename`, a plain one, and a `claude -p` one. What they show:
- A custom name (from `--name` or `/rename`) is a `{"type":"custom-title","customTitle":…}` entry. It is written again from time to time, and the last one wins.
- No generated-title entry appeared in these short sessions. The parser still accepts `{"type":"summary"}` and `{"type":"ai-title"}` entries if a version writes them.
- **Non-interactive marker:** user entries from `claude -p` and the SDK carry `"entrypoint":"sdk-cli"` / `"promptSource":"sdk"`; interactive ones carry `"cli"`. So `-p` sessions are hidden by default, with a toggle in Settings.
- A sibling directory `<session-id>/` exists for interactive sessions (for example `custom-title.json`). **Delete** moves it to the Trash too.

**Done**
- `transcripts.rs`:
  - Path encoding (each non-alphanumeric UTF-16 unit becomes `-`). Names over 200 characters are found by prefix and confirmed by a recorded `cwd`.
  - A defensive incremental parser. It re-reads a half-written last line, starts over when a file was rewritten shorter, skips garbage and unknown entries, and skips meta, sidechain, tool-result and slash-command wrapper entries when looking for the first prompt.
  - Display-name precedence: alias → custom name → generated title → first prompt (truncated to 80 characters) → "New session".
- `session_index.rs`: the per-project list with aliases and a parse cache in `sessions/<project-id>.json`, worktree groups, and filtering.
- `watcher.rs`: non-recursive watches on the transcript directories, `projects/` (to see a new directory appear) and `.claude/worktrees`, debounced by 200 ms. **Read access events are ignored.** On Linux, reading transcripts during a refresh triggered another refresh, an endless loop at 15–18% CPU, found while measuring idle CPU in M9. FSEvents doesn't report reads, but the filter keeps it safe everywhere.
- Sidebar:
  - virtualized rows (`uniform_list`), newest activity first, with name, relative time, a status dot, and a multi-line tooltip (id, status, created, last activity, branch, worktree, memory);
  - a filter field (⌘F) matching name and first prompt;
  - an empty state with **New Session**;
  - a footer noting Claude Code's 30-day `cleanupPeriodDays`.

**Manual checks**
- [ ] Open a project you have used with Claude Code. The list matches `claude --resume`'s picker for that folder: same sessions and the same names (except sessions renamed in Anveg Code), newest first.
- [ ] `claude -p "hi"` in that folder: the session appears only after Settings ▸ Claude ▸ **Show non-interactive sessions** is turned on.
- [ ] In a separate Terminal.app window, run `claude` in the same folder and send a prompt: the row appears within about a second, without polling.
- [ ] ⌘F, then type part of a name or of a first prompt: the list filters, and clearing the field restores it.
- [ ] A project with hundreds of sessions scrolls smoothly.

---

## M5 — Running sessions (2026-11-23)

**Done**
- **New** (⌘N, or `+`): an optional name; runs `claude --session-id <uuid> [--name …] [--add-dir …] [--settings <hooks>] [default flags]` in the main folder. The row appears at once, before the transcript exists. A new session that exits before writing anything disappears from the list.
- **Resume** by clicking a row: `claude --resume <id> --add-dir … --settings …`. The extra folders and the hooks are passed again every time, because Claude Code doesn't restore them.
- **Duplicate guard:** before resuming, `claude agents --json` runs once. If the session is open elsewhere, a dialog offers **Open a Copy (Fork)** or Cancel (later: it says where, and offers Stop It and Open Here; see below). If `claude agents` fails, the check is skipped.
- **Several sessions at once:** switching is instant; hidden terminals keep parsing but are not drawn.
- **When `claude` exits:** the last screen stays, dimmed, with **Session ended** (and the exit code when non-zero) and **Resume**. A selected session that isn't running shows "This session is not running" with **Resume**.
- **Shortcuts:** ⌘1–⌘9 open the nth session; ⌘⇧] / ⌘⇧[ step through them.
- **Stopping** (context menu, Session ▸ Stop): SIGHUP, then SIGTERM, then SIGKILL to the session's processes (gpui-cn's engine, 250 ms between steps).
- **Verified in the container** with `scripts/fake-claude` under Xvfb:
  - new sessions show their name and appear at the top;
  - resume passes the expected arguments;
  - typing reaches the session without clicking it;
  - the list updates live as transcripts change.

**Bugs found and fixed while testing**
- A resumed session was started hidden and never shown: visibility and focus were not re-applied after the asynchronous duplicate check.
- Focus on a terminal that isn't rendered yet was dropped. Focus is now applied again on the next frame.
- With nothing focused, the window's shortcuts didn't work. Focus now falls back to the session list.

**Manual checks**
- [ ] ⌘N, type a name, press Enter: Claude starts with that name (`/status` in Claude shows it), and the row is at the top.
- [ ] Click an older session: it resumes, with its history visible in Claude.
- [ ] Start two sessions and switch between them a few times: no restart, and each keeps its screen.
- [ ] `/exit` in one: **Session ended** appears with **Resume**; Resume continues the same conversation.
- [ ] Open a session in Terminal.app (`claude --resume <id>`), then click it in Anveg Code: the "open somewhere else" dialog appears. **Open a Copy (Fork)** starts a fork named "Fork of …".
- [ ] ⌘1 / ⌘2 / ⌘⇧] select sessions in list order.
- [ ] Session ▸ Stop: the dot becomes hollow, and `pgrep -fl claude` no longer shows it.

---

## M6 — Terminal tab (2026-11-23)

**Done.** A **Terminal** tab runs the login shell (`-l`) in the main folder, with the captured environment. It starts the first time it is shown. ⌘T toggles between Claude and the last terminal. When the shell exits, **Process exited** appears with **Restart**.

**Manual checks**
- [ ] ⌘T: a shell starts in the project folder (`pwd`), with your usual prompt and `PATH`.
- [ ] `exit`: **Process exited** appears; **Restart** gives a fresh shell.
- [ ] ⌘T twice returns to Claude, and the shell keeps its state.

---

## M7 — Rename, delete, context menu, multi-select (2026-11-23)

**Done**
- **Rename…** (context menu, Session menu): validated (non-empty, one line, at most 100 characters) and stored as an app alias at once. If the session is running, `/rename <name>` is sent, followed by Enter 150 ms later. With hooks working, this waits until the session is **Idle**. The dialog explains the limitation about unsent prompt text.
- **Delete…** (context menu, Session menu, ⌫ in the list): a confirmation that lists the names. Running sessions are stopped, then `<id>.jsonl` and the `<id>/` folder move to the Trash on a background thread. Errors appear as a toast, and a file that is already gone is not an error.
- **Context menu:** Open, Open in Split View, Rename…, Fork Session, Stop (only when running), Copy Session ID(s), Show Transcript in Finder, Delete…. Row tooltips are hidden while the menu is open.
- **Multi-select:** ⌘-click toggles and ⇧-click selects a range. Stop, Delete and Copy IDs apply to the whole selection.
- **Verified with fake-claude:**
  - rename stored the alias, and `/rename Renamed in app` reached the session, which recorded a `custom-title`;
  - delete moved the transcript to the (freedesktop) Trash.

**Manual checks**
- [ ] Right-click a running session → Rename…, type, Enter: the row updates at once. Claude shows "Session renamed to: …" (or does so after its current turn finishes).
- [ ] Rename a session that isn't running: the row updates; resume it later and the name is still there.
- [ ] ⌘-click three rows → right-click → Delete 3 Sessions…: the confirmation lists all three. After Move to Trash, they are in the Finder Trash (`<id>.jsonl` and an `<id>` folder).
- [ ] Select a row in the list and press ⌫: the delete confirmation appears.
- [ ] Copy Session ID, then paste: the UUID. Show Transcript in Finder reveals the `.jsonl` file.

---

## M8 — Close/quit, Settings, menus, resume on launch (2026-11-23)

**Done**
- **Closing a window** (⌘W, or the red button) with running Claude sessions asks first: *Stop N running sessions?*, listing the names, with **Stop and Close** / Cancel and a **Don't show this again** switch (which turns off Settings ▸ General ▸ Confirm…).
- **⌘Q** asks the same, as **Stop and Quit**. Dock ▸ Quit and logout or shutdown never ask: GPUI can't cancel a platform quit, which is what the plan wants for logout.
- **Quit order:** save `state.json`, including the running sessions; stop every child; exit.
- **Settings (⌘,)**: every setting in 6.8 plus Notifications, idle shutdown minutes and memory display. Saved at once. Font and Option-as-Meta changes apply to open terminals too; scrollback and default flags apply to new ones.
- **Menus** as in 6.9, plus Window ▸ Minimize/Zoom.
- **Resume on launch** (off by default) resumes the recorded sessions after the windows appear.

**Bugs found and fixed while testing**
- ⌘W skipped the confirmation.
- ⌘Q didn't show the dialog: GPUI runs global actions while the window is busy, so quitting is now deferred.
- A re-entrancy panic when the menus were rebuilt during a model update.
- gpui-base's dialog turns Enter into `Confirm` and simply closed the dialog; Enter is now routed to the dialog's own action.

**Verified with fake-claude:** the close dialog appears; Stop and Quit leaves no child processes; `state.json` records the running session; with resume-on-launch on, the session comes back by itself after relaunch.

**Manual checks**
- [ ] ⌘W with a running session: the dialog lists it. Cancel keeps the window; **Stop and Close** closes it and the `claude` process is gone.
- [ ] Tick **Don't show this again**, then close another window: no dialog. Settings ▸ General shows the setting off; turn it back on.
- [ ] ⌘Q with sessions in two windows: one dialog lists all of them.
- [ ] Dock icon → Quit: no dialog, and no `claude` processes are left.
- [ ] Settings ▸ General ▸ Resume sessions…: on; quit with two sessions running; relaunch: both come back running.
- [ ] Settings ▸ Claude ▸ Default extra flags `--permission-mode plan`: new sessions start in plan mode. An invalid value (an unclosed quote) shows an error.
- [ ] Settings ▸ Terminal ▸ Font size 15: open terminals change size.

---

## M9 — Hardening and packaging (2026-11-23)

**Done**
- `scripts/bundle-macos.sh` builds `dist/Anveg Code.app`:
  - `Contents/MacOS/anveg-code` with the `anveg-hook` helper next to it, plus an `Info.plist`;
  - an ad-hoc `codesign`;
  - `UNIVERSAL=1` builds a universal binary with `lipo`.
  - **The bundle identifier is the placeholder `dev.anveg.code`. Please confirm the real one** (set `BUNDLE_ID=`).
- `scripts/measure-idle.sh [seconds]` prints idle CPU and RSS. `scripts/check-macos.sh` type-checks the macOS build from Linux.
- `rust-toolchain.toml` pins Rust 1.98.1: GPUI's macOS backend fails to compile on 1.97 (`Option::map_or_default`). The cross-check caught this; a Mac build on 1.97 would have failed.

**Measurements in the Linux container** (Xvfb, software rendering through Mesa llvmpipe, release build). Not representative of macOS/Metal; please re-measure there.

| Target | Result here | Note |
|---|---|---|
| Cold start to first window | **137–169 ms** (release) | Target: well under 1 s. |
| Idle CPU, 1 window, no sessions | **0.45%** (20 s) | Target: about 0%. Before the watcher fix: 15–18%. |
| Idle CPU, 1 window, 2 running sessions + 1 shell | **0.47%** (30 s) | Software rendering; expect lower on Metal. |
| App memory (RSS) | **171–176 MB** | llvmpipe (software GPU) dominates: the bare welcome window is already 160 MB here, so the app's own share is about 15 MB. Measure on macOS for the 100 MB target. |

**Manual checks**
- [ ] `scripts/bundle-macos.sh`, then `open "dist/Anveg Code.app"`: the app starts from Finder or the Dock with your login `PATH` (`claude` is found).
- [ ] With 3 project windows and 5 idle sessions: `scripts/measure-idle.sh 60` reports about 0% CPU and an app RSS under ~100 MB.
- [ ] `~/Library/Logs/Anveg Code/anveg-code.log` → `first window opened elapsed_ms=…` well under 1000 for the bundled app.

---

## M10 — Hooks spike (2026-11-23)

**Test** (Claude Code 2.1.330, a throwaway `CLAUDE_CONFIG_DIR`):
1. A `UserPromptSubmit` and a `Stop` hook went into the config's `settings.json`; they append to a file.
2. A session ran with `--settings ours.json`, which defines hooks for SessionStart, UserPromptSubmit, PreToolUse, Notification, Stop and SessionEnd.

**Result: merged, not replaced.** Both the user's hooks and ours fired. So the `--settings` approach ships, and the user's `~/.claude/settings.json` is never touched.

**Observed hook input:** every event has `session_id`, `transcript_path`, `cwd` and `hook_event_name`. `SessionStart` adds `source` (`startup`, `resume`, `clear`, `compact`, `fork`) and `model`; `SessionEnd` adds `reason`; `Notification` adds `notification_type`.

**Other findings**
- `--fork-session` accepts our own `--session-id`, so the app knows a fork's id up front.
- `--worktree <name>` also accepts `--session-id`. Those sessions are stored under `<encoded main>--claude-worktrees-<name>/`.

---

## M11 — Status (2026-11-23)

**Done**
- `anveg-hook` (`crates/anveg_hook`, std + serde_json only): reads the hook JSON from stdin and sends one line to `$ANVEG_HOOK_SOCKET`. It prints nothing and always exits 0; a run takes about 2 ms.
- The app writes `hooks-settings.json` (every event in 7.1, with the Notification matcher `permission_prompt|idle_prompt|elicitation_dialog`). It passes `--settings` and `ANVEG_HOOK_SOCKET` to every `claude`, plus `ANVEG_TERMINAL_ID`.
- **`/clear` follows the session.** `/clear` starts a new session id in the same process; `ANVEG_TERMINAL_ID` lets the app move the running session to the new id.
- The hook server listens on a Unix socket in `Application Support/Anveg Code/run/hooks.sock`. If that path is longer than a socket allows, it uses a temp-dir socket.
- **Status rules** from 7.1 (unit-tested). The row dot is blue for Working, yellow for Needs input, gray for Idle, and hollow when stopped. The sidebar header shows "N need input". Queued `/rename`s are sent when a session becomes Idle.
- **Verified:** SessionStart, UserPromptSubmit and Stop events arrived from fake-claude through the real `anveg-hook`. The integration test `anveg_hook/tests/round_trip.rs` covers the binary and the socket.
- If `anveg-hook` isn't found next to the app (for example under `cargo run` without a full `cargo build`), status is off and Settings says so. Sessions still work.

**Manual checks**
- [ ] Ask Claude to do something that takes a while: the dot turns blue, then gray when it finishes.
- [ ] Trigger a permission prompt (for example, ask it to run a shell command): the dot turns yellow, and the header shows "1 need input".
- [ ] Your own hooks in `~/.claude/settings.json` still run.

---

## M12 — Notifications and Dock badge (2026-11-23)

**Done**
- When a session goes to **Needs input**, or from **Working** to **Idle**, and it isn't the visible session in the focused window, a notification is posted:
  - title "<project> · <session>", text "Needs your input" or "Finished";
  - clicking it focuses the window and selects the session.
- It uses `UNUserNotificationCenter` through `objc2`, with a delegate class for clicks and for banners while the app is in front. Permission is requested the first time. Under `cargo run` (no bundle id) it only logs.
- **Dock badge:** the total of sessions needing input, cleared at 0.
- Settings ▸ Notifications turns them off.
- The macOS code is type-checked by `scripts/check-macos.sh`, but it has never run, because no Mac is available here.

**Manual checks** (bundled app)
- [ ] The first notification asks for permission.
- [ ] Switch to another session, and let the first one finish a turn: a "Finished" banner. Clicking it brings the window forward and selects that session.
- [ ] A permission prompt in a hidden session: a "Needs your input" banner, and the Dock badge shows 1. Answering it clears the badge.
- [ ] No notification for the session you're looking at.

---

## M13 — Idle shutdown and memory (2026-11-23)

**Done**
- **Idle shutdown:** a session that has been Idle for N minutes (Settings; default 30, 0 = off) and isn't visible is stopped.
  - Each idle, hidden session gets one timer, for its exact deadline, with no periodic checks.
  - Working and Needs input sessions are never stopped.
  - Clicking a stopped session resumes it.
- **Verified with fake-claude:** with the limit at 1 minute, both hidden idle sessions were stopped after 60 s (`stopping idle session` in the log), and the visible one was not.
- **Memory display** (off by default): while the window is active, every 10 s on a background thread, the RSS of each running session's process tree is sampled and shown in the row tooltip.
- **Phase 2 acceptance:**
  - Status changes are pushed through the socket the moment a hook runs.
  - Idle CPU: see M9.
  - Notifications skip the visible session.
  - The user's hooks keep working (M10).

**Manual checks**
- [ ] Settings ▸ Stop idle sessions after 1 minute. Leave a finished session in the background for a minute: its dot becomes hollow. Click it: it resumes.
- [ ] A session that is working, or waiting for permission, is not stopped.
- [ ] Settings ▸ Show memory use: after 10 s, the row tooltip shows "Memory: … MB".

---

## M14–M17 — Phase 3 (2026-11-23)

**M14 · Several terminals.**
- `+` in the tab strip, or ⌘⇧T, adds a shell; each tab has ×.
- Shells start when first shown. After relaunch, the same number of tabs come back as fresh shells.

**M15 · Split view.**
- ⌘\ (or **Split**) shows a second pane: a terminal next to Claude, or the selected session next to a terminal.
- Drag a session from the sidebar onto either pane, or use the context menu's **Open in Split View**.
- The divider is resizable, and the split and its ratio are saved in `state.json`.

**M16 · Fork.**
- **Fork Session** (context menu, Session menu) runs `claude --resume <id> --fork-session --session-id <new>`, so the row appears at once.
- It gets the alias "Fork of <name>", because a fork copies the original's custom title.

**M17 · Worktrees.**
- **New Session in Worktree…** (File menu, ⌘⇧N; offered only for git repositories) runs `claude --worktree <name> --session-id …` in the main folder.
- The sidebar groups sessions by worktree under collapsible headers.
- Resuming or forking a worktree session runs in its worktree folder.
- `SessionIndex` reads and watches the worktrees' transcript directories.

**Verified with fake-claude:**
- the split showed Claude and a shell side by side;
- the fork launched with the expected arguments and appeared at the top;
- dragging a sidebar row onto the right pane resumed that session there;
- a pane never shows the same terminal or session as the other: showing the Terminal tab while the split shows that terminal moves the split to the selected session (fixed after testing);
- the worktree session created `.claude/worktrees/feature-x`, was grouped under "Worktree: feature-x", and its transcript landed in the worktree's encoded directory.

**Manual checks**
- [ ] ⌘⇧T twice: tabs "Terminal 1/2/3". Close one with ×. Relaunch: the same number of tabs.
- [ ] ⌘\ : Claude and a shell side by side. Drag the divider, then relaunch: the same split.
- [ ] Drag a session row onto the right pane: that session shows there, resumed if needed.
- [ ] Fork Session: a new row "Fork of …" with the same history (scroll up in Claude).
- [ ] In a git project, ⌘⇧N → name `feature-x`: Claude starts in `.claude/worktrees/feature-x` (`pwd` in a `!` shell command). The row sits under "Worktree: feature-x". Collapse and expand the group.

---

## Known limitations (all phases)

- **Nothing has run on macOS yet.** Everything was built and type-checked for `aarch64-apple-darwin`, and the UI was exercised on Linux under Xvfb. The macOS-specific parts (notifications, Dock badge, Metal rendering, FSEvents, Finder Trash, the bundle) are untested.
- **Relative times** ("5 min ago") refresh when the list changes, not on a timer. That's deliberate, for idle CPU.
- **Stopping** escalates faster than the plan's 3 s (250 ms per signal). That is gpui-cn's engine; see M1.
- **Linux quirk** (not a supported target): GPUI on Linux quits when the last window closes, so the welcome window only appears after closing the last project window on macOS.

---

## Change after Mac testing — new sessions start without asking for a name (2026-11-23)

The owner tested on a MacBook (everything worked) and asked that ⌘N not ask for a name. The name should come from Claude Code if possible, and from the first prompt otherwise.

**Can the name come from Claude Code?** Investigated with Claude Code 2.1.330:
- Claude Code can write an AI-generated title, as a `{"type":"ai-title","aiTitle":…}` transcript entry (`saveAiGeneratedTitle`). In this version that only happens for sessions synced to claude.ai (Remote Control / bridge `auto_title`) or when an SDK host sends a `generate_session_title` control request.
- A plain interactive session got **no** `ai-title`, even after two full turns with a realistic prompt (tested in a throwaway config).
- A `UserPromptSubmit` or `SessionStart` hook can also return `hookSpecificOutput.sessionTitle` to set the title. That would only push a name we computed ourselves into Claude Code, and it could overwrite a name the user set with `/rename`, so it is not used.

**Result**
- ⌘N (and the `+` buttons) start `claude --session-id <uuid>` at once, with no dialog and no `--name`.
- The row reads **"New session"** until the first prompt reaches the transcript (about a second, through the watcher). From then on it shows the first prompt, truncated to 80 characters.
- The precedence is unchanged: app alias → custom name (`/rename`, `--name`) → generated title (`ai-title`/`summary`; used automatically if Claude Code ever writes one for local sessions) → first prompt → "New session".
- **New Session in Worktree…** (⌘⇧N) now asks only for the worktree's name.
- Verified with fake-claude under Xvfb: ⌘N started the session without a dialog, and after the first prompt the row showed that prompt.

**Manual checks**
- [ ] ⌘N: Claude starts at once, and the row reads "New session".
- [ ] Send a first prompt: within about a second the row shows the prompt (truncated).
- [ ] `/rename Something` in Claude: the row switches to "Something".
- [ ] ⌘⇧N in a git project: the dialog asks only for the worktree name.

---

# Phases 4–6 (`docs/next-phases.md`)

The owner asked for Phases 4–6 only. **Phase 7 (per-session change review) is postponed**; its full specification is in `docs/TODO.md`.

All of it was built and exercised on Linux under Xvfb (with `scripts/fake-claude`, `scripts/fake-gh` and `scripts/fake-lsp`), and type-checked for macOS with `scripts/check-macos.sh`. None of it has run on a Mac yet.

## Decisions for Phases 4–6 (2026-11-23)

1. **gpui-component is enabled** for the code editor (`EditorState` + `Editor`), the diff view (`Diff`) and Markdown (`TextView`). See decision 1 at the top. License: 0BSD added for `enum-iterator`, **approved by the owner**.
2. **Right-side tabs are our own tab strip, not gpui-component's dock.** The Phase 3 panes (Claude, terminals, split view, drag a session into the split) already work and were tested on a Mac; replacing them with the dock would have meant two pane systems or a rewrite. Document tabs (files, diffs, commits, pull requests, CI runs, logs, the new-PR form) join the same strip, can be dragged into the split pane, and scroll sideways when there are many.
3. **The GitHub tab is always shown.** When `gh` is missing or signed out it shows only the setup steps (`brew install gh`, `gh auth login`), as 6.1 describes, with a button that runs `gh auth login` in a terminal tab and a "Check Again" button.
4. **Hunk buttons** (Stage / Unstage / Discard Hunk) sit just below each hunk, as gpui-component diff annotations. File buttons (Stage File, Unstage File, Discard…, Delete…) are in each file's header.
5. **Prompts** from panels and tabs share one dialog (`workspace::Prompt`), so every confirmation, name field and error message looks the same.
6. **"Ask Claude" mention syntax:** Claude Code 2.1.331 inserts `@path#L10 ` or `@path#L10-20 ` for an IDE selection (found in its bundle), so the app types exactly that.
7. **Typing into Claude** uses a paste (bracketed when Claude asks for it), so it can never submit. It goes to the session selected in the sidebar if it is running; otherwise a toast asks you to select one.

---

## M19 — Layout: sidebar tabs, document tabs, lazy restore (2026-11-23)

**Done**
- Sidebar tab strip **Sessions | Files | Git | GitHub** (⌘⇧1–4, View menu). Panels are created the first time they are shown.
- Document tabs on the right, after the Claude and Terminal tabs. A dirty file shows `●`. ⌘⇧W or × closes a tab (asks when a file has unsaved changes). Drag a document tab onto the split pane to show it there.
- `state.json` keeps the sidebar tab, the open document tabs, the shown one, the split pane's document, and the expanded folders. **Restore is lazy:** tabs come back as placeholders and load when first shown; GitHub tabs restored at launch wait until `gh` detection has finished.
- Closing a window or quitting with unsaved files asks: Save All / Don't Save / Cancel.

**Manual checks**
- [ ] Switch between the four sidebar tabs; ⌘⇧1–4 do the same.
- [ ] Open three files, a diff and a PR; quit and relaunch: the same tabs, the same one shown, and only that one loads (no `gh` call for hidden PR tabs).
- [ ] Drag a file tab onto the split pane.
- [ ] Edit a file, then ⌘W: the "Save changes?" dialog; Cancel keeps the window open.

## M20 — File tree and `FsWatchService` (2026-11-23)

**Done**
- `anveg_core::fswatch::FsWatchService`: one shared watcher, reference-counted subscriptions by path, debounced batches (150 ms). A file subscription watches its folder and reports only that file. Tested, including a 200-file burst arriving as a handful of batches.
- `anveg_core::files`: lazy one-level listing with `.gitignore`, `.ignore` and global excludes (`ignore` crate), `.git` hidden, ignored entries marked when "show ignored" is on.
- Files tab: roots (main and extra folders), folders listed only when expanded, **only expanded folders watched, and only while the tab is visible**. Git status colours and letters on files, a colour on folders with changes.
- Context menu: Open, Mention in Claude, New File…, New Folder…, Rename…, Reveal in Finder, Copy Path, Copy Relative Path, Move to Trash… (with confirmation).
- Quick open (⌘P, File ▸ Go to File…): fuzzy (`nucleo-matcher`), respects ignore files. The index is built on first use and reused until a file under the roots changes.

**Manual checks**
- [ ] Expand folders in a large repository: instant, and `target/`/`node_modules/` are hidden until the eye button is on.
- [ ] Ask Claude to create, rename and delete files: the tree follows within about a second.
- [ ] Right-click ▸ Mention in Claude with a running session: `@path ` appears in Claude's prompt, nothing is sent.
- [ ] ⌘P, type a few letters of a file name, ↓/↑, Enter: it opens. Esc closes.

## M21 — Editor without LSP (2026-11-23)

**Done**
- gpui-component's code editor: tree-sitter highlighting (Rust, TypeScript/TSX, JavaScript, Python, Go, JSON, TOML, YAML, Markdown, HTML, CSS, Bash, Swift, C, C++, diff), line numbers, find and replace (⌘F), go to line (⌘L, `line` or `line:col`), soft wrap (Wrap button, ⌥Z, and a Settings default), extra cursors with ⌥-click.
- Settings ▸ Editor ▸ Extra file types maps more extensions to these languages.
- Line endings (LF/CRLF), the trailing newline (or its absence) and the indentation style (tabs or 2/4/8 spaces) are detected and kept. ⌘S saves atomically; File ▸ Save All (⌘⌥S).
- Binary and non-UTF-8 files open read-only with a notice. Over 200,000 lines or 20 MB: read-only plain text with a warning.
- Markdown files have a Preview toggle (gpui-component's Markdown renderer).

**Manual checks**
- [ ] Open a 10,000-line file: it appears at once (target under 200 ms).
- [ ] Open a CRLF file, edit, save: still CRLF (`file` or `git diff` shows no line-ending change). Same for a file without a final newline.
- [ ] Open an image or a Latin-1 file: read-only notice.
- [ ] README.md ▸ Preview.

## M22 — External changes, terminal links, Mention / Ask Claude (2026-11-23)

**Done**
- Each open file is watched. A clean buffer reloads silently, keeping cursor and scroll. A dirty buffer shows **"This file changed on disk"** with Reload, Keep Mine and Compare (Compare opens a diff of disk ↔ your buffer). A deleted file says so. The app's own saves don't trigger the banner.
- ⌘-click on `path`, `path:line` or `path:line:col` in any terminal (Claude or a shell) opens the file there. Paths resolve against the terminal's working directory (OSC 7), then the project's folders; URLs still open in the browser.
- **Ask Claude** (button, ⌘⇧L, Edit menu) types `@path#L10-20 ` for the selected lines (or the cursor's line).

**Manual checks**
- [ ] With a file open and unchanged, have Claude edit it: the editor updates within a second, cursor kept.
- [ ] Type in the file, then have Claude edit it: the banner; try Reload, Keep Mine and Compare.
- [ ] In Claude's output, ⌘-click a `src/x.rs:12:5` reference: the file opens at that line.
- [ ] Select lines 3–5, ⌘⇧L: `@src/x.rs#L3-5 ` appears in Claude's prompt, not sent.

## M23 — LSP (2026-11-23)

**Done**
- New crate **`anveg_lsp`**: JSON-RPC over stdio with `lsp-types`; requests return futures (any executor); server-to-client requests get default answers (`workspace/configuration` → nulls); notifications go to a callback. URI and UTF-16 position helpers, incremental change computation. Tested against `scripts/fake-lsp` (python3).
- `lsp_manager.rs`: one server per (project, server command); the project's folders are the workspace folders. A server **starts when the first file in its language opens** and gets `shutdown`/`exit` **10 minutes after the last one closes**. After a crash it restarts with backoff (1, 2, 4 s), at most 3 times.
- Sync: `didOpen`, incremental `didChange`, `didSave`, `didClose`; Claude's edits to files that are not open go out as `workspace/didChangeWatchedFiles` (build and VCS folders filtered).
- Diagnostics (underlines, gutter, a "N problems" list in the status bar that jumps to the line), completion, hover, go to definition (opens other files), Format Document (⌥⇧F), format on save (Settings, default off).
- Settings ▸ Language servers: commands for Rust, TypeScript/TSX, JavaScript, Python and Go (defaults from the plan). A missing server shows an install hint in the editor's status bar.

**Manual checks**
- [ ] With rust-analyzer installed, open a `.rs` file: diagnostics, completion, hover and ⌘-click go to definition work.
- [ ] `ps` shows no language server before opening a file; close all `.rs` files and wait 10 minutes: rust-analyzer exits.
- [ ] Kill rust-analyzer (`kill`): it restarts; kill it 4 times: the status bar says it crashed too often.
- [ ] Turn on format on save; save a badly formatted file: it is formatted.

## M24 — `ProcessRunner`, repositories, status (2026-11-23)

**Done**
- `anveg_core::process`: runs a command with the captured environment and a working directory, with a timeout, cancellation, stdout/stderr capture, stdin, stderr progress lines and JSON decoding. **Commands that change a repository take that repository's lock**, so they never overlap (tested).
- `anveg_core::git`: everything through the `git` CLI. Reads run with `GIT_OPTIONAL_LOCKS=0` (so `git status` never rewrites the index and wakes the watcher); every command with `GIT_TERMINAL_PROMPT=0`.
- Repositories found per project folder (`rev-parse --show-toplevel`); several repositories get a switcher at the top of the Git tab; linked worktrees are listed with their branches.
- `git status --porcelain=v2 -z --branch`: Conflicts, Staged, Changes, Untracked, the branch, and ↑ahead ↓behind / "not published".
- Refreshes: index, HEAD and refs changes; working-tree changes (300 ms after the last one); window focus. **Only while the Files, Git or GitHub tab is visible. No polling.**

**Manual checks**
- [ ] In a 10,000-file repository, edit a file: the Git tab updates within about 300 ms (`git status refreshed ms=…` in the log at debug level).
- [ ] Switch to the Sessions tab and leave the app idle: no `git` processes (`ps`, or `sudo fs_usage`).

## M25 — `DiffView` and file diffs (2026-11-23)

**Done**
- `diff_view.rs` on gpui-component's virtualized diff: unified, syntax-highlighted, hunk headers, per-hunk buttons. Above 5,000 lines: "Large diff — Show anyway".
- Clicking a file in the Git tab opens `git diff [--cached]`; untracked files show as all-new; binary files show "Binary file changed". Clicking a line on the new side opens the file there.

## M26 — Staging, hunks, discard, commit (2026-11-23)

**Done**
- Stage/unstage files (`git add`, `git restore --staged`, with `git rm --cached` before the first commit), Stage All / Unstage All per section.
- Hunk staging builds a one-hunk patch and runs `git apply --cached` (`-R` to unstage). **Tested on CRLF files and on files without a final newline.**
- Discard (file or hunk) always asks, and **copies the current file to the Trash first**; untracked files are moved to the Trash.
- Commit box: summary (hint past 72 characters), description, Amend (pre-fills the last message), Commit (⌘↩), and **Stage All and Commit** when nothing is staged. Hook output (pre-commit…) is shown when a commit fails. Signing follows the user's git config.

**Manual checks**
- [ ] Stage one hunk of a CRLF file; `git diff --cached` shows just that hunk.
- [ ] Discard a hunk: the dialog, then the change is gone and a copy of the file is in the Trash.
- [ ] Commit with a failing pre-commit hook: the hook's output appears.

## M27 — Branches and remotes (2026-11-23)

**Done**
- Branches view: local and remote branches with their last commit. Click to check out (git's own message if changes block it; a remote branch checks out a tracking branch). New Branch… (from the current branch or any listed one), Rename…, Delete… — a branch with unmerged commits needs a second, explicit "Delete Anyway".
- Fetch, Pull (fast-forward only by default; Settings ▸ Git ▸ Pull: Merge or Rebase), Push (the first push publishes the branch with `--set-upstream`). Progress line from git's stderr and a Cancel button. Authentication failures explain how to set up a credential helper or use the Terminal tab.

**Manual checks**
- [ ] Push a new branch: it is published (`not published` disappears).
- [ ] Pull with diverged branches in fast-forward-only mode: git's refusal is shown.
- [ ] Fetch from a remote that needs a password without a credential helper: the explanation, and no hang.

## M28 — History and stash (2026-11-23)

**Done**
- History view: the current branch's last 200 commits; a click opens the commit's diff as a tab.
- Stash view: Stash Changes… (with a message, includes untracked files), Apply, Pop, Drop (asks).

---

## M29 — `gh` detection and PR list (2026-11-23)

**Done**
- `anveg_core::gh`: every call uses `--json` with explicit fields and `serde` with optional fields; rate limiting is recognised. `scripts/fake-gh` answers with fixtures for manual tests and logs every call (`FAKE_GH_LOG`).
- `gh --version` and `gh auth status` run after the login environment is captured, and again on window focus (at most every 30 s) until `gh` is ready. Enterprise hosts work through `gh`'s own config.
- GitHub tab: the repository (`gh repo view`), pull requests with filters **Mine / Review Requested / All Open** (number, title, author, branch, draft, review state, a checks icon), and the current branch's CI runs.

## M30 — PR detail and actions (2026-11-23)

**Done**
- A PR opens as a tab: title, author, branches, state, size; **Overview** (Markdown description, checks with status, reviews and the review decision, read-only comments) and **Files Changed** (`gh pr diff` in a `DiffView`).
- Open in Browser, Copy Link, Check Out (warns first when the working tree has changes), Mark Ready for Review (drafts), Merge… (squash, merge or rebase; GitHub's message when branch protection refuses), Close… (asks).

## M31 — Create PR and CI runs (2026-11-23)

**Done**
- New Pull Request (GitHub tab): a form tab with base (the repository's default branch), title and body pre-filled from the branch's commits, and Draft. It pushes the branch first when needed (publishing it if it has no upstream), runs `gh pr create`, then opens the new PR.
- CI runs: the latest run's status also shows in the Git tab header. A run opens as a tab with its jobs; **Show Failed Logs** (`gh run view --log-failed`, a read-only, searchable text tab), **Re-run Failed Jobs**, **Open in Browser**.

## M32 — Claude integrations and refresh rules (2026-11-23)

**Done**
- **Ask Claude to Fix** (failed checks in a PR, failed runs): saves the last 300 lines of the failed log to a temporary file and types a prompt naming the PR or run and the check, with `@<log file>`, into the active Claude session. **Never presses Enter.**
- **Open Linked Claude Sessions** (PR tab): runs `claude --from-pr <number>` in a new terminal tab.
- Refresh: when the GitHub tab is shown, on window focus, on ⟳, and **every 60 s only while the tab is visible and its window has focus**. Rate limits double the interval (up to 16×). Hidden: nothing runs (checked with the fake `gh` call log: no calls until the tab was shown; hidden PR tabs restored at launch made no calls).

**Manual checks (Phase 6)**
- [ ] Without `gh`: the GitHub tab shows the install and sign-in steps; after `brew install gh` + `gh auth login`, Check Again shows your PRs.
- [ ] PR list loads in under 2 s for a typical repository; switch filters.
- [ ] Open a PR: description, checks, reviews, comments; Files Changed shows the diff.
- [ ] Check Out with local changes: the warning first.
- [ ] Merge on a protected branch: GitHub's refusal is shown.
- [ ] New Pull Request from an unpublished branch: it is pushed, the PR is created and opens.
- [ ] A failed run: Show Failed Logs; Re-run Failed Jobs; Ask Claude to Fix types the prompt (not sent).
- [ ] Leave the Sessions tab shown for a few minutes: no `gh` processes.

---

## Phase 4–6 verification on Linux (2026-11-23)

Exercised under Xvfb in a demo repository (fake Claude, fake gh, fake language server):
- Files tab: ignore rules (`target/` hidden), git colours, context menu, Mention in Claude typed `@README.md ` into the session.
- Editor: highlighting, typing, dirty marker, completion popup, hover, a diagnostic and "1 problem", external change while dirty → banner → Compare and Reload, ⌘S keeping the trailing newline.
- Git tab: sections, a hunk staged from the diff, commit with ⌘↩ from the summary field, History → commit diff, New Branch… through the prompt.
- GitHub tab: PR list and runs, PR overview and Files Changed, failed log tab; restart → lazy restore.
- ⌘-click on `src/main.rs:6:4` in a shell opened the file at line 6, column 4.
- ⌘P quick open.
- Discard Hunk: the dialog, then the hunk was gone and a copy of the file was in the Trash.
- Release build: a 10,000-line Rust file reached its first frame **37 ms** after the click (target: under 200 ms). The log line `file opened (first frame) … ms=` measures it on a Mac.
- Release build, Git tab and a diff open, 30 s idle: **0.57 % CPU, no `git` or `gh` process**, one status refresh in total. RSS was 185 MB, mostly Mesa's software renderer (llvmpipe) under Xvfb; measure on a Mac before drawing conclusions.

**Bugs found and fixed while testing**
- The terminal's bounds were measured from a canvas laid out below the grid, so ⌘-click missed every path.
- Open git diff tabs did not update when files changed outside the app; they now reload whenever the Git status refreshes.
- GitHub tabs restored at launch were created before `gh` detection finished and never loaded; they now load when `gh` becomes ready. The GitHub tab's first refresh could also run before the branch was known (no CI runs); a refresh asked for while one runs now runs again afterwards.
- New document tabs could open off-screen in a long tab strip; the strip now scrolls and keeps the shown tab in view.

**Notes**
- In a dialog whose only action is destructive (Discard, Delete, Drop), Enter closes it without doing anything; the action needs a click.
- Git diff tabs follow outside changes only while the Files, Git or GitHub tab is shown (that is when git status is watched). Otherwise they update on the next git operation or when one of those tabs is shown again.
- `scripts/check-macos.sh` now needs `zig` on Linux (for the grammars' C code); it passes.

---

## Notes panel (owner's request, 2026-11-24)

**Done**
- A **toolbar on the right edge** of the window. Its first button (also ⌘⌥N, View ▸ Notes) shows or hides the **Notes panel**, which sits beside the right side's tabs and can be resized. Open/closed and the width are kept per window.
- Tabs: **Notes** (the default), the user's own tabs (`+`, for example "Milestone 3"; Rename Tab… and Delete Tab… — a deleted tab's notes move to Notes), and **Archive**.
- Every tab except Archive always ends with an **empty note**. Typing into it makes it a note (focus and cursor stay) and a new empty note appears below. Notes left empty are dropped the next time the file is loaded.
- Each note has **Send** and **New Session**:
  - **Send** pastes the note into the session selected in the sidebar (if it is running) and **presses Enter** 150 ms later. With no running session selected, a message says so and the note stays.
  - **New Session** starts `claude --session-id <id> … -- "<note>"`, so the note is the session's first message (checked with Claude Code: multi-line text and text starting with `-` both work). The session is named after it, as with any first prompt.
  - Either way the note moves to the **Archive**, which shows where it went ("Sent to “…”" / "Started session “…”", when, how many times). From the Archive a note can be sent again, Restored to the tab it came from, or deleted.
- Move… moves a note to another tab; deleting a note with text asks first.
- **Storage:** `~/Library/Application Support/Anveg Code/notes/<project-id>.json` (tabs and notes, written atomically 400 ms after the last keystroke, and at once when the window closes or the app quits). **Nothing is written in the project folder.** `anveg_core::notes` has the model, with tests.
- `scripts/fake-claude` accepts `-- <prompt>` and treats it as the first message.

**Verified under Xvfb:** writing notes (saved as typed), New Session with a two-line note (the fake Claude received it as its first message), Send into the running session (pasted and submitted), the Archive entries, a "Milestone 3" tab, restart (tabs, notes and the open panel came back), Send with no running session (message, note kept), and the always-present empty note.

**Manual checks**
- [ ] ⌘⌥N or the toolbar button: the panel opens and closes; drag its edge; relaunch: same state and width.
- [ ] Type in the empty note: a new empty one appears below.
- [ ] Select a running session, Send: the text appears in Claude's prompt and is submitted; the note is in Archive.
- [ ] New Session on a multi-line note: a new session starts with it as the first message.
- [ ] `+` ▸ "Milestone 3"; add notes; Move… one to Notes; Delete Tab…: its notes land in Notes.
- [ ] Archive ▸ Restore: the note goes back to its tab.

---

## Change: a clearer selected session (2026-11-24)

The owner found the selected session hard to see, especially in dark mode: the row used the theme's "secondary" surface, barely lighter than the dark sidebar.

**Done**
- The selected row (sessions list, file tree, quick open) is tinted with the theme's accent blue (30 % in dark mode, 16 % in light), and the selected session also gets a solid blue bar on its left edge and a medium-weight title. Hovering other rows is unchanged.
- Debug builds take `ANVEG_THEME=dark` or `ANVEG_THEME=light` to force the app theme, for checking on machines without a system appearance (Linux under Xvfb). Release builds ignore it.

**Manual checks**
- [ ] Dark mode: the selected session is obvious at a glance; ⌘⇧] / ⌘⇧[ move it.
- [ ] Light mode: the same.
- [ ] Multi-select with ⌘-click: every selected row is highlighted.

---

## Toolbar commands (owner's request, 2026-11-24)

**Done**
- Per-project **toolbar commands**: a name, a shell command, an optional shortcut, "Show in toolbar", and "New terminal each time". Stored with the project in `projects.json` (app data folder; nothing in the project).
- Their **buttons** sit in the top bar, right of the tabs, in the order set in the editor; a gear button (and File ▸ Toolbar Commands…) opens the editor as a tab: add, edit (saved on Enter or a moment after you stop typing), Run, reorder (↑/↓), show/hide in the toolbar, delete (asks).
- **Running a command** types it into an interactive login shell in the project's main folder, in a terminal tab named after the command:
  - by default each command has **its own tab** and reuses it: if the last run is still going (a program other than the shell is in the foreground), it sends **Ctrl-C** first, then runs again; if the tab's shell has exited, a new shell starts in it;
  - with **New terminal each time**, every run opens a new tab.
  - Command tabs are not restored after a restart (the next run makes them again).
- **Shortcuts:** typed like `cmd-shift-b` (`Cmd+Shift+B` is accepted too) or a function key (`f5`). They must use ⌘ or be a function key (every other key belongs to the terminal and Claude) and must not be one the app already uses; mistakes are explained under the field. Hidden commands still run from their shortcut. A shortcut only runs the command of the window's own project; elsewhere the key passes through.

**Verified under Xvfb:** adding a command in the editor (it appeared in the toolbar at once), an invalid shortcut (`ctrl-b`, explained), Build from the toolbar in its own tab, ⌘⇧B while it was running (`^C`, then a fresh run in the same tab), hiding Build (its button left; ⌘⇧B still ran it), and "New terminal each time" (two Hello tabs).

**Manual checks**
- [ ] Toolbar Commands: add "Build" = `cargo build`, shortcut `cmd-shift-b`; a ▷ Build button appears.
- [ ] Click it twice during a long build: the first run is stopped and it starts again in the same tab.
- [ ] Add "Run" with New terminal each time: each click opens a new tab.
- [ ] Turn off Show in toolbar: the button goes; the shortcut still works.
- [ ] Two projects with the same shortcut: each window runs its own command.

---

## Change: full-screen windows come back full screen, as tabs (2026-11-24)

The owner reported that windows closed in full screen reopened as screen-sized windows. `state.json` only knew "maximized", which a full-screen window was saved as.

**Done**
- `SavedBounds.fullscreen` (old files: `false`). A full-screen window saves its windowed frame plus `fullscreen: true`, and reopens with `WindowBounds::Fullscreen` (GPUI enters full screen right after the window opens).
- Project windows share a macOS **tab group** (`tabbingIdentifier` `dev.anveg.code.project`). With System Settings ▸ Desktop & Dock ▸ *Prefer tabs when opening documents* on "In Full Screen" (the default) or "Always", a project opened while the app is full screen (⌘O, Open Recent, the welcome window) becomes a tab of the full-screen window.
- **Restore on launch:** windowed windows open first. The first full-screen window opens full screen; once it is (up to 4 s), the other full-screen windows open at their frames and macOS adds them as its tabs, which puts them in full screen too. If tabs are set to "Never" (`AppleWindowTabbingMode` = `manual`), each full-screen window gets its own space instead. If the first never reaches full screen, the rest open full screen on their own.
- Tab order after a restart follows the order the windows were opened, not necessarily the order of the tabs when you quit.

**Not verified:** none of this can run on Linux (no full screen or window tabs under Xvfb). Checked: it type-checks for macOS, and windowed restore still works on Linux.

**Manual checks (Mac)**
- [ ] Put a project window in full screen, quit, relaunch: it opens in full screen.
- [ ] With two project windows tabbed in full screen, quit and relaunch: one full-screen window with both tabs.
- [ ] While in full screen, ⌘O another folder: it opens as a new tab.
- [ ] System Settings ▸ Prefer tabs: Never, two full-screen windows, relaunch: two full-screen spaces.
- [ ] A normal (windowed) window still reopens at its size and place.

---

## App icon (2026-11-24)

The owner picked option D, "Session Orbit", from six concepts on a Claude Design canvas: a prompt in the centre with three sessions orbiting it, coloured like the sidebar's status dots (blue working, amber needs input, grey idle), on a dark navy rounded square.

**Done**
- `assets/icon/AppIcon.svg` (source, on the macOS 824/1024 grid) and `assets/icon/AppIcon.icns` (16–1024 px, PNG entries, 11 sizes).
- `scripts/bundle-macos.sh` copies the icon into `Contents/Resources` and sets `CFBundleIconFile`; `scripts/install-macos.sh` touches the installed app so Finder and the Dock reload the icon.
- `scripts/render-icon.js` (Playwright's Chromium) renders the SVG at every size; `scripts/make-icns.py` packs the PNGs into the `.icns` without Apple tools.

**Manual checks (Mac)**
- [ ] `scripts/install-macos.sh --open`: the Dock, Finder, Launchpad and ⌘-Tab show the new icon.
- [ ] If an old generic icon sticks in the Dock, remove the app from the Dock and add it again (macOS caches icons).

---

## Session bar (owner's request, 2026-11-24)

A bar above every Claude session (main and split pane). The owner chose: compact next to the context meter, not in the ⋯ menu; buttons disabled when the session can't take them (except the few that work mid-turn, such as /btw); the context display can be turned off in Settings; and buttons of their own.

**Done**
- **Bar:** Model (shows the current model, sends `/model`), Effort (shows the level, `/effort`), the **context meter** (bar and %, amber from 70 %, red from 85 %, tokens in its tooltip) right next to **Compact** (`/compact`), **Stop** (Esc: interrupts a turn or dismisses a dialog), **Rewind** (`/rewind`), **Clear** (`/clear`, asks first), a **⋯ menu** (/context, /usage, /status, /memory, /init, /recap, /export, /plan, Side Question… = `/btw` with a question you type, Edit Session Buttons…), your **own buttons**, and a gear that opens their editor. Not shown when the session isn't running.
- **What is usable:** waiting for a prompt: everything. Working: Stop, /btw and own buttons marked "Usable while Claude is working". A permission or question dialog open: only Stop (typing would answer it). Ended: nothing.
- **Sending:** a one-line command is typed, a multi-line one pasted; Enter follows 150 ms later (as for /rename). The keyboard then goes to the session, so pickers such as /model can be driven at once.
- **Model, effort and context come from Claude Code's status line.** For sessions the app starts, its `--settings` file (in the app's data folder) sets `statusLine` to `anveg-hook statusline`, which forwards model, effort and context-window numbers to the app over the hook socket and then runs **your own** status line command (project `.claude/settings.local.json`, then `.claude/settings.json`, then `~/.claude/settings.json`) with the same input, so your terminal status line still shows. Nothing in your Claude Code configuration is changed.
- **Setting:** Settings ▸ Status and resources ▸ "Context, model and effort above sessions" (on by default; applies to sessions started afterwards). Off, the app does not set a status line; the meter is then **estimated** ("≈") from the transcript's last reply (input + cache tokens against 200k, or 1M once past 200k), and the model comes from the transcript.
- **Own buttons** (Session Buttons tab; also from the ⋯ menu): label, the text to send, "Usable while Claude is working", reorder, delete (asks). App-wide, in `settings.json`.
- Extra Lucide icons (brain, fold-vertical, circle-stop, eraser) through a small asset source (`app_assets.rs`) on top of gpui-kit's default set.

**Fixed on the way**
- Prompt buttons ran inside the window's own update, so an action that updated the window panicked ("already being updated"); this also affected "Don't Save" in the unsaved-files prompt. They now run deferred on the window.
- Text fields in the Toolbar Commands editor (and the new Session Buttons editor) were meant to save when they lose focus, but the input never reports that here; they now also save 600 ms after typing stops.

**Verified under Xvfb** (fake-claude now runs the status line command: +30k tokens per prompt, `/compact` → 10k, `/effort X`): the bar with "Fake 1", "Effort: high", 0 % → 30 % after two prompts → 5 % after Compact; Effort changing to "max"; amber at 75 % (dark theme); Clear asking first; the ⋯ menu; Side Question sending `/btw …`; adding two own buttons (both appear; one sends its text); the setting off: "≈25 %" from the transcript, the model from the transcript, the plain hooks file used.

**Manual checks**
- [ ] Start a session: Model and Effort show the real model and level after the first reply; the meter shows the same % as `/context`.
- [ ] Click Model: the /model picker opens and takes the arrow keys at once.
- [ ] During a long turn: only Stop, Side Question and "while working" buttons are enabled; Stop interrupts.
- [ ] On a permission prompt: only Stop is enabled.
- [ ] Compact: the meter drops after compaction.
- [ ] With your own status line in `~/.claude/settings.json`: it still shows at the bottom of Claude's UI.
- [ ] Settings: turn the status line off, start a new session: the meter shows "≈".

---

## Change: window tabs in full screen, no slide-down title bar (2026-11-25)

The owner reported two full-screen problems on their MacBook: (1) the other project windows' tabs could not be seen, so switching was only possible from the Window menu; (2) moving the pointer to the top slid macOS's title bar (window buttons) down over the app's own top rows. Expected, as in IntelliJ IDEA: tabs on top for switching windows, and nothing covering the UI. Asked for the window tabs row to sit above the Sessions/Files row.

**Done**
- **Window tabs row** (`window_tabs.rs`): in full screen, a full-width row at the very top of each project window, above the Sessions/Files row and the Claude/Terminal row. One tab per open project window (name, the folder in its tooltip, an amber dot when one of its sessions needs input, × to close that window); the current window's tab is marked. Order: the windows in this window's macOS tab group first, in tab order, then any other project windows (in another full-screen space, or not full screen) in opening order; clicking one brings that window forward (switching space if needed). On the right: **Exit Full Screen** (also ⌃⌘F; replaced by the green window button, see the follow-up). Not shown outside full screen.
- In full screen the sidebar's empty title bar (room for the window buttons) is dropped, so Sessions/Files sits on one line with Claude/Terminal.
- **The slide-down title bar is hidden in full screen** (macOS): the app observes `NSWindowDidEnterFullScreenNotification` and hides the window's title bar view (the view holding the window buttons and the native tab bar), and shows it again on `NSWindowWillExitFullScreenNotification`, before the exit animation. Revealing the menu bar then shows only the menu bar. The window buttons' jobs are covered by the row (exit, close) and the menus.
- `ModelEvent::WindowsChanged` (a window opened or closed) and `AttentionChanged` redraw the rows in every window.
- Debug builds: `ANVEG_WINDOW_TABS=1` shows the row outside full screen too.

**Fixed on the way:** the row read its own window through the model while drawing it, which panicked; it now reads itself directly.

**Verified on Linux** (Xvfb with the Openbox window manager, two project windows): no row in a normal window; the row appears when the window goes full screen; Sessions/Files lines up with Claude/Terminal; clicking the other window's tab brings it forward and its row marks itself; × closes the other window and the row updates; Exit Full Screen leaves full screen.

**Not verified:** the macOS parts (hiding the title bar, tab-group order, switching between tabs of one full-screen window) can only run on a Mac. They type-check for macOS. If the title bar still slides down, the hiding did not take; the tabs row works either way.

**Manual checks (Mac)**
- [ ] Two project windows, one full screen, ⌘O the other folder: both are tabs; the row at the top shows both; clicking switches without leaving full screen.
- [ ] Move the pointer to the top edge: only the menu bar appears; the row and the Sessions/Claude rows stay visible.
- [ ] Exit Full Screen in the row: the window returns to its size with its window buttons back.
- [ ] A session needing input in the other window: its tab shows an amber dot.
- [ ] × on the other window's tab closes it (asking first if it has running sessions).

**Follow-up (2026-11-26):** the owner confirmed it works on the Mac and asked for the window buttons in the row. The row now starts with **close, minimize and exit full screen drawn like macOS's** (red, grey, green; 12 px, glyphs on hover). Minimize is grey and does nothing, as macOS shows it in full screen. The separate Exit Full Screen button at the right end is gone (green does it). Red, like ⌘W, asks about running sessions and unsaved files first. Fixed on the way: closing through the action (red, or × on the current window's tab) did nothing when no element had focus; the buttons now call the close check directly, for other windows' tabs too. Verified under Xvfb + Openbox: the buttons in dark theme, glyphs on hover, green leaves full screen, red closes the window, × closes the other window.

---

## Change: welcome window closes properly; "Open Project…" (2026-11-26)

The owner reported that the welcome window's red button only seemed to minimize it, that it could not leave full screen, and asked to rename Open Folder to Open Project.

**Done**
- **Closing the welcome window quits** when no project window is open (red button or ⌘W), as IntelliJ IDEA's welcome screen does. Before, the window closed but the app stayed running with no window, which looked like a minimize. Quitting goes through the normal quit (nothing to ask with no project open).
- **⌘W on the welcome window** did nothing before (nothing in it had keyboard focus); the window now takes focus when it opens.
- **Opening a project from the welcome window now closes it.** Clicking a recent project (or Open Project…) left the welcome window open: it was asked to close while still handling the click, which silently failed. The close is now deferred, and it does not quit.
- **Full screen:** the title bar is only hidden for project windows (identified by their macOS tabbing identifier). The welcome window has no window-tabs row, so it keeps macOS's slide-down bar in full screen and can leave it with the green button as usual.
- **Renamed** "Open Folder…" to **"Open Project…"** in the File menu and on the welcome window (⌘O; it still picks a folder).

**Verified on Linux** (Xvfb + Openbox): closing the welcome window with the window manager's close button and with ⌘W quits; opening a recent project closes the welcome window and keeps the app running; the button reads Open Project….

**Manual checks (Mac)**
- [ ] With no project open, the welcome window's red button quits the app (no Dock dot left).
- [ ] Welcome window in full screen: moving to the top shows the window buttons; green leaves full screen.
- [ ] Project windows in full screen still have no slide-down bar.
- [ ] File ▸ Open Project… (⌘O) opens the folder picker.

---

## Chime when Claude finishes (owner's request, 2026-11-26)

**Done**
- When a session goes from working to idle (Claude finished its turn, the same moment as the "Finished" notification), the app plays a **chime** (first a soft two-note bowl tone; replaced by the "bass riff", see the follow-up below).
- It is synthesised in code (`anveg_core::chime`, a 16-bit mono WAV), written once to `<app data>/sounds/finished-v1.wav`, and played with macOS's `/usr/bin/afplay` on a background thread (Linux, for development: `paplay`, else `aplay`). No audio library and no new dependency. Several sessions finishing within 1.5 s give one chime.
- **Settings ▸ Status and resources ▸ Sound when Claude finishes:** Off / When away (only when that session is not in front of you: its window is not active or it is not shown in a pane) / **Always** (default), with ▷ to hear it.

**Verified under Xvfb:** a fake session finishing a turn writes the WAV and runs the player (none is installed in the container, so nothing is heard there). Unit tests check the WAV header and length, the peak level, a click-free start, a silent end, and that the low note still rings after a second.

**Manual checks (Mac)**
- [ ] Settings ▸ ▷ plays the chime.
- [ ] A session finishing a turn plays it once (Always).
- [ ] When away: no chime while you watch the session; a chime when it is hidden or the app is in the background.
- [ ] Off: silent.

**Follow-up (2026-11-26): a new chime, chosen by the owner.** Candidates were rendered with a small Python synthesiser and listened to first (melodic, then lower, then shorter, then L5 "deep bowls" with hip-hop/rock touches). The owner picked **"bass riff"**: a funky plucked bass climbing C2, E♭2, F2, G2 and landing on a deep bowl at C2 with an 808-style sub underneath (a sine gliding down to its pitch, gently saturated so laptop speakers hear it), in a small Schroeder room reverb; 2.8 s, peak about -7 dBFS. `anveg_core::chime` was ported from the Python sample for sample: its output is bit-identical to the file the owner approved (all 123,479 samples). The cached file is now `sounds/finished-v2.wav`, so the old chime is not reused. To hear it without the app: `cargo run -p anveg_core --example chime -- chime.wav`.

---

## Split diffs and the Git activity log (owner's request, 2026-11-26)

The owner asked for a split view of each changed file when committing (before on the left, read-only; after on the right, editable; changed rows and the changes inside them highlighted; changes revertable one by one) and a log of what was sent and received. Answers to the questions asked first: the log is about **git push / pull / fetch**; the sides **follow staging**; edits are **saved automatically**; split is the **default with a toggle**, commits and pull requests included.

**Done — split view (`split_diff_view.rs`, `anveg_core::side_diff`)**
- A changed file from the Git panel opens side by side, in two code editors (syntax colouring, line numbers, search):
  - **Changes:** staged version (read-only) | working file, **editable and saved automatically** half a second after typing stops (⌘Z undoes, including a Revert).
  - **Staged:** last commit | staged version, both read-only.
  - **New:** empty | working file.
- Changed lines are tinted (green added, red removed, blue changed); **what changed inside a line** is tinted more strongly (word-level diff of paired lines; skipped on very long or almost wholly changed lines). A pure insertion or deletion leaves a line marking the gap on the other side.
- A **middle strip** joins each change across the two sides with a band and holds its buttons: **Revert** (puts the left side back on the right; undoable) and **Stage** for working changes, **Unstage** for staged ones. Stage/Unstage write just that change into the index (`git hash-object` + `git update-index --cacheinfo`, keeping the file mode), so the working file is never touched.
- **Scrolling one side scrolls the other** to the matching line (equal stretches one to one, changed blocks in proportion). ↑/↓ jump to the previous/next change; the header shows the count.
- The tints are painted over the editors after they lay out each frame (the editor records its layout while painting), so they never lag behind scrolling.
- **Outside changes:** if the file changes on disk (Claude, a formatter) and there are no unsaved edits here, the right side reloads; with unsaved edits nothing is overwritten and a bar offers *Reload (drop my edits)* / *Keep mine (overwrite)*. A save also checks the disk first. CRLF files are shown and diffed as LF and written back as CRLF. Binary, non-UTF-8 and files over 4 MB show a message (the unified view still works).
- **Split / Unified** toggle on every diff (saved in `settings.json` as `diff_split`, default split). Commits, pull requests, "compare" and the activity log's diffs use gpui-component's read-only side-by-side mode, which also highlights changes inside lines.

**Done — Git activity log (`anveg_core::git_activity`, Git ▸ Activity)**
- Around every push, pull and fetch (Git panel, and the push made when creating a pull request) the app snapshots the branch refs before and after. The log shows, newest first:
  - **Push:** "Sent N commits to origin/x" (or "Sent new branch …"), the commits and the changed files.
  - **Fetch:** "Received N commits on origin/x" for each remote branch that moved.
  - **Pull:** "Pulled N commits from origin/x into x" (or the remote and local moves separately when they differ).
  - Failures, with git's message (e.g. a rejected push).
- **Changes** opens that range's diff (before → after, side by side); a commit opens its own diff; a file opens the range's diff.
- The toast after a push/pull now says what happened ("Push finished: sent 1 commit to origin/feature-x").
- Stored per project in `activity/<project-id>.json` in the app's data folder (the newest 100), never in the repository.

**Fixed on the way:** reloading the left side after a save reset its scroll position (it is now only replaced when it changed). The Git panel's view row wraps, so "Stash" and "Activity" fit a narrow sidebar.

**Verified under Xvfb** (with a local bare "remote" and a second clone as a teammate): the split view of a file with a changed line, inserted lines, a renamed function and a deleted line; synchronised scrolling; Revert (written to disk); Stage of one change (only that change staged, checked with `git diff --cached`); typing on the right (saved ~0.5 s later; ⌘Z); the staged view and Unstage; a change made outside the app reloading the right side; Split ↔ Unified; a commit side by side; dark theme; push (new branch), push, a rejected push, a teammate's commit pulled, the log after a restart, and the pull's Changes side by side. Unit tests: hunks, inline ranges, revert/accept, line mapping, partial staging in a real repository, and push/fetch/pull/failed push against a bare remote.

**Manual checks**
- [ ] Open a file Claude changed from Git ▸ Changes: the split view; scroll one side, the other follows.
- [ ] Revert one change; ⌘Z brings it back; the file on disk follows within a second.
- [ ] Stage one change: only it appears under Staged; the file on disk is unchanged.
- [ ] Edit on the right while Claude edits the same file: the bar appears instead of losing either change.
- [ ] Push, then Git ▸ Activity: what was sent; Changes shows it side by side.
- [ ] Pull a teammate's work: "Pulled N commits…", with the files.

**Follow-up (2026-11-26): clearer failures, with details.** The owner found the raw git error in Git ▸ Activity unclear. A failed entry now shows the failure in plain words and what to do (`git_activity::explain`): the remote has commits you don't have (pull first), the remote refused the push, git could not sign in, the remote was not found, the remote could not be reached, git took too long, the branches diverged, uncommitted changes are in the way, the pull stopped with conflicts, the branch has no upstream, nothing to push, no remote; anything else shows git's own first error line. Clicking it (or "Details…" on any entry) opens a tab with the explanation, the command that ran (now recorded with each entry), repository, branch, time (UTC and relative), what moved, and git's full output as selectable text, with **Copy Output** and **Run in Terminal** (the same command, `git -C <repo> …`, e.g. to sign in interactively). Details tabs are not restored after a restart. Verified under Xvfb with the rejected push from the earlier test; unit tests cover the explanations.

---

## GitHub through its API (no `gh`), sign-in, Publish and Open from GitHub (owner's request, 2026-11-26)

**Done — API client (`anveg_core::github_api`)**
- Blocking HTTP with `ureq` 3.5 over rustls (ring provider). Certificates are checked against the operating system's trust store (`rustls-platform-verifier`), so no root list ships and corporate CAs work. `HTTPS_PROXY` is honoured. Redirects are followed, and the token is dropped when one leaves the host (CI log downloads). Pinned: `ureq =3.5.2`, `rustls =0.23.46`, `keyring =3.6.3`. No new licence was needed (`cargo deny`).
- Headers: `Authorization: Bearer`, `Accept: application/vnd.github+json`, `X-GitHub-Api-Version: 2022-11-28`, `User-Agent: AnvegCode`.
- Paging follows `Link: rel="next"` up to a limit.
- Errors:
  - 401 → `SignedOut` (the app signs out and asks again);
  - 403 with `x-ratelimit-remaining: 0` / `retry-after` / "rate limit", and 429 → the existing `RateLimited` (with "try again in about N min");
  - 404 → an explanation;
  - 422 and others → GitHub's message plus its `errors[]`.
- The network sits behind a `Transport` trait; tests use a fake.
- Every `gh` operation is re-implemented, keeping the public types in `gh.rs` (the CLI parts are gone), so `github.rs` barely changed:
  - repo info, runs, run detail + jobs, failed-job logs, re-run failed jobs, pull request checks (check runs + commit statuses mapped to gh's buckets), the diff (`application/vnd.github.diff`), merge, close and create are REST;
  - the pull request **list and details** are one **GraphQL** query each: REST has no review decision or check roll-up, which would cost two or three more requests per pull request. "Ready for review" also uses GraphQL, since REST has no endpoint for it;
  - **Checkout** uses git: fetch the head branch and switch with tracking, or `refs/pull/N/head` → `pr-N-<branch>` for forks.
- The repository comes from the `origin` remote, else the first GitHub remote, read as configured (`remote.<name>.url`, before any `insteadOf` rewriting). https, `git@`, `ssh://` and `git://` forms are parsed; other hosts are not GitHub.

**Done — sign-in (`anveg_core::github_auth`, `model.rs`)**
- `GhState`/`gh_path` detection is replaced by `AuthState { Checking, SignedOut, SignedIn { login } }`. At start the token is read from the keychain and checked with `GET /user`:
  - rejected → signed out, and the token is forgotten;
  - GitHub unreachable → stays signed in.
- **Sign in with GitHub:** the OAuth device flow (`github.com/login/device/code`, then polling `/login/oauth/access_token` with `slow_down`, denied and expired handled). It shows the code with Copy, opens the verification URL, and can be cancelled. Scopes: `repo read:org workflow`. The client ID comes from Settings ▸ GitHub (`github_client_id`), else `ANVEG_GITHUB_CLIENT_ID` at run or build time; without one, the button explains and offers the token route.
- **Personal access token** pasted in Settings ▸ GitHub (masked field, cleared after saving; checked before it is kept). **Sign Out** deletes it.
- The token lives only in the **macOS Keychain** (`keyring`, service `dev.anveg.code.github`, `…dev.github` for debug builds). It never goes to a file, the log or a command line: `Secret` prints as `Secret(…)`.
- **git uses it:** while signed in, every git command the app runs gets `GIT_ASKPASS` (a small script in the app data folder that answers only github.com prompts, `x-access-token` plus the token from `ANVEG_GIT_TOKEN`). Pushing, pulling, fetching and cloning over https need no separate login; your own credential helper still comes first.
- The GitHub tab, PR and run tabs, Publish and Open from GitHub show a sign-in panel when signed out.

**Done — Publish to GitHub** (File menu, the GitHub tab when the project has no repository or no GitHub remote, and the welcome window's "Publish a Folder to GitHub…", which picks a folder, opens it and shows this tab)
- Name (from the folder, made GitHub-safe), description, private (default) or public, owner (you or one of your organizations from `GET /user/orgs`).
- Checks first, changing nothing on failure:
  - the folder must not be inside another repository;
  - `origin` must not exist; if it does, it stops and says how to rename it;
  - with no commits, it **asks** before committing all files ("Initial commit").
- Then: `POST /user/repos` or `/orgs/{org}/repos` (`auto_init: false`), `git init` if needed, the first commit, `git remote add origin <https URL>`, and `git push -u origin HEAD`. The push goes into the Git activity log.
- 422 "already exists" → "A repository named “x” already exists in your account. Choose another name." If the repository was created but a later step failed, the message says so and what to do.

**Done — Open from GitHub** (File menu and the welcome window)
- A window listing your repositories (`GET /user/repos`, sorted by updated, paged), with a filter and a field for any owner/repo or URL.
- Clone… asks for a parent folder (native picker). The target is `<parent>/<name>`, refused if it exists and is not empty.
- `git clone --progress` runs with progress and **Cancel** (a cancelled clone's partial folder is removed). Then the folder opens as a project and the window closes.

**Removed:** the `gh` binary dependency (detection, `gh auth login` hints, `scripts/fake-gh`). Nothing in the code runs `gh`.

**Fixed on the way:**
- The Git panel now looks for repositories again when it has none, without looping, so it notices a fresh `git init`.
- The GitHub tab re-checks when it does not know the GitHub repository yet, for example right after a remote is added.

**Tests:**
- Remote URL → owner/repo, and pasted slugs.
- Link-header pagination: follows `next` and stops at the limit.
- Error mapping: 401, 403 rate limit vs. no permission, 429, 404, 422 with `errors[]`.
- Request headers.
- JSON fixtures for every parsed type (GraphQL PR list/detail and errors, check runs, statuses, runs, jobs, repos, pulls).
- A run list resolved through a real repository's `origin`.
- The device flow (request body encoding, every poll answer).
- Token cleaning and storage (memory store).
- The askpass script answers only github.com.
- Publish prechecks: not a repo, no commits, existing origin, nested folder.
- Names and clone targets.
- `clone_repo`, and a cancelled clone.
- The token never appears in a command line or debug output.

**Verified under Xvfb** against a fake GitHub API: a Python server on localhost (debug builds read `ANVEG_GITHUB_API`) plus `url.<dir>.insteadOf https://github.com/` in the test HOME, so pushes and clones ran for real against local bare repositories, with `gh` removed from `PATH`:
- signed-out panels;
- "Sign in with GitHub" without a client ID (explained);
- token sign-in ("Signed in as tester");
- Publish of a plain folder:
  - the taken name (clear 422 message, folder untouched);
  - the first-commit question;
  - published, with `origin` set and `main` tracking `origin/main`;
- the GitHub tab then listing pull request #7 (✓ checks, "Review required") and a failed CI run through the API;
- Open from GitHub from the welcome window: the list, the filter, selection, and a clone opened as a project (the folder picker is answered by the debug-only `ANVEG_PICK_FOLDER` under Xvfb).

**Not verified here:**
- The device flow against github.com (needs the OAuth App's client ID).
- The macOS Keychain. On Linux the development backend keeps the token only for the login session, so the Xvfb runs had to sign in after each restart.
- The native folder picker.

**Manual checks (Mac)**
- [ ] Settings ▸ GitHub: enter the OAuth App client ID; GitHub tab ▸ Sign in with GitHub; approve in the browser; "Signed in as …". Quit and relaunch: still signed in.
- [ ] Sign Out, then paste a token: signed in again.
- [ ] GitHub tab: pull requests (checks icons, review state), CI runs, a PR's details, checks and diff, Merge/Close/Ready/Checkout, a failed run's log, Re-run.
- [ ] Push/pull an https github.com remote without any other credential helper: no prompt.
- [ ] File ▸ Publish to GitHub… on a folder that is not a repository: asks about the first commit, then the repository appears on GitHub with the code.
- [ ] File ▸ Open from GitHub…: pick a private repository, choose a folder, watch the progress, Cancel once, then clone and open.
- [ ] `which gh` absent: everything above still works.

## GitHub log (owner's request, 2026-11-26)

**Done.** A log of everything the app does with GitHub, for when something goes wrong.
- **Where:** a pane at the bottom of the GitHub tab, the Publish to GitHub tab and the Open from GitHub window (collapsed there). It is one log for the whole app, so a clone started from the welcome window is still in the project window's log.
- **Controls:** the header collapses the pane. Collapsed, it shows the newest line, in red when it is a failure. It also has **Copy** (the whole log) and **Clear**.
- **Selecting and copying:** the text is a read-only editor, so you can select with the mouse, use ⌘A / ⌘C, and search with ⌘F. While it has focus, new lines wait until focus leaves, so a selection never jumps. Otherwise it follows the newest line. Updates are batched every 120 ms.
- **Memory only** (`anveg_core::github_log`): the newest 2,000 lines, gone on quit. The GitHub tab's once-a-minute refresh adds about 6 lines, so that is a few hours of history.
- **What is logged:**
  - **Operations:** `▶` when one starts, then `✓` with how long it took, or `✗` with the reason. They are: checking the account, listing organizations and repositories, reading a repository, listing pull requests, reading one (details, checks, diff), merge, close, ready, checkout, open a pull request, list CI runs, read a run, download failed logs, re-run, create a repository, publish and clone.
  - **Requests inside them** (indented): method, path, status and time, or "no answer" with the network error. These come from `Api::request`, so every call is covered, including ones added later.
  - **git steps inside Publish and PR checkout:** `git init`, the first commit, `git remote add`, `git push`, `git fetch` and `git switch`, each with ok or git's error.
  - **Sign-in:** saved sign-in found or not; the token checked; signed in as whom; keychain save and read failures; device-flow code requested, browser opened, approved, slow-down, denied or expired; cancelled; signed out; and "GitHub answered 401" when a saved sign-in stops working.
- **Never logged:** the token and request bodies (descriptions, PR text). Paths and URLs carry no secrets. A test checks both.

**Tests:** operations and details, with watchers notified for each line; the 2,000-line cap; an API create that fails with 422 (the operation, its request, the failure, and neither the token nor the body); a request with no answer.

**Verified under Xvfb** against the fake GitHub API:
- **Sign-in:** a wrong token (✗ 401, "Not signed in…"), then the right one. Signed in as tester. The Linux test box has no keyring, and the keychain save failure showed in the log, which is the kind of problem the log is for.
- **GitHub tab:** repository, pull requests and CI runs, each with its request. Refresh added new lines and scrolled to them.
- **Selecting and copying:** dragging over lines selected them, and Ctrl+C copied exactly those lines. With the selection kept, a refresh did not move it; clicking elsewhere showed the new lines. Copy put the whole log on the clipboard, without the token.
- **Failures:** opening a PR the fake server doesn't know showed ✗ lines with GitHub's 404 explanation. Collapsed, the pane showed that failure in red.
- **Publish of a plain folder:** create (201), `git init`, the first commit, `git remote add`, `git push`, then ✓ Publishing (96 ms). The same lines were in the sidebar's log and the Publish tab's.
- **Open from GitHub:** a missing repository (✗ with git's whole message), then a clone of repo2. Both were in the cloned project's GitHub log.

**Not verified here:** the device-flow lines against github.com, and the macOS Keychain.

**Manual checks (Mac)**
- [ ] GitHub tab: the log pane at the bottom fills with lines as the tab loads; Refresh adds more.
- [ ] Select a few lines with the mouse, ⌘C, paste elsewhere: exactly those lines. ⌘A ⌘C copies everything; the Copy button does too.
- [ ] Keep a selection while the tab refreshes: it doesn't move; click elsewhere and the new lines appear.
- [ ] Collapse the pane, cause a failure (e.g. turn Wi-Fi off and Refresh): the header shows the ✗ line in red.
- [ ] Clear empties it. Quit and relaunch: the log starts empty.
- [ ] Sign out and sign in with GitHub (device flow): each step is in the log, and the token is not.
- [ ] Publish a folder, and clone with Open from GitHub: each step is logged (the Open window's log starts collapsed).

## Autosave and the image viewer (owner's request, 2026-11-26)

**Done: autosave** (Settings ▸ Editor ▸ **Save automatically**, on by default; settings files written before this get it on too)
- **When it saves:**
  - 1 second after typing stops;
  - when the editor loses focus (another tab, the terminal, the sidebar);
  - when the window loses focus (another window or app);
  - when the tab or window closes (no "Save changes?" question);
  - on quit, including Dock ▸ Quit and logout. GPUI waits for these writes before the process ends.
- **When it doesn't** (closing still asks, as before):
  - a file changed on disk while edited here (the banner's Reload / Keep Mine / Compare decides);
  - a file deleted on disk (it isn't silently recreated);
  - read-only files.
- **Format on save** runs only on ⌘S, so text never reformats under the cursor.
- **Typing during a save:** the buffer stays dirty and saves again a second later. Before, finishing a save always marked the buffer clean.
- **Fixed on the way:** "Save" then close (and Save All on quit) could lose the write, because closing dropped the editor before the write ran. The disk write now runs on its own and finishes even if the tab or window goes away.
- **Unchanged:** the split diff's editable side keeps its own 0.6 s save.

**Done: image viewer** (`image_view.rs`, `anveg_core::images`)
- **Formats:** PNG, JPEG, GIF (animated), SVG, WebP, BMP, ICO, TIFF and Netpbm open as pictures instead of text. These are the ones GPUI decodes; AVIF and HEIC aren't, so they open as binary files.
- **Toolbar:**
  - **Fit** (the default) shrinks large images to the tab and never enlarges small ones.
  - **100%**, **−** and **+** step through 10%–800%. Larger than the tab, the image scrolls, centred when smaller (auto margins, so no part is ever out of reach).
  - **Light/Dark** backdrop, to see transparent parts.
- **Info bar:** format, pixel size (the file header; SVG `width`/`height` or `viewBox`) and file size.
- **Reloads** when the file changes on disk. The bytes are read into memory each time, so the image cache never shows a stale picture.
- **SVG: Image / Source.** Source is the normal editor (highlighted like HTML, with autosave), and the picture follows each save. Unsaved-change checks, Save, Save All and closing all include that editor.
- **Other cases:**
  - files over 64 MB are not decoded (the viewer says so);
  - a file that isn't really an image says "This PNG could not be decoded."
- SVG, XML, XHTML and plist files are now highlighted as HTML in the editor.
- New dependency: `imagesize =0.14.0` (MIT, already in the tree through `usvg`).

**Tests:** extensions → kinds, SVG sizes (attributes, units, `viewBox`, and `stroke-width` not taken as `width`), PNG header size, byte sizes in words, the autosave default, and old settings files.

**Verified under Xvfb:**
- **Images:** a transparent PNG; a 3000 × 2000 PNG at Fit and at 100% (scrolls, padding on every side); a JPEG zoomed out to 75%; WebP; ICO; an animated GIF (frames sampled alternating); a broken `.png`; the Dark backdrop.
- **SVG:** rendered; Source; a colour edit autosaved in about a second and the picture turned red.
- **Autosave on:**
  - typing then waiting: saved;
  - typing then closing the tab within 0.15 s: saved and closed with no question;
  - typing then quitting at once: saved.
- **Autosave off:** nothing saved after 2.5 s or on focus loss, and closing asked "Save changes to README.md?".

**Manual checks (Mac)**
- [ ] Type in a file and stop: the tab's dot disappears after about a second, and `git status` shows the change.
- [ ] Type, then at once ⌘-Tab to another app, switch tabs, or close the tab with ⌘W: saved each time, no question.
- [ ] Type, then ⌘Q at once: saved.
- [ ] Settings ▸ Editor ▸ Save automatically off: nothing saves until ⌘S, and closing asks.
- [ ] Change a file outside the app while editing it here: the banner appears and autosave doesn't overwrite it.
- [ ] Open a PNG, JPEG, GIF (animated), SVG, WebP and ICO from the Files tab: shown, with the right size in the info bar. Fit, 100%, −, + and Light/Dark work, and a big image scrolls with a trackpad in both directions.
- [ ] SVG ▸ Source: edit, stop typing, then Image: the picture shows the change.
- [ ] Replace an open image on disk (e.g. re-export it): the viewer updates.

## Fix: the Dock menu lists each open project once (owner's report, 2026-11-26)

**Problem.** Right-clicking the Dock icon showed one open project's name twice instead of every open project, and clicking an entry could bring up a different project.

**Cause.** That list is macOS's own window list, which AppKit keeps through its Window menu. The app rebuilds its whole menu bar whenever projects change (including every time a project opens, for Open Recent), and each rebuild hands macOS a new window-list menu (`setWindowsMenu`). GPUI also re-registers every window with `changeWindowsItem` each time a title is set. AppKit's bookkeeping then went wrong. Other apps that rebuild their menu bar have hit the same symptom.

**Fix.** The app no longer relies on that list:
- **Out of the automatic list:** project windows are left out of macOS's window list (`excludedFromWindowsMenu`, plus `removeWindowsItem` after each title change and each menu rebuild). Other windows (Welcome, Settings, Open from GitHub) stay in it.
- **Dock menu:** the app sets its own Dock menu: one item per open project window, in window order, each bringing up that window, then Open Project… and Open from GitHub….
- **Window menu:** it lists the same projects under Minimize and Zoom.
- **Same-name projects:** two open projects with the same name are told apart by folder ("app — ~/work/one/app").
- **Always current:** both menus are rebuilt when a window opens or closes and when projects change, from the app's own record of open windows, so they can't drift. GPUI's action table only grows, so Dock items rebuilt after the menu bar keep pointing at the right actions.

**Tests:** labels for open projects, including two with the same name.

**Verified here:**
- The macOS build type-checks, including the new AppKit calls (`scripts/check-macos.sh`).
- Under Xvfb, two project windows opened, and closing one rebuilt the menus without errors.
- The Dock itself can only be checked on a Mac.

**Manual checks (Mac)**
- [ ] Open three projects. Right-click the Dock icon: each project once, by name, above Open Project….
- [ ] Click each Dock entry: that project's window comes forward (also in full screen, with the windows as tabs).
- [ ] Close one project, right-click the Dock again: it's gone from the list. Open it again: it's back.
- [ ] Window menu: the same projects under Minimize and Zoom, and choosing one brings it forward.
- [ ] Two projects with the same folder name: shown with their folders.

## Fix: the selected tab or option is marked again (owner's report, 2026-11-27)

**Problem.** The Git tab looked like it was on Changes while it showed the Stash view, so the Untracked list (where new files are staged) seemed to be missing. Nothing marked which view was selected. Only the hover highlight showed, so whatever the pointer was over looked selected.

**Cause.** In gpui-cn 0.9, `Button::toggled` only tells assistive technology that the button is on. The pressed look comes from `Selectable::selected`, which the app never called. So none of the app's choice buttons marked their selection, for example:
- the sidebar tabs and the Claude/Terminal tabs;
- the Git views and repository picker, and the PR filters and the PR's Overview/Files;
- the image viewer's Image/Source, Fit and 100%;
- Publish's owner choice;
- Settings' Pull mode and finish-sound choices;
- the editor's Wrap toggle, and the notes tabs and notes toggle.

**Fix.** Each of the 19 `.toggled(x)` now also has `.selected(x)`.

**Verified under Xvfb (dark theme):** the Git, Changes and Claude tabs were marked with the pointer away. After switching to Stash, Stash was marked and Changes wasn't. The Changes view lists Untracked files with their + (Stage) buttons and Stage All.

**Manual checks (Mac)**
- [ ] The sidebar tab, Git view, PR filter and Settings choices each show which one is selected, with the pointer elsewhere.
- [ ] Git ▸ Changes: new files are under Untracked; + stages one, Stage All stages all.

## Adding new files to git: Add to Git, and ignored files shown (owner's request, 2026-11-27)

**Problem.** In a repository where git listed nothing, the Git tab said only "No changes.", with no way to tell why new files weren't there and no way to add them. The likely cause is `.gitignore` (or a global excludes file): git never lists ignored files as new, and the app had no way to show or add them.

**Done: Git tab ▸ Changes**
- **When nothing changed,** it now says "Git sees nothing new or modified in <repository folder>. New files appear here under Untracked; files that .gitignore ignores never do (see below)." Seeing the folder also shows whether the app is looking at the repository you expect.
- **Ignored by .gitignore ▸ Show** lists the untracked files and folders git ignores (`git status --ignored`, folders collapsed, up to 300), with a count. It is hidden by default, so its extra `git status` runs only on request.
  - Each entry has **+ Add Anyway** (`git add -f`). A folder asks first, since a folder like build/ or node_modules/ can hold thousands of files.
  - Clicking a file opens it.
  - The list refreshes after every change and when you switch repository.
- **Fixed on the way:** the + / − / ↶ buttons on a file's row also opened its diff, because the click went through to the row. They now only do their own job.

**Done: Files tab ▸ right-click ▸ Add to Git** (files and folders inside a repository, including the project's root folder)
- **A file or folder git doesn't ignore** is staged: `git add -v`, so the toast can say "Added 3 files to git (staged). Commit in the Git tab.", or "Nothing to add: src has no new or changed files."
- **An ignored one** asks first, naming the rule: "Secrets.swift is ignored by git. It matches “Secrets.swift” (line 2 of .gitignore), so git never lists it as a new file. Add it anyway (git add -f)?" A folder adds "Everything in the folder is added."
- Git runs off the UI thread, and the Git tab and file colours refresh afterwards.

**Core:** `Git::add_counted`, `stage_force`, `ignore_rule` (`git check-ignore -v`), `ignored`, `parse_ignored`.

**Tests:** in a real repository with build/ and *.log ignored:
- new files are listed as untracked, and the ignored ones aren't;
- the ignored list and its limit;
- which rule ignores a path, and that a normal new file has none;
- adding a folder counts its files, and adding again counts none;
- `git add` refuses an ignored path, and `git add -f` stages it.

**Verified under Xvfb (dark theme)**, in a repository with `.gitignore` = build/, Secrets.swift:
- **Git tab:**
  - Show listed Secrets.swift and build/;
  - + staged Secrets.swift without opening anything;
  - + on an Untracked file staged it without opening its diff.
- **With only ignored files present:** "No changes." with the explanation and the repository folder.
- **Files tab:**
  - Add to Git on Secrets.swift (Show Ignored Files on) asked with the rule, then staged it, with a toast;
  - Add to Git on src/ with one new file: "Added 1 file to git (staged)".

**Manual checks (Mac)**
- [ ] In TinyTimer: Git ▸ Changes ▸ Ignored by .gitignore ▸ Show. Are your new files there? If so, + adds them. If they shouldn't be ignored, remove the rule from .gitignore and they appear under Untracked.
- [ ] Files tab: right-click a new file ▸ Add to Git, then Git tab: it is under Staged; commit.
- [ ] Right-click a folder with new files ▸ Add to Git: the toast counts them.

## Git: Initialize, and folders that are repositories of their own (owner's request, 2026-11-27)

**Problems.**
- **A project folder that was never `git init`ed:** the Git tab said only "None of this project's folders is in a git repository." The only way out was Publish to GitHub, which also creates a GitHub repository.
- **A folder with its own `.git` inside the project's repository** (someone ran `git init` in it, or cloned into it): git lists it as one entry, `Inner/`, never its files. Staging it failed ("does not have a commit checked out") or, if it had commits, quietly recorded only a link to it, so clones of the project get an empty folder. **Stage All and Commit** (and Publish's first commit) ran `git add -A`, which did the same. The app also didn't know the inner folder was a repository, so it couldn't be committed to from the Git tab.

**Done: Initialize**
- With no repository, the Git tab says "This project isn't a git repository yet." and offers two buttons:
  - **Initialize and Commit All Files:** `git init` in the main folder, then a first commit of everything .gitignore doesn't ignore;
  - **Initialize Only.**
- It's local only, and the text says so and points to Publish to GitHub.
- A failed first commit (no user.name or user.email) says the repository was still created.

**Done: inner repositories**
- **Discovered:** inside each project repository, untracked folders with their own `.git`, plus links already recorded (submodules, embedded repositories), up to three levels deep (`find_repos_with_inner`). They appear in the Git tab's repository picker, so they can be committed to. One created later (git init in a folder, a clone) is noticed at the next status refresh.
- **Their row in the parent's Untracked list:** "R Inner/ — separate git repository", with **Open** (switch the panel to it) and **Include…**, instead of Stage and Discard (which would have moved the whole repository to the Trash).
- **Include…** (and Files ▸ Add to Git ▸ Include) asks first. It forgets a recorded link (`git rm --cached -f`, index only), moves `Inner/.git` to the Trash (its own history can be put back), then the files show as new in the parent.
- **Stage All, Stage All and Commit, and Publish's and Initialize's first commits** leave inner repositories out: `git add -A -- . ':(exclude)Inner'`. No error, and no silent link.
- **Files ▸ right-click a folder that is an inner repository ▸ Add to Git** asks which you mean:
  - **Add to Its Own Repository**;
  - **Include in <outer>**: the inner `.git` goes to the Trash, then the files are added to the outer repository, with a toast counting them.
  
  A file inside an inner repository is added to the inner one, its own repository.

**Tests:** in a real repository with a plain new folder, an inner repository without commits and one with a commit:
- `Status::inner_repos`, and `find_repos_with_inner` finds both;
- `stage_all` stages only the plain folder's file;
- a link recorded by a plain `git add` is still found;
- absorbing both makes their files untracked in the outer repository, and absorbing a plain folder is refused.

**Verified under Xvfb (dark theme):**
- The picker listed newproj and Inner. Open showed Inner's own branch and file.
- Stage All in newproj staged Plain/ and src/ and left Inner/.
- Include… asked, then moved Inner/.git to the Trash (its .trashinfo holds the original path), and Inner.swift appeared under Untracked. The picker dropped Inner.
- A never-initialized project: the new screen; Initialize and Commit All Files made "Initial commit" with Sources/main.swift, and the tab switched to the normal view.
- Files ▸ Add to Git on Lib/ (its own repository with a commit) asked with the three buttons. Include in newproj trashed Lib/.git and staged Lib/Lib.swift: "Added 1 file to git".

**Manual checks (Mac)**
- [ ] Open a folder that isn't a repository: Git tab ▸ Initialize and Commit All Files. `git log` shows the first commit, and nothing is created on GitHub.
- [ ] In a project repository, `git init` a subfolder that has a file. Within a few seconds the Git tab lists "Sub/ separate git repository" and the picker shows Sub.
- [ ] Stage All and Commit: Sub/ stays out (no error).
- [ ] Include… on it: Sub/.git is in the Finder Trash, and Sub's files are under Untracked. Stage and commit them.
- [ ] Files ▸ right-click such a folder ▸ Add to Git: the three-button question. Try both choices.

## One window with project tabs (owner's request, 2026-11-27)

The owner found the installed app running three windows, each in its own full-screen space, while it should be one window with the open projects switchable by tabs. Asked for the app to draw its own project tabs, with the option of several windows (to group projects) and moving projects between them.

**Cause of the three windows:** each project was its own macOS window, grouped by macOS's window tabs only in full screen. At launch the app reopened the first full-screen window and waited for it to be full screen before adding the others as its tabs, but it checked `NSWindowStyleMaskFullScreen`, which is set when the full-screen animation *starts*. The others were added mid-animation, and each ended in a full-screen space of its own.

**Done**
- **App windows** (`app_window.rs`): each holds project tabs; one window unless you make more. A project opened from anywhere (⌘O, Open Recent, the welcome window, the Dock, a notification) becomes a tab of the app window in front (or the one last in front). macOS's window tabs are off for these windows (`setTabbingMode: Disallowed`; GPUI turns automatic tabbing off when no tabbing identifier is given), so a window can't split.
- **The tabs row** (`window_tabs.rs`) is at the top of every app window: the project's name, the folder in its tooltip, the amber dot when a session needs input, × to close the project, and + to open one. Windowed, the row is the title bar: macOS's window buttons sit at its left and dragging it moves the window. In full screen it starts with the drawn window buttons, as before. The window's name shows at the left when it has one, or when there are several windows.
- **Moving:** right-click a tab ▸ Move to New Window, Move to Window ▸ <window>; or the Window menu: Move Project to New Window, Move Project to Window ▸, Merge All Windows. A project's views can't move: GPUI views belong to the window they were made in (the terminal's focus listeners, for one). So a moved project opens again in the other window from its saved state. Its running sessions restart there with `--resume` once their old processes have exited (up to 3 s), and continue their conversations. When something would be interrupted (running sessions, a command in a shell tab), the move asks first and names it. Unsaved files that autosave does not cover block the move with a message. Pending autosaves finish first.
- **Names:** a window is named after its projects ("aiaiai, fairturn +1"), or what you give it (Window ▸ Rename Window…, or the tab's menu; empty goes back to the projects' names). The name is the window title (Mission Control, ⌘`), and is used in the Move to Window menus; a named window's projects show next to its name there.
- **Shortcuts:** ⌘W closes the shown project (asking as before), ⌥⌘W closes the window (asking for each project in turn), ⌥⌘→ / ⌥⌘← show the next / previous project. File ▸ Close Project and Close Window; Window ▸ Show Next / Previous Project.
- **Hidden tabs:** a project that is not the shown tab keeps its sessions running but its terminals hidden (no drawing), runs no panel refreshes, and counts as "not looking" for notifications, the finish chime and idle shutdown. Switching away autosaves its editors, as switching windows does.
- **Menus:** the Window and Dock menus list the open projects grouped by window (separators between windows); choosing one shows its tab.
- **state.json:** `app_windows` (each window's name, frame, project ids in tab order, shown tab) next to the per-project `windows` entries. A file from before this (no `app_windows`) reopens as **one window with all its projects**, at the first project's frame. Projects without a saved state, or no longer in the list, are skipped (`AppState::app_windows_to_restore`, with tests).
- Removed: the launch-time wait for full screen and the macOS tab grouping (`platform::tabbing_mode`).

**Verified on the Mac** (sandbox `ANVEG_HOME`, three projects, an old `state.json` with three windows): it opened one window titled "alpha, beta +1 (Dev)" with the tabs alpha, beta, gamma, the window buttons at the row's left, and the first project shown. The saved file then had one `app_windows` entry with the three projects. Relaunching with the second tab saved as shown opened beta. `cargo clippy` is clean and the tests pass, except `git::tests::hunk_staging_with_crlf_and_no_trailing_newline`, which already failed before this change.

**Not verified:** the clicks (switching tabs, ×, the tab menu, moving, merging, renaming), full screen, and closing with running sessions. They need someone at the Mac.

**Manual checks (Mac)**
- [ ] Relaunch the installed app with the old three windows: one window, three tabs.
- [ ] Click tabs; ⌥⌘→ / ⌥⌘←. The sidebar, terminals and Files/Git panels follow the shown project.
- [ ] Open a project (⌘O, or + in the row) while a window is in front: it becomes a tab of that window.
- [ ] Right-click a tab ▸ Move to New Window, with a running session: the question names it; after Move the project opens in a new window and the session resumes there.
- [ ] Move to Window ▸ the first window, and Window ▸ Merge All Windows: back to one window.
- [ ] Rename Window…: the title and the Move to Window menus use the name; clearing it goes back to the projects' names.
- [ ] ⌘W with a running session asks, then closes that tab only. ⌥⌘W with two projects that have running sessions asks for each in turn.
- [ ] Full screen: the row starts with the window buttons; Exit Full Screen works; the title bar does not slide down.
- [ ] Quit and relaunch: the same windows, names, tab order and shown tabs.

**Follow-up (2026-11-27): full screen forgotten, tabs not shown.** The owner moved a project into another window and saw the receiving window with only one tab, and a full-screen window came back windowed.
- **Full screen at launch was flaky.** The windows opened with `WindowBounds::Fullscreen`, and GPUI asks for full screen as a window opens. With several windows opening while the app activates, macOS sometimes ignored it: 2 of 4 sandbox launches with a normal and a full-screen window. The app then saved the window as not full screen. Now windows open at their frames, and the saved full-screen ones are put in full screen one at a time once launch is done (`windows::enter_full_screen`). Each is brought forward and asked, checked after the animation, and asked again up to three times. Until then the window is still saved as full screen (`AppWindow::restore_fullscreen`). A window moved to a new window from a full-screen one goes the same way.
- **Tabs covered.** On macOS 15.3+ GPUI makes the title bar opaque when a window starts to enter full screen, and transparent again only when it leaves. A window whose attempt failed kept an opaque title bar over the tabs row, which then looked empty (captured in the sandbox). The app now makes it transparent again, and shows the title bar again, on `NSWindowDidFailToEnterFullScreenNotification` (and as a window leaves full screen).
- After a move, the receiving window is brought forward once the source window is done (it was asked before the tab left the source).
- Debug builds: `ANVEG_FULLSCREEN_ROW=1` draws the full-screen tabs row in a normal window.

**Verified (sandbox):** a normal window plus a full-screen one, three launches: the full-screen one came back full screen each time, and was saved so. Two full-screen windows plus a normal one, two launches: both full screen each time. Moving a project into a full-screen window (with a temporary hook, removed): the window kept full screen and had both projects.

**Not verified:** whether macOS switches to the receiving window's full-screen space after a move made from a real click (with no click, the sandbox test stayed where it was).

**Follow-up (2026-11-27): tab look, Open Recent.**
- Inactive project tabs are outlined and lightly filled, so they read as tabs; the shown one keeps the content's background and the blue top edge. Checked in dark and light mode (sandbox captures).
- **Open Recent opened a new window.** It is a global action, which runs while GPUI is still handling the menu event in the window it came from; that window can't be updated then, so adding the tab failed and the app opened a new window. The Window menu's project items (the same action) could open a second copy of a project the same way. The action now runs deferred, as Quit does, and a fallback to a new window is logged as a warning.

**Manual check (Mac)**
- [ ] File ▸ Open Recent ▸ a project that isn't open: it becomes a tab of the window in front. Window ▸ an open project shows its tab.


**Follow-up (2026-11-27): inactive tabs too faint in dark mode.** The owner could barely tell the inactive tabs from the window's name at the left of the same row: both used the muted grey, and the name was semibold.
- Inactive tabs: filled and outlined with a tint of the text color (lighter on dark themes, darker on light ones), and their names in near-full text color. Hover brightens them.
- The shown tab: the content's background, the blue edge, and medium weight.
- The window's name: smaller, regular weight, dimmer, and set off from the tabs by a short divider, so it no longer looks like one more tab.

**Verified (sandbox):** a window with two projects plus a second window (so the name shows), in dark and light themes: the inactive tab reads as a tab and stands apart from the name.

**Manual check (Mac)**
- [ ] Dark mode, two projects in a window and a second window open: the inactive tab is easy to see and doesn't blend with the window's name; hovering it brightens it. Same in light mode.

**Follow-up (2026-11-27): "open somewhere else" says where.** The owner got "This session is open somewhere else" with no way to tell where. The dialog now shows:
- **What the process runs in.** The app walks up the process's parents (`procinfo::host_of`, with `sysinfo`), skipping shells and runtimes (zsh, bash, node, …):
  - a macOS app: the outermost `Name.app` in a parent's path, such as Terminal, iTerm or Visual Studio Code;
  - another program, such as tmux or sshd;
  - this app, as a process left over from earlier, or another project tab of this app (then **Show It** goes there);
  - nothing ("no app or window around it": started in the background, or its window was closed and it kept running).
- **Details:** folder, status (Working / Waiting for input, and whether it is a background agent), when it started, and the process ID. `startedAt` from `claude agents --json` is now read.
- **Stop It and Open Here:** sends SIGTERM to that process (as closing its terminal would), waits up to 5 s, then resumes the session here. If the process doesn't stop, the dialog says so. While the process is working, a red line warns that stopping interrupts it.
- **A process that has ended no longer blocks.** `claude agents` can still list it, and a zombie (ended, not yet collected by its parent) counts as ended. Then the session opens without the dialog.

**Verified (sandbox):** a stand-in process under python3, reported by the fake `claude agents`. The dialog named python3, with the folder, "Working", "2 h ago" and the PID. Stop It and Open Here ended the process and resumed the session. With the ended process still listed, the session opened directly. Core tests cover app names from paths, a child of this process being reported as this app, stopping it, and an ended process.

**Manual checks (Mac)**
- [ ] `claude --resume <id>` in Terminal.app, then click that session in Anveg Code: the dialog says "running it in Terminal", with the folder and status.
- [ ] Same from iTerm and from VS Code's terminal: their names show.
- [ ] Stop It and Open Here: the Terminal's claude exits and the session opens in the app.
- [ ] When the dialog appears with no obvious place, note what it says it runs in (and tell Claude if it says "this app").

**Follow-up (2026-11-27): Files tab ▸ Add to Git only when there is something to add; git colours.** The owner saw Add to Git on files already in git, and asked for files not in git in red and ignored ones in orange.
- **The menu item follows the file's state** (`Status::addable`, through `GitStore::addable`):
  - a new file, an ignored one, or a folder with new files in it: **Add to Git**;
  - a tracked file (or a folder) with edits not staged: **Stage Changes** (the same `git add`);
  - tracked and unchanged, or all of it staged already: nothing;
  - while the repository's status is still loading, Add to Git is offered, as before.
- **Colours** (`change_color`, shared with the Git tab so a file looks the same in both):
  - not in git: red;
  - ignored: orange (shown with the eye button; also the Git tab's Ignored list);
  - edited: blue (was orange, which now means ignored);
  - added: green;
  - renamed: teal;
  - deleted: grey;
  - conflicted: purple.
- **Folders** take the colour of the most pressing change inside them (`Status::folder_change`): conflicts, then edits, then new files, then additions. A folder of new files is red.

**Verified (sandbox):** a repository with an edited file, new files, a folder of new images and an ignored `target/`.
- Colours: `img/` and the new files red; `src/` blue; `lib.rs` blue with M; `target/` orange once ignored files were shown.
- Right-click menus: README.md (tracked, unchanged) had no Add to Git; `untracked.txt` had Add to Git; `lib.rs` had Stage Changes; `target/` had Add to Git.
- The Git tab showed the same colours.
- Core test `what_add_would_do`.

**Manual check (Mac)**
- [ ] Files tab: right-click a committed, unchanged file: no Add to Git. Right-click a new file: Add to Git; after it, it turns green and the item is gone.
- [ ] Show ignored files (eye button): they're orange; new files red; edited files blue, in both themes.

**Follow-up (2026-11-27): a Git log, and both logs in a full-width panel at the bottom.** The owner wanted to see what the app does during git operations, as the GitHub log shows for GitHub. The GitHub log's pane at the bottom of the GitHub tab was too small to read.
- **Git log.** Every git command that changes a repository or reaches a remote is recorded:
  - which commands: `Git::write` commands (stage, unstage, commit, push, pull, fetch, branches, stashes, discard, …) and clone;
  - reads (status, diffs, history) are not recorded;
  - how: `Cmd::logged` attaches the log, and `process::run_with` records each command;
  - what a line shows: "▶ repo: git push --progress"; then up to 12 lines of what git printed, with progress redrawn to its final state; then "✓ … (ms)" or "✗ …: git's message".
  - Git's own `-c` settings are left out. Long arguments are shortened, and passwords in URLs show as `***`.
- **Renames:** `github_log::GitHubLog` became `op_log::OpLog` (one type for both logs). `github_log_view` became `op_log_view` (`OpLogView`), which can be a panel tab or stand on its own with its own header (Open from GitHub keeps that).
- **Logs panel** (`logs_panel`):
  - **Placement:** along the bottom of each project, under the sidebar and the main area.
  - **Closed:** a thin bar with Git and GitHub tabs and the newest line of the log that changed last (red when it's a failure). A tab whose newest line is a failure has a red dot.
  - **Open:** click a tab, or View ▸ Logs (⌥⌘L). It shows that log full width, with Copy and Clear. Drag its top edge to resize it.
  - **Saved:** open, tab and height are saved per project (`logs_open`, `logs_tab`, `logs_height`).
  - **Removed:** the small log panes in the GitHub tab and in Publish.

**Verified (sandbox):**
- Stage, fetch, push, unstage: each logged with its time; push showed "Everything up-to-date".
- A pull with the remote moved away: ✗ in red with git's whole message, a red dot on the Git tab, and the closed bar showed the failure in red.
- Dragging the top edge resized the panel, and the height, tab and open state were saved.
- The GitHub tab showed the sign-in line. The GitHub sidebar no longer has its own log.
- Core tests: `logged_commands` (label, progress reduced, URL password hidden, failure message, unlogged commands not recorded) and `hides_url_passwords`.

**Manual checks (Mac)**
- [ ] Commit, push and pull a real repository: each shows in the Git log with git's output. ⌥⌘L opens and closes the panel.
- [ ] Push with a wrong remote or no network: the Git tab gets a red dot and the bar shows the error in red.
- [ ] Resize the panel, quit and relaunch: same height, tab and open state.
- [ ] GitHub operations (sign in, pull requests, Publish) appear in the GitHub tab.

**Follow-up (2026-11-27): one commit message field, remembered.** The owner asked for a single field, as other git tools have, and for the app to remember commit messages.
- **One field.** The Git tab's Summary and Description became one multi-line field (it grows from 3 to 12 lines).
  - The first line is the summary; the warning past 72 characters is about that line only.
  - The message is committed as typed, with trailing blank space trimmed.
  - Enter starts a new line, and ⌘↩ commits.
  - The commit button is on its own full-width line, so it fits a narrow sidebar.
  - ⌘↩ does what the button says: Stage All and Commit when nothing is staged but there are changes (before, it failed with nothing staged).
  - Amend with an empty field loads the last commit's whole message.
- **Remembered** (`anveg_core::commit_messages`, in `<support dir>/commit-messages.json`, never in the repository; per repository):
  - **The unfinished message:** saved as you type (after a short pause, off the UI thread, and on quit). It comes back after switching repositories, closing the project or restarting. A commit clears it.
  - **Recent:** the last 20 messages committed from the app, newest first, without duplicates. The **Recent** menu next to Amend lists their first lines; choosing one puts the whole message in the field.

**Verified (sandbox):**
- A two-line message was saved as the draft while typing, and was still there after restarting the app.
- Committing a staged file made a commit with that summary and body, cleared the field, and added the message to Recent.
- Recent listed its first line; choosing it filled the field with the whole message.
- Core test `drafts_and_recent_messages`.

**Manual checks (Mac)**
- [ ] Type a message, quit with ⌘Q right away, relaunch: the message is there.
- [ ] Two projects: each repository keeps its own unfinished message.
- [ ] ⌘↩ in the field commits; with nothing staged it stages all and commits.
- [ ] Recent ▸ a message, then Amend: the field holds the chosen message, not replaced.

**Follow-up (2026-11-27): checkboxes to choose the files of a commit.** The owner asked for a checkbox on each file to include it in a commit or leave it out, all checked by default.
- **Checkboxes.** Every row in Staged, Changes and Untracked has one, and each section header has one that checks or unchecks the whole section.
  - Conflicts have none: they are resolved first.
  - Inner repositories have none: they are never committed with the rest.
  - Clicking a checkbox doesn't open the file's diff.
- **The commit button** says what it does: "Commit 3 Files (⌘↩)", or with Amend, "Amend with 3 Files". It replaces Commit and Stage All and Commit. It is disabled when nothing is checked (Amend can still change just the message).
- **What Commit does** (`Git::commit_selected`):
  - Checked new and changed files are staged first (`git add -A` everywhere except unchecked rows and inner repositories).
  - Unchecked new and changed files are not staged.
  - Unchecked staged files are left out of the commit but stay staged. The commit is made from a copy of the index in which they are set back to HEAD (`GIT_INDEX_FILE`, as `git commit --only` does). Before the first commit, they are removed from the copy instead.
  - The copy is always deleted.
  - A file staged in part has two rows, Staged and Changes. Checking its Changes row includes the whole file.
- **Unchecked rows stay unchecked** after a commit, for the files still listed, as in GitHub Desktop: a file left out once usually stays out. Files that appear later start checked. The choice is kept while the app runs, not across restarts.

**Verified (sandbox):**
- Setup: a staged README, a changed `main.rs` and 11 new files. Everything started checked: "Commit 13 Files".
- I unchecked Untracked, re-checked `untracked.txt` and unchecked README: "Commit 2 Files".
- The commit held exactly `src/main.rs` and `untracked.txt`. README was still staged and the other new files untracked. No diff opened from the checkbox clicks.
- Core test `committing_checked_files_only`: kept-out staged file, unchecked changed file, checked new and staged files, and before the first commit; no temporary index left.

**Manual checks (Mac)**
- [ ] Uncheck a staged file and commit: it isn't in the commit and is still staged afterwards.
- [ ] Uncheck a section header: all its rows uncheck; check it again: all check.
- [ ] A pre-commit hook that fails: the commit fails with its output, and nothing is lost (the staged files are as before).

**Follow-up (2026-11-27): a bigger New Session button; sessions UX.** The owner asked for a bigger New Session button and for the UX and usability to be improved.
- **New Session** is now the first thing in the Sessions sidebar: a full-width primary button with its shortcut (⌘N). Beside it, a ⌄ menu offers New Session in Worktree… (⇧⌘N), and says when that needs a git repository. The small + by the project name is gone.
- **Start screen.** With nothing shown on the right (no session, terminal or file), the main area offers:
  - New Session;
  - Continue "<latest session>" (the most recently active one, which it resumes);
  - New Session in Worktree…, in a git repository;
  - the shortcuts worth knowing (⌘1–9, ⇧⌘[ ], ⇧⌘T, ⌘P, ⌥⌘N, ⌥⌘L).
- **Status in words.** A running session's row says Running, Working or Needs input before its time, in the status colour, so it no longer depends on the dot's colour alone.
- **Cleanup warning only when it matters.** The permanent "Claude Code deletes sessions older than…" line is gone. Instead:
  - the app reads the real `cleanupPeriodDays` (`claude_env::cleanup_period_days`, with the same precedence as the status line setting; 30 by default; only read, off the UI thread);
  - sessions within a week of deletion show "· deleted in N days" in amber (darker on light themes);
  - a note at the bottom says how many will soon go, and that opening one keeps it.

**Verified (sandbox):** dark and light themes, with `cleanupPeriodDays` 10 in the test home.
- The big New Session button and its menu.
- The start screen with Continue "do the thing".
- "· deleted in 7 days" on the 3-day-old sessions, and the note "5 sessions will soon be deleted".
- "Running ·" on a resumed session.
- Core test `cleanup_period`.

**Manual checks (Mac)**
- [ ] The New Session button and ⌄ menu in both themes; New Session in Worktree… asks for the worktree name.
- [ ] Close every tab on the right: the start screen shows; Continue resumes the latest session.
- [ ] A session waiting for permission shows "Needs input" in amber in the list.

**Follow-up (2026-11-27): Commit and Push; Update Project.** The owner asked for two commit buttons (Commit, and Commit and Push), and for one "update the project" button instead of Fetch and Pull.
- **Two commit buttons**, side by side under the message:
  - **Commit N Files** (⌘↩);
  - **Commit and Push** (⇧⌘↩, also in the message field). It commits the checked files, then pushes. A branch with no upstream is published to origin, as Push does.
  - With Amend they read Amend and Amend and Push. The tooltip warns that an amended commit that was already pushed needs a force push, which the app doesn't do: the push then fails with git's explanation.
- **Update Project** replaces Fetch and Pull:
  - with an upstream, it runs `git pull` using the Settings choice, which is now called Update Project (fast-forward only, merge or rebase);
  - without an upstream, there is nothing to pull into, so it only fetches.
  - It shows "Updating…" while it runs, and then "Project updated: <what came in>".
- **Push** stays, with an arrow icon and a tooltip; it finishes with "Pushed: …".

**Verified (sandbox):**
- Commit and Push with a typed message: the commit was made and pushed; the remote branch and the log showed it, and the branch was no longer ahead.
- A teammate's commit pushed from another clone, then Update Project: `git pull --ff-only` brought it in, and the toast said "Project updated: feature-x updated with 1 commit".

**Manual checks (Mac)**
- [ ] ⇧⌘↩ in the message field commits and pushes.
- [ ] Update Project on a branch with no upstream only fetches; on one with an upstream that has diverged (fast-forward only), it fails with a clear explanation.

**Follow-up (2026-11-27): Files tab: folders and files look different; a better tree.** The owner said folders and files looked the same in Files, and asked for the UI to be improved.
- **Folders** have a filled folder icon (open when expanded), in a soft blue a little darker on light themes, with a chevron icon before it. Their names are in medium weight. The two folder glyphs are drawn in `file_icons.rs` (simple shapes, not copied from anywhere).
- **Files** have an outline icon by type (`file_icons::file_icon`, Lucide icons bundled by `app_assets`), in the muted colour, under a blank chevron column: code, JSON, settings (TOML, YAML, dotfiles, Dockerfile, Makefile), lock files, text and Markdown, images, shell scripts, archives, spreadsheets, diffs, audio, video, fonts; anything else gets the plain file icon.
- **Indent guides**: a faint line runs down from each open folder's chevron, so the depth reads at a glance.
- **Right edge**: a file's change letter (U, M, A…) in a fixed column; a folder with changes inside gets a dot in the colour of its most pressing change.
- **Empty and unreadable folders** say so under them ("Empty", or "Can't read this folder: …" in red) instead of showing nothing.
- **Ignored**: everything inside an ignored folder is shown as ignored too (it was drawn as normal before).
- **Keyboard**: after clicking in the tree, ↑ ↓ move, → opens a folder (then goes into it), ← closes it (or goes up to its folder), ↩ opens a file or opens/closes a folder. The selection is dimmed while the tree doesn't have focus.
- **Toolbar**: Go to File… ⌘P (opens quick open), New File and New Folder (in the selected folder, the selected file's folder, or the main folder), Collapse All Folders, Show/Hide Ignored Files (shown pressed while on) and Refresh. A line separates it from the tree; projects with several roots get a line between roots.

**Verified (sandbox):** dark and light themes.
- Folder and file icons by type; the dot on `docs` and `docs/guides` (a new file inside), U on new files.
- `empty-dir` expanded shows "Empty".
- Show Ignored: `target` in orange with its open folder icon, and `target/out.bin` inside it orange too.
- The keys: click `docs`, then ↓ ↓ → ↓ → (expands `empty-dir`), ↓ ↓ ↓ ↓ landed on `build.sh`, skipping the "Empty" line.
- Unit test `icons_by_file_type`.

**Manual checks (Mac)**
- [ ] The tree in both themes on a Retina screen: icons crisp, folder blue readable, indent guides faint but visible.
- [ ] The arrow keys and ↩ in the tree; typing in the editor afterwards doesn't move the tree.
- [ ] New File and New Folder from the toolbar with a file selected create it in that file's folder.

**Follow-up (2026-11-27): Git tab: changed files as a tree, a checkbox per folder.** The owner asked for the Files tab's improvements in the commit view too, with a tree so one checkbox can take a whole folder in or out of a commit.
- **Tree view** (the default) in each section (Staged, Changes, Untracked, Conflicts):
  - folders first, then files, sorted by name;
  - a chain of folders with nothing else in them is one row (`deep/a/b`), so deep paths don't waste rows;
  - the same look as the Files tab: chevron, filled folder icon, file-type icons, indent guides.
  - `anveg_core::path_tree` builds the rows (pure, with tests).
- **A folder's checkbox** checks or unchecks every file below it in that section. When only some are checked, the box shows a dash; clicking it puts them all in. Section headers work the same way now (they used to show empty when only some were checked).
- **A folder row** says how many files it holds. Clicking it opens or closes it. Its + stages everything in it (Changes, Untracked) and its − unstages it (Staged). There's no Discard for a whole folder, on purpose.
- **Files** show their change letter on the right, with Discard and Stage (or Unstage), as before. Clicking one opens its diff.
- **Toolbar** above the sections: Open All Folders, Close All Folders (Tree only), and the List / Tree switch.
  - The choice is saved (`Settings.changes_tree`, true by default).
  - List view is the old flat list, now with file-type icons, the change letter on the right, and the folder after the name.
- Closed folders are remembered while the app runs, per section.

**Verified (sandbox):** dark and light themes.
- Staged `src/lib.rs`, changed `src/main.rs` and `README.md`, and new files in `deep/a/b`, `docs/guides` and `src/ui`: shown as a tree, with `deep/a/b` on one row.
- Unchecking the `src/ui` folder unchecked its two files; the Untracked header showed a dash; "Commit 11 Files" became "Commit 9 Files".
- The commit held exactly those 9 files, and `src/ui/` stayed untracked and unchecked.
- In `src` with `net` and `ui` below it: unchecking `ui` gave `src` a dash. Clicking the dash checked all four.
- List / Tree switch, saved across a restart; Close All Folders.
- Core tests `folders_first_chains_folded` and `collapsed_folders_hide_their_rows`.

**Manual checks (Mac)**
- [ ] Tree view in both themes: checkboxes, the dash box and the indent guides line up.
- [ ] Uncheck a folder and commit: none of its files are in the commit.
- [ ] Stage Folder (+) on a folder in Untracked stages only that folder's files.

## Plan usage in the session bar, and "Limit reached" (owner's request, 2026-11-28)

The owner asked for the plan's usage in the session, as Claude chat shows it, with a click to see both the 5-hour and the weekly limit, and for a session stopped by a limit to say so.

**Where the numbers come from.** For Pro, Max and Ultra plans, Claude Code's status line input carries `rate_limits.five_hour` and `rate_limits.seven_day` (`used_percentage`, `resets_at`), and `cost.total_cost_usd`. Checked in the docs and in Claude Code 2.1.332 itself: those are the only plan windows it passes to a status line. The per-model weekly limits that `/usage` shows are not among them. `anveg-hook statusline` already runs as the status line of the app's sessions. It now forwards these too (whole percents, Unix seconds, cost in cents). There are no extra requests, nothing is read from Claude Code's credentials, and nothing in its configuration changes.

- **One copy for the account** (`status::PlanUsage`, in the app model, memory only). Every session reports the same limits, so the app merges them. A report never lowers what is known: within a window (same reset time) use only grows, and a later reset time means a newer window. So an idle session repeating old numbers can't undo a busier session's newer ones. After its reset time a window isn't shown. The model wakes at the next reset to repaint.
- **The meter** sits at the end of the session bar: a gauge, "5h" or "Week" (whichever is fuller), a bar and the percent. It turns amber from 80% and red from 95%. Before any numbers arrive it shows "Usage –".
- **The panel** opens when you click the meter:
  - the 5-hour limit and the weekly limit (all models), each with a bar, "% used" and "Resets 3:45pm · in 2 h 13 min";
  - "Updated … ago";
  - a note that the plan is shared by every session, Claude Code elsewhere and claude.ai;
  - this session's estimated cost: "what it would cost at API prices; your plan covers it" on a plan, or "your bill may differ" with an API key;
  - **Details in Claude Code (/usage)**, which types `/usage` into the session (while it waits for a prompt).

  With an API key, or before the first reply, it explains why there are no limits. With the status line setting off, it says which setting to turn on.
- **Limit reached.**
  - The app now listens to Claude Code's `StopFailure` hook too. It runs instead of `Stop` when a turn ends on an API error. Before this, such a session stayed "Working" after the error.
  - With the `rate_limit` error, the session is marked as held up until it works again (`UserPromptSubmit`, `PreToolUse`, `SessionStart`).
  - Every running session also counts as held up while one of the plan's windows is at 100%, because each new prompt would wait.
  - While held up:
    - the session's row in the list says "Limit reached · resets 3:45pm" in amber;
    - the session bar shows an hourglass with "Limit until 3:45pm";
    - the panel shows the same in an amber box;
    - the notification says "Limit reached · resets 3:45pm" instead of "Finished".
  - The reset time is that of the full (≥95%) window. Without usage numbers it says "Limit reached" alone.
  - It clears by itself at the reset time.
- **Idle stop waits.** A held-up session is not stopped for being idle. By default Claude Code carries on by itself when the limit resets ("Continue automatically at usage limit"), and stopping it would lose that.
- The setting is renamed "Context, plan usage, model and effort above sessions".
- `scripts/fake-claude`:
  - its status line now carries plan limits: each prompt adds 7% to the 5-hour window (from 30%), 2% to the weekly one (from 55%) and 42 cents to the cost;
  - `/limit` fills the 5-hour window and ends the turn with `StopFailure`/`rate_limit`;
  - `FAKE_CLAUDE_API_KEY=1` leaves the limits out.

**Verified (sandbox):** dark and light themes, with fake-claude.
- After two prompts the meter read "Week 59%" (the 5-hour window was at 44%). The panel showed both bars, reset times ("11:14am · in 2 h 13 min", "Wed 12:00pm · in 4 d 2 h") and "≈ $0.84".
- `/limit`:
  - the row said "Limit reached · resets 11:14am" in amber;
  - the bar said "Limit until 11:14am";
  - the panel showed the amber box and a red 100% bar.
- With `FAKE_CLAUDE_API_KEY=1`: "Usage –", and the panel explained it and showed the cost.
- Tests:
  - core: `plan_usage_never_goes_back`, `when_a_reached_limit_resets` and `reset_and_until_labels`, plus `StopFailure` in the status rules;
  - hook: `status_line_plan_limits_and_cost` and `stop_failure_carries_the_error` (which also checks that `error_details` is not forwarded);
  - app: `dollars_from_cents`.

**Not verified here:** whether a real usage limit reaches the hook as `StopFailure` with `rate_limit`. The docs list `rate_limit` as its error type but don't tie it to plan limits. The 100% rule covers the case where it doesn't.

**Manual checks (Mac)**
- [ ] On a Pro or Max plan, after one reply: the meter shows a percent, and the panel's numbers match Claude Code's `/usage` (the 5-hour and the all-models weekly bars).
- [ ] Two sessions: a reply in one updates the meter in the other.
- [ ] When the 5-hour limit is reached: the row and the bar say "Limit reached · resets …" with the same time Claude Code shows. After the reset, Claude Code carries on by itself and the label goes away.
- [ ] With idle stop on (Settings), a session held up by a limit and hidden is not stopped.
- [ ] Signed in with an API key: "Usage –", and the panel shows only the cost.
- [ ] Both themes: the meter, the panel and the amber box are legible.

## Plan usage: choose which limit the meter shows (owner's request, 2026-11-28)

- The plan usage panel has an "On the bar" switch under its title: **Fuller** (the default, as before), **5-hour** or **Weekly**.
- The meter then always shows that limit ("5h 37%" or "Week 57%"). If the chosen limit isn't known (it just reset and no reply has come since), it shows "5h –" rather than switching to the other one.
- The choice is a setting (`plan_meter` in settings.json), so it applies to every session and window and is kept across restarts. The panel stays open while you switch.
- "Limit reached" still takes over the bar whichever limit is chosen.

**Verified (sandbox):** dark and light themes, with fake-claude. Switching to 5-hour turned "Week 57%" into "5h 37%" at once with the panel still open; after a restart the choice was still 5-hour; Weekly brought back "Week 57%". Tests: `the_bar_shows_the_chosen_limit` (app), and the settings round trip covers the new field and its default.

**Manual checks (Mac)**
- [ ] Click the meter, choose 5-hour: the bar shows the 5-hour percent; Weekly: the weekly one; Fuller: the higher of the two.
- [ ] The choice applies to the bar in another window too, and is kept after quitting and reopening.
- [ ] Both themes: the selected option is clearly marked.

## Git tab: count of uncommitted files (owner's request, 2026-11-28)

- The Git tab in the sidebar shows a count of the files that are not committed: changed, staged, new (untracked) or in conflict, across the project's repositories. A file that is both staged and changed counts once. Red when any file has a conflict. Nothing when everything is committed.
- Its tooltip: "12 files not committed (3 staged)", with "1 file with conflicts ·" in front when there are any.
- **When it updates.** File watching still only runs while the Files, Git or GitHub tab is shown, as before. Otherwise the app runs `git status` (in the background, at most once per half second of activity):
  - when the project is first shown;
  - when the window gains focus (files may have changed in another app);
  - while Claude works in one of the project's sessions: before each tool it runs (`PreToolUse`), so the previous tool's edits are counted, and when a turn ends (`Stop`, `StopFailure`).
  So a change made in the app's own Terminal tab with the Sessions tab shown is counted at the next of those moments, or when the Git or Files tab is opened.
- GitStore keeps one refresh task and one discovery task instead of a growing list of finished ones (more refreshes now happen with no git panel shown).

**Verified (sandbox):** the test project with 4 uncommitted files showed "Git 4" at launch with the Sessions tab shown. A new file made outside the app turned it into "Git 5" when the fake Claude finished its turn. With one file staged the tooltip read "4 files not committed (1 staged)". Dark and light themes. Test: `changes_tooltip_text`.

**Manual checks (Mac)**
- [ ] A project with changes: the Git tab shows the count at launch, with the Sessions tab shown.
- [ ] Ask Claude to edit or create a file: the count goes up while it works, without opening the Git tab.
- [ ] Commit everything in the Git tab: the count disappears.
- [ ] Edit a file in another editor and come back to the app: the count is updated.
- [ ] A merge conflict: the count turns red and the tooltip names the conflicts.

## Toolbar commands: built-in icons (owner's request, 2026-11-28)

- Each toolbar command has an **Icon** row in the Toolbar Commands editor: a button showing the icon, which opens a picker with
  - **Automatic** (the default): picked from the command's name, then its command line. Build → hammer, Test → flask, Debug → bug, Lint/Check → list with ticks, Format → paintbrush, Deploy/Release → rocket, Docker/Compose → container, Migrate/DB → database, Run/Start/Dev → play, and so on. Nothing telling: play, as before;
  - **No icon**;
  - 28 built-in icons, each with what it suggests in its tooltip: run, debug, build, test, check, format, clean, stop, restart, watch, deploy, publish, install, package, server, web, database, containers, shell, git, docs, generate, AI, benchmark, profile, security, tools, code.
- Stored as `icon` on the command in `projects.json` (a key such as `"debug"`, `"none"`, or absent for Automatic). Older projects get Automatic, so existing buttons pick up fitting icons by themselves. An unknown key shows play.
- The pictures are Lucide icons (ISC, already bundled by gpui-kit-assets); 18 more of them are now bundled with the app, a few hundred bytes each.
- `anveg_core::command_icons`: the list, the guess and how a choice resolves.

**Verified (sandbox):** dark and light themes. With commands Hello, Test, Debug, Ship (set to deploy) and Lint (set to No icon), the bar showed play, flask, bug, rocket and no icon. Choosing the bug for Hello in the picker changed the bar at once, closed the picker and saved `"icon": "debug"`. The grid's tooltips show ("Format"). Tests: `guesses_from_the_name_then_the_command`, `resolves_choices_none_and_unknown_keys` (core), `every_command_icon_has_its_own_bundled_picture` (app: each key has its own picture and its SVG loads), and the projects round trip covers the new field.

**Manual checks (Mac)**
- [ ] Existing commands named Build, Test or Run show a hammer, a flask and a play icon without any change.
- [ ] Choose an icon for a command: the top bar shows it at once, and it is still there after quitting and reopening.
- [ ] "No icon" leaves only the name on the button; "Automatic" goes back to the guess.
- [ ] Both themes: the icons are crisp at the toolbar's size, and the picker's selected choice is clear.

## Reopen a closed window with all its project tabs (owner's request, 2026-11-28)

- Closing an app window that has **two or more project tabs** (its close button, ⌥⌘W, Close Window) now keeps it in a new list, `recent-windows.json` in the app's data folder. Each entry has:
  - the window's name and frame;
  - its project tabs in order, with the shown one;
  - each project's state, as `state.json` keeps it (open files, sidebar tab and width, split, Notes and logs panels, expanded folders).
- **File ▸ Open Recent** lists these windows first, as "Backend — 3 projects" or "api, web +1 — 3 projects", then the projects as before. **The welcome window** has a "Recent windows" section above "Recent projects", showing each window's name and projects, with × to remove one.
- **Reopening one** opens a new window with its tabs, the same tab shown, its name and frame (full screen if it was), and takes it off the list. Closing it again puts it back at the top.
  - Sessions are not resumed: closing the window stopped them on purpose. Each tab offers to continue its last session, as usual.
  - A project that is already open in another window stays there. If every project is open elsewhere, the first one's window is shown.
  - A project removed from the recent projects list is dropped from the windows too. A window with fewer than two known projects left is not listed.
- **What's kept:** only windows with at least two tabs, since a single project is already a recent project. Closing the same set of projects again replaces the older entry. The last 10 are kept. Quitting doesn't add to the list, because the windows come back at launch from `state.json` as before. **Clear Menu** clears the windows too.
- A window closed while a project asks a question (running sessions, unsaved files) is kept as it was when the close began, with all its tabs, if the close then goes through.

**Verified (sandbox):** a window named "Backend" with tabs proj (Sessions tab), api-server (shown, Git tab) and newproj (Files tab), closed with the window's close button. `recent-windows.json` held it with the shown tab and each tab's sidebar tab. On the next launch the welcome window listed "Backend · proj · api-server · newproj" under Recent windows. Clicking it opened a "Backend" window with the three tabs, api-server shown on its Git tab and newproj on its Files tab, and the list was empty again. (On Linux GPUI quits when the last window closes, so the welcome window was checked on the next launch; on macOS it shows straight away.) Tests: `records_windows_with_several_projects` and `lists_only_windows_with_two_known_projects` (core). Not checked here: the macOS menu (Linux draws no menu bar).

**Manual checks (Mac)**
- [ ] A window with three projects, one with files open: close it (red button). The welcome window (if it was the last one) lists it under Recent windows, and File ▸ Open Recent lists it above the projects.
- [ ] Choose it: the window comes back with the same name, tabs, shown tab, open files and size.
- [ ] Reopen it while one of its projects is open in another window: that project stays where it is, and the others come back together.
- [ ] Quit with the window open and relaunch: it comes back as before, and isn't added to Recent windows.
- [ ] File ▸ Open Recent ▸ Clear Menu empties both lists; × on the welcome window removes one window.
- [ ] A window with a single project isn't listed (the project is, as before).

## Commit message: the long first line note is now an optional tip (owner's request, 2026-11-29)

- Before, a red line under the commit message said "The first line is N characters; 72 or fewer reads best." whenever the first line was over 72 characters. It looked like an error, though it never stopped a commit.
- Now it is **off by default**. **Settings ▸ Git ▸ Tip for long first lines** turns it on. It is then a grey tip: "Tip: GitHub shortens first lines over 72 characters (this one has N)."
- The limit and wording are in `anveg_core::commit_messages` (`SUBJECT_LIMIT`, `subject_hint`).

**Verified (sandbox):** with the setting on, typing an 81-character first line showed the grey tip under the message. With a settings file that doesn't mention it (the default), no note appeared. Tests: `subject_hint_only_past_the_limit`, and the settings round trip checks the default is off.

**Manual checks (Mac)**
- [ ] A long first line shows no note at all by default.
- [ ] Settings ▸ Git ▸ Tip for long first lines on: the grey tip appears past 72 characters and goes away at 72 or fewer. Off again: gone.

## Find in Files and Find File Name (owner's request, 2026-11-30)

- **A popup over the project**, opened with ⇧⌘F (Edit ▸ Find in Files…), ⇧⌘O (Edit ▸ Find File Name…), or the new Find in Files button in the Files toolbar. It has two tabs, picked by clicking or with ⌘1/⌘2 while the popup is open:
  - **In Files** (the default): the text inside files. Results are grouped by file: a row with the file's icon, name, folder and number of matches, then one row per matching line, with its line number and the matches highlighted. Long lines are cut around the match, and indentation is dropped.
  - **File Names**: files whose name matches. A query with `/` matches the path from the project folder instead (`net/api`).
- **Options**, as buttons in the query field: Match Case, Whole Words, Regular Expression, and an eye that includes files `.gitignore` (and the other ignore files) leave out, such as `.env` or build output. `.git` is always skipped.
- **File mask** field: `*.rs, *.toml` searches only those, and `!*.lock` leaves some out. A pattern with `/` matches the path (`src/**/*.ts`), others the file name. An invalid mask or regular expression is explained in place of the count.
- **Searching:**
  - It starts 200 ms after typing stops, on several threads, in every folder of the project (extra folders too, labelled with their folder's name).
  - Results appear while it runs, kept in path order, with "Searching… 12 matches in 4 files" and then the final count.
  - A new query cancels the running search.
  - It skips binary files and files over 4 MB, lists at most 200 lines per file ("200+"), and stops at 2,000 matches, saying so.
- **Opening a result:** ↑↓ (and Page Up/Down) move, Enter or a click opens the file. A line opens the editor at that line and column; a file row opens it at its first match. The popup then closes.
- **Kept between uses:** Esc or a click outside closes it. Opening it again shows the same tab, query (selected, so typing replaces it), options and mask, and searches again so the list is current.
- **Engine:** `anveg_core::search`, built on the `ignore` walker the Files tab already uses, `regex` and `globset`. Both are already in the dependency tree through `ignore`, under MIT/Apache and MIT/Unlicense, which the allow-list already covers; they are now direct dependencies, pinned.
- **Fixes found along the way:**
  - The Files toolbar's Go to File button did nothing when nothing in the window had focus (right after launch). The panel now takes focus before asking for the action, and the new Find button works the same way.
  - Its label is now "Go to File…", with ⌘P in the tooltip, so it fits next to the new button.
  - ⌘1/⌘2 inside the popup pick its tabs instead of opening sessions 1 and 2. In GPUI a binding without a context outranks context-specific ones, so the popup handles those two actions itself.
  - The backdrop stops the pointer from reaching the editor behind it.

**Verified (sandbox):** dark and light themes, on the test project.
- "fn" listed big.rs with "200+" and 204 matches in 3 files, each match highlighted.
- "f12" with ↓ and Enter opened big.rs at Ln 89, Col 4.
- File Names "env" found nothing until the eye was on, then `.env`; Enter opened it.
- ⌘2 switched to File Names.
- The mask `*.rs, !big.rs` left only lib.rs (39 matches).
- Reopening with ⇧⌘F showed the last query selected, with the same options.
- Tests: `finds_text_in_files`, `finds_file_names`, `masks_and_bad_queries` and `long_lines_are_cut_around_the_match` (core); `counts_read_well` (app).
- Seen here and not fixed: after opening a file from this popup, or from ⌘P, typed text didn't reach the editor until it was clicked (the same before this change; the Linux test display may be the cause).

**Manual checks (Mac)**
- [ ] ⇧⌘F in a real project: results appear while it searches, and a large repository stays responsive.
- [ ] Enter on a line opens the editor at that line, and you can type there straight away.
- [ ] ⇧⌘O finds a file by part of its name; with the eye on it finds `.env`.
- [ ] Match Case, Whole Words and Regular Expression each change the results; a broken regular expression shows its error.
- [ ] A file mask narrows the search; `!` leaves files out.
- [ ] Esc, then ⇧⌘F again: the same query and results come back.
- [ ] ⌘1/⌘2 switch the popup's tabs; with the popup closed they still open sessions 1 and 2.
- [ ] A project with an extra folder: matches there are labelled with its folder's name.

## Fix: choosing a project from the Dock menu while windows are in full screen (owner's report, 2026-12-01)

**Problem.** With the app's windows in full screen, choosing a project from the Dock icon's menu did nothing visible. It should have gone to that project.

**Cause (from the code; full screen and the Dock can only be tried on a Mac).**
- Choosing a Dock menu item doesn't activate the app; that's up to the app.
- The app only asked GPUI to bring the project's window forward. GPUI does that a moment later, by ordering the window front, without activating the app.
- A window in full screen sits in a Space of its own, and macOS switches to that Space only when the app is activated with that window key. So the tab may have switched inside the full-screen window, but macOS stayed where it was.
- A notification click already activated the app, which is why that path worked.

**Fix.** New `platform::bring_to_front(window)`:
- It makes the window key, bringing it back from the Dock if minimized, then activates the app (`activateIgnoringOtherApps`), right away on the main thread.
- It's used everywhere a project is brought forward: the Dock menu, the Window menu, File ▸ Open Recent (a project already open, or a new tab in the front window), the welcome window, and a notification click.
- The tab is switched first, so the window comes up already showing the chosen project.
- Other systems keep GPUI's `activate_window`.

**Verified here:** the macOS build type-checks (`scripts/check-macos.sh`); the other gates pass. Behaviour on macOS is not verified: the checks below are the test.

**Manual checks (Mac)**
- [ ] Two windows, both full screen (each in its own Space). From the first, show the Dock and choose a project in the second window: macOS switches to the second window's Space, showing that project's tab.
- [ ] Same, choosing another tab of the window you're in: the tab switches.
- [ ] From another app (or the desktop), choose a project from the Dock menu: the app comes forward in that window's Space.
- [ ] A minimized (windowed) project window: choosing it from the Dock menu brings it back.
- [ ] Window menu ▸ a project, File ▸ Open Recent ▸ an open project, and a notification click: the same.

## Switch Project: a dropdown left of the project tabs (owner's request, 2026-12-06)

- **Where:** a button (a folders icon with ▾) at the left end of the project tabs row, before the window's name. ⇧⌘P and Window ▸ Switch Project… open it too.
- **What it lists:**
  - a filter field, focused, so typing filters straight away;
  - **Open:** every open project in every window. This window's tabs come first, in order, with ✓ on the shown one. With several windows each row has its window's name, and an amber dot when a session there needs input;
  - a divider;
  - **Recent:** the other known projects, most recently opened first (30 before typing). A missing folder is dimmed and says so;
  - a footer with Open Project…
- **Filtering:** every word typed must appear in the name or the folder, ignoring case. Both sections filter; an empty one says nothing matches.
- **Choosing:** ↑↓ and Enter, or a click.
  - **An open project** is shown: its window comes forward with that tab, into its Space in full screen.
  - **A recent project** turns the dropdown into a short question, chosen by where the project was (`anveg_core::project_switcher::offer`):
    - **Closed from a window that is still open:** "Add to “Backend”" (or "Open in This Window" when it's this one), or "Open in New Window".
    - **Closed with its whole window**, which had other projects that aren't open now: "Open the Whole Window (N projects)", or "Open Just This Project" (here). The note names the others.
    - **Otherwise:** "Open in This Window", or "Open in New Window".
  - Enter picks the first choice. Esc or ‹ goes back to the list, and Esc on the list closes it. A missing folder offers no choice and says why.
  - A new window is the size of this one, a little down and right (or full screen, like this one).
- **What it remembers:**
  - Closing a project's tab records the window it was in (`last_window` in projects.json).
  - App windows now keep their id across launches (`id` in state.json), so "the window it was closed from" still means that window after a restart.
  - A whole closed window comes from the recent windows list (`recent-windows.json`).
- **Fixes on the way:**
  - The popover's Escape is a key binding that fires before the dropdown's own key handler, so the dropdown handles that action: it goes back from the question and closes otherwise.
  - The lists are read when the dropdown is drawn, not while its window is being updated. Reading them then crashed (GPUI's double lease).

**Verified (sandbox):** dark and light themes, two windows.
- Backend (proj, api-server) listed Open, then Recent (newproj, norepo, repo2, existing-lib). "repo" filtered by folder too.
- existing-lib offered "Open the Whole Window (2 projects)", naming repo2; Enter opened the window "Libs" with both.
- newproj said "It was last open in this window."
- norepo offered "Open in This Window", and Enter added it as a tab.
- After closing api-server's tab in Backend, the dropdown in Libs offered "Add to “Backend”", and Enter put it back there.
- Libs listed all open projects with window badges, its own first.
- Esc from a question went back to the list.
- After a restart both windows came back with the same ids.
- Tests: `filter_words_match_name_or_folder` and `offers_by_where_the_project_was` (core); `names_join_naturally` (app).
- Noticed: right after launch, before anything in the window has focus, ⇧⌘P (like the other shortcuts) does nothing on the Linux test display until something is clicked.

**Manual checks (Mac)**
- [ ] The button sits left of the project tabs, windowed and in full screen. ⇧⌘P opens it with the cursor in the filter.
- [ ] Two windows: rows show each project's window, and choosing one in the other window goes there (also in full screen).
- [ ] Close a tab, then choose that project: "Add to “<window>”" puts it back there.
- [ ] Close a window with three projects, then choose one of them: "Open the Whole Window" brings all three back; "Open Just This Project" adds only it here.
- [ ] A project never closed this way: "Open in This Window" / "Open in New Window".
- [ ] Esc on the question goes back; Esc on the list closes it.


## UI polish, round 1

The first round from a UI/UX review of every screen: small fixes that change no layout. Larger changes are proposed separately and wait for a decision.

- **Git panel:**
  - The Changes / Branches / History / Stash / Activity row is one line a size below the sidebar tabs, not wrapped onto two. At the default 300 px sidebar all five fit; narrower, the row scrolls sideways.
  - With nothing checked, the button reads "Commit" (disabled), not "Commit 0 Files".
  - A clean tree says "Nothing to commit" and "The working tree is clean…", without the repository's full path.
- **Times read as words:** "5 min ago", "3 hr ago", "yesterday", "4 days ago", "3 wk ago", "5 mo ago" (was "3 h ago", "2 d ago"). Used in the session list, git history, branches, stashes, notes and activity.
- **Session tooltip:** a running session without a hook status yet says "Status: Running", matching its row (it said "Not running").
- **Project tabs row:** a little space between the switcher's chevron and the window's name, so they don't read as one word ("⌄Backend").
- **Welcome window:** recent projects' folders use `~` for the home folder.

**Verified (sandbox):** dark theme. All five Git views fit on one line at 300 px; a clean repo shows the new wording and a plain disabled "Commit"; the session list says "8 days ago". Test `relative_times` covers the new wording.

**Manual checks (Mac)**
- [ ] Git tab at the default sidebar width: the five views are on one line.
- [ ] Session list and Git history show "yesterday", "3 days ago" and so on.
- [ ] Welcome window lists folders as `~/…`.

## Appearance setting, and Settings in sections

Two of the larger changes from the UI review, approved by the user.

- **Appearance** (Settings ▸ Appearance): System, Light or Dark (`appearance` in settings.json, System by default).
  - It sets gpui-cn's theme mode (`component_theme::apply`), at launch and whenever the setting changes. In debug builds `ANVEG_THEME` still wins, for the Linux test display.
  - `component_theme::follow` copies gpui-cn's theme onto gpui-component's (the code editor, diffs, Markdown) whenever light/dark or the background changes. Before, that copy ran once at launch, so the editor did not follow macOS switching between light and dark while the app ran.
  - Terminals take their colors from the app's theme, not the window's appearance, so Light or Dark applies to them too, live.
  - **Fixed on the way:** the first version of the observer re-synced on every theme change, and gpui-component renames the UI font to the one it resolves, so the "up to date" check never held: the app looped at full CPU. It now re-syncs only when light/dark or the background changes.
- **Settings window:** 780×620, a 200 px sidebar of sections with icons (General, Appearance, Claude, Sessions, Terminal, Editor, Git, GitHub), and the chosen section on the right under its title.
  - Settings sit in bordered cards with dividers. Text fields are 260 px; switches and choices take their own width, so labels wrap less.
  - "Status and resources" became **Sessions** (notifications, finish sound, idle stop, memory). The status-line switch moved to **Claude**, and Language servers is a sub-heading of **Editor**.
  - **Search** above the sections: every word must appear in a setting's name, help or section. Matches are listed under their sections' names; "No settings match" otherwise. Choosing a section clears the search.
  - Paths shown (the detected claude, the config directory) use `~`.

**Verified (sandbox):** following the system (light on the test display), Settings ▸ Appearance ▸ Dark turned the window, the session list and the running terminal dark at once, and saved `"appearance": "dark"`. Idle CPU afterwards was about 1.5%. Searching "font" listed Terminal ▸ Font family and Font size. All eight sections render.

**Manual checks (Mac)**
- [ ] Settings ▸ Appearance ▸ Light and Dark switch every window, the terminals, an open file and a diff at once.
- [ ] With System, switching macOS between light and dark switches the app, including an open file's editor.
- [ ] The app launches in the chosen appearance.
- [ ] Search finds settings in any section; clicking a section clears it.

## Welcome window in two columns

From the UI review, approved by the user. 780×500.

- **Left** (280 px, the sidebar color): the app's icon (`assets/icon/AppIcon.svg`, drawn in color), "Anveg Code", the Claude Code version (or the not-found warning), and at the bottom the actions as a list with icons: Open Project… ⌘O, Open from GitHub…, Publish a Folder to GitHub….
- **Right:** a search field (focused when the window opens), then **Windows** (closed windows with several projects; 3, or up to 10 while searching) and **Projects**.
  - Each project has a two-letter badge tinted by its name, its name, and its folder with `~` (red, "(missing)", when gone). ✕ removes it from the list.
  - Typing filters both lists by name or folder (the same matching as Switch Project). Enter opens the first project whose folder exists, or else the first window.
  - With nothing recent: "Projects you open appear here."; with no match: "No recent projects match."

**Verified (sandbox):** dark theme, six recent projects. The icon draws in color; typing "repo" left four projects; Enter opened api-server and closed the welcome window.

**Manual checks (Mac)**
- [ ] The welcome window (quit with no projects open, or close the last one) shows the icon and both columns, light and dark.
- [ ] Typing filters at once; Enter opens the first match; ⌘W still closes the window.
- [ ] A closed window with several projects is listed under Windows and reopens whole.

## Session bar in three groups

From the UI review, approved by the user. Before: Model, Effort, the context meter, Compact, Stop, Rewind, Clear, ⋯, the user's buttons, then usage and a gear, all the same weight.

- **The session:** "Opus · high" (the model and the effort as plain text buttons; the effort's tooltip says what it is), the context meter, and Stop. **Compact** appears beside the meter once the context is 70% full (where the meter turns amber).
- **Your buttons**, each with ▶, then **⋯**.
- **Usage** at the end. The gear is gone: Edit Session Buttons… is in ⋯.
- **⋯** holds Compact, Rewind and Clear Conversation…, then your buttons that don't fit, then the less used commands (/context, /usage, /status, /memory, /init, /recap, /export, /plan, Side Question…), then Edit Session Buttons…. It is always enabled, so the buttons can be edited without a running session; each item is enabled when the session can take it.
- **Folding:** each bar records its width as it paints (`ProjectWindow::toolbar_widths`, one per pane). Buttons that don't fit after the fixed parts (estimated from label lengths) move into ⋯, in order; ⋯'s tooltip says how many. A width change redraws once.

**Verified (sandbox):** wide window: "Fake 1 · high │ meter 0% ◎ │ ▷ Run tests ▷ Progress ⋯ … Week 55%". At 880 px wide, Progress folded into ⋯ and was listed there under Clear Conversation…. The menu scrolls and ends with Edit Session Buttons….

**Manual checks (Mac)**
- [ ] The bar in the main pane and in a split pane; narrow the window and your buttons fold into ⋯ one by one, and come back when it widens.
- [ ] Compact appears once the context reaches 70%.
- [ ] ⋯ ▸ Rewind, Clear Conversation… and a folded button work; ⋯ opens with no session running and Edit Session Buttons… works.

## One status bar

From the UI review, approved by the user. Before, the bottom strip was the closed logs panel (its toggle, Git and GitHub tabs and newest line), and a 36 px column on the right held only the Notes button.

- **`status_bar.rs`:** a 24 px bar along the bottom of the project window, under the sidebar, the main area and the logs panel when it is open:
  - **Branch** (the first repository's), with ↑ commits to push and ↓ to pull. Click: the Git tab.
  - **"N running"**: a blue dot while any is working, grey when all are idle. Click: the Sessions tab.
  - **"N needs input"**, amber. Click: the first waiting session.
  - **The newest log line** ("Git: 21:47:57 ✓ repo: git add -- src/main.rs"), red when it failed, while the logs are closed. Click: that log.
  - **Logs** and **Notes** toggles on the right, shaded while open.
- **The right-hand column is gone**, so the main area is 36 px wider.
- **The logs panel** shows only when open. Its header keeps the Git / GitHub tabs, Copy and Clear, plus a ⌄ that hides it. `LogsPanel::preview` gives the bar its newest line; the window redraws when a log changes.

**Verified (sandbox):** dark theme. The bar read "feature-x ↑1 · 1 running … Logs Notes". Logs opened the panel above the bar and Notes the panel on the right, both shaded. Staging a file put "Git: … ✓ repo: git add -- src/main.rs" in the bar.

**Manual checks (Mac)**
- [ ] The bar is under everything, and the window's bottom corners still look right.
- [ ] Branch, running, needs input and the log line each do what they say; Logs and Notes toggle, as do ⌥⌘L and ⌘⌥N.
- [ ] A failed push shows its line in red in the bar.
- [ ] A project with no git repository shows no branch, and the rest still lines up.

## Update Project keeps your changes, and a three-pane merge (owner's request, 2026-12-07)

The owner couldn't update a project because of local changes, and asked for it to work like IntelliJ IDEA, plus IntelliJ's three-pane merge window.

**Update Project keeps uncommitted changes.**
- Pull now runs `git pull --autostash`: git saves your changes, pulls, then puts them back. This works with all three pull modes (fast-forward only, merge, rebase).
- Settings ▸ Git ▸ **Keep my changes when updating** turns it off. It is on by default (`Settings::pull_autostash`).
- When putting the changes back clashes with the update, git still exits 0. It prints "Applying autostash resulted in conflicts", leaves the files conflicted, and keeps the changes in the stash. The panel spots that line (`git::autostash_clashed`) and lists the conflicted files in a prompt with **Merge…**, which opens the first of them.

**The three-pane merge (`merge_view.rs`, `DocKey::Merge`).** Clicking a file under Conflicts opens it as a tab; before, it opened the file with its `<<<<<<<` markers. The tab is not restored after a restart.
- **Yours on the left, the result in the middle (editable), theirs on the right.** Which index stage is "yours" depends on what is in progress (`git::ConflictOp`, read from the git directory):
  - merge, cherry-pick or revert: stage 2;
  - rebase: stage 3, since git's "ours" is the branch being rebased onto;
  - changes put back from a stash (Update Project or Stash ▸ Pop): stage 3, labelled "Your changes" against "Theirs (the update)".
- **The model (`anveg_core::merge3`).** Diffs base→yours and base→theirs, grouped where they overlap or touch, as git does.
  - A change only one side made, or the same change on both, merges by itself: the result starts with those applied, and the header says "N changes merged automatically".
  - Different changes to the same lines are conflicts. They are red, and the result keeps the ancestor's lines until you choose.
  - A test checks 400 random three-way merges against `git merge-file`: the same conflicts, and the same text where git merges cleanly. A one-off run of 3,000 cases also agreed fully.
- **Per change**, in the strips between the panes:
  - **»** (take yours) and **«** (take theirs). On a conflict already settled from the other side, the button adds this side's lines below.
  - **×** leaves that side out.
  - Typing in the result moves the changes' ranges along (`merge3::follow_edit`).
  - The three panes scroll together, and bands link each change across the strips.
  - The header has "N of M conflicts left" and ↑/↓ to step through the changes.
- **Finishing:**
  - **Apply** writes the result (keeping CRLF line endings) and marks the file resolved (`git add -A`). After a stash it is then unstaged again, so it is an ordinary change as before the update. If conflicts or conflict markers remain, it asks first.
  - **Use Yours** / **Use Theirs** take one whole version.
  - **Cancel** asks first if anything was changed.
  - Then a toast says what is next: "Commit to finish the merge", or `git rebase --continue` for a rebase. After Update Project, once nothing is left, a prompt offers to drop git's saved copy ("autostash") or keep it.
- **Binary files, and files deleted on one side**, get "Use Yours (N bytes)" / "Use Theirs (deleted)" instead. Choosing deleted removes the file and stages the deletion.
- **Not done:**
  - Undo (⌘Z) in the result undoes the text but not the » / « / × choices.
  - No highlights inside a changed line, as the split diff has.
  - ~~No "merge in progress" bar with Abort or Continue~~: added in the next entry.

**Verified (sandbox, Xvfb):**
- **A merge with two conflicts and four one-sided changes** showed "4 changes merged automatically · 2 of 2 conflicts left".
  - » on the first conflict and « on the second gave "All 2 conflicts resolved"; « again added theirs below.
  - Editing the result by keyboard kept the ranges in place.
  - Apply wrote the file, staged it and showed "server.rs resolved: no conflicts left. Commit to finish the merge."
- **Update Project with a README edited on both sides** (and an untracked file):
  - Pull with `--ff-only --autostash`; the prompt listed README.md, and Merge… opened it as "Your changes" against "Theirs (the update)".
  - » then Apply left README.md as an unstaged change; Drop the Copy removed the autostash.
- **A modify/delete conflict:** Use Theirs (deleted) deleted the file and staged the deletion.
- **Light theme:** checked, along with ↓ stepping through the changes.

**Manual checks (Mac)**
- [ ] With an edited file that the update also changes, Update Project brings the update in and keeps your edit; Git ▸ Stash is empty afterwards.
- [ ] Where both changed the same lines, the prompt lists the files and Merge… opens the three panes; Apply, then Drop the Copy.
- [ ] A merge with conflicts (`git merge` in the Terminal tab): click the file under Conflicts, use » « ×, type in the middle, Apply, then Commit.
- [ ] Scroll any pane: the other two follow. The » « × buttons stay level with their change.
- [ ] Settings ▸ Git ▸ Keep my changes when updating off: Update Project fails as before with "Uncommitted changes are in the way."

## Merge in progress bar: Abort, Skip, Continue (owner's request, 2026-12-07)

The owner asked for IntelliJ's "merge in progress" bar with Abort and Continue.

**What git is in the middle of (`git::InProgress`, `Git::in_progress`).** Read from the git directory on each refresh:
- `rebase-merge/` or `rebase-apply/`: a rebase, with the step (`msgnum`/`end`, or `next`/`last`) and the branch (`head-name`);
- `MERGE_HEAD`: a merge, named from `MERGE_MSG` ("Merge branch 'feature'" gives "feature");
- `CHERRY_PICK_HEAD` / `REVERT_HEAD`: the commit's summary from the message.
The watcher now also refreshes on changes to those files.

**The bar (`git_panel.rs`, `render_in_progress`).** An amber box under the Git tab's header, above the views:
- a title: "Merging feature into main", "Rebasing topic · step 1 of 2", "Cherry-picking “…”" or "Reverting: …";
- a hint: "2 files with conflicts: click one under Conflicts to merge it.", or "No conflicts left." and what the next button does;
- **Abort…** asks first (a destructive button), runs `git merge|rebase|cherry-pick|revert --abort`, and closes any open merge tabs;
- **Skip** (rebase only) runs `git rebase --skip`;
- **Commit Merge** (merge) or **Continue** (the others) runs `git commit --no-edit` or `git <op> --continue` with `GIT_EDITOR=true`, so git's own message is kept. It is disabled while conflicts remain. If git stops at the next conflicting commit, a toast says "Stopped again at step 2 of 2: resolve the files under Conflicts, then Continue." and the bar updates.
- During a rebase the header shows "topic (rebasing)" instead of "(detached)".
- The normal Commit button still finishes a merge too, with your own message.

**The status bar** shows an amber "Merging" (or Rebasing, Cherry-picking, Reverting) while one is in progress; clicking it shows the Git tab.

**The merge window's toast** now points at the bar: "Commit Merge at the top of the Git tab finishes it." or "Continue at the top of the Git tab goes on."

**Test (`operations_in_progress`):**
- a merge, aborted;
- the same merge resolved and continued, giving a commit with two parents;
- a two-commit rebase conflicting at both steps: step 1 of 2, Skip stops again at 2 of 2, then abort puts the branch back.

**Verified (sandbox, Xvfb):**
- A merge with a conflict: the bar and the status bar item appeared; Commit Merge was disabled until the file was resolved in the merge window, then made the merge commit ("Merge committed.") and the bar went away.
- Abort… on a merge removed `MERGE_HEAD` and restored the file.
- A rebase: "Rebasing topic2 · step 1 of 2" with Skip; Skip went to step 2 of 2 and said so. Resolving it in the merge window, then Continue, finished the rebase ("Rebase finished.").
- Known: when `rebase --skip` stops at the next conflict, git exits 1, so that line in the Git log shows a red ✗ even though nothing went wrong.
- **Fixed afterwards: the Continue / Commit Merge tooltip stayed on screen** after the bar went away, even once the pointer moved off. gpui-cn's `Button` hides its tooltip on press, then asks for it again on the next hover update. A button removed from under the pointer never gets the hover-leave, so nothing hid it. (gpui-component's own `Button` checks whether its trigger still exists; gpui-cn's `TooltipTrigger` doesn't.) The panel now remembers whether it drew the bar, and when the bar goes away it calls `ui::hide_tooltip`, which hides the window's tooltip overlay through `gpui_cn::TooltipHost` after the frame. Checked in Xvfb: hover until the tooltip shows, click Commit Merge; the bar and the tooltip are both gone, and still gone 3 s later. Other buttons could hit the same gpui-cn behaviour: see the next entry.

**Manual checks (Mac)**
- [ ] Hover Continue / Commit Merge until its tooltip shows, then click it: once the bar goes away, the tooltip is gone too.
- [ ] `git merge` a branch that conflicts (Terminal tab): the amber bar and the status bar "Merging" appear; Commit Merge is greyed out.
- [ ] Resolve the file under Conflicts, then Commit Merge: History shows the merge commit and the bar is gone.
- [ ] Start the merge again and Abort…: the files are as before the merge.
- [ ] `git rebase` onto a branch with conflicts: the bar shows the step; Skip and Continue work, and Abort… puts the branch back.

## Tooltips stay hidden after a click (owner's request, 2026-12-07)

The owner asked to check the other buttons that remove themselves for the stuck tooltip found on Commit Merge.

**What actually causes it.** With temporary prints in a scratch copy of gpui-cn (not committed), clicking Commit Merge logged: hovered, pressed, hovered=false, hovered=true.
- The press hides the tooltip.
- The button is disabled while git runs, and reports a hover-leave.
- Once git is done it is enabled again under the pointer, reports a hover-enter, and asks for its tooltip again.
- Then the bar is removed. gpui-cn's `TooltipTrigger` has no check for a removed trigger, so nothing ever hides it.

So the problem is not removal alone: the button has to ask for its tooltip again after the click (here, by being disabled and enabled), and then disappear.

**Buttons checked in Xvfb** (hover until the tooltip shows, click, wait 3 s):
- Commit Merge in the merge in progress bar: stuck (the fix in the previous entry).
- Use Theirs in the merge window, which writes the file, stages it and closes the tab: no stuck tooltip.
- + (Mark Resolved) on a conflicted file, which moves the row to Staged: no stuck tooltip. The − (Unstage) that lands under the pointer shows its own tooltip, which is correct.

**The fix for every window (`tooltip_guard.rs`).** A gpui-base `RootPlugin`, registered at start after gpui-cn's, so it is in every window (project windows, Settings, Welcome, Open from GitHub).
- It listens window-wide, in the capture phase, for a press, then for the pointer moving more than 6 points from where it pressed, or leaving the window.
- It observes the window's tooltip overlay (`gpui_cn::TooltipHost`). While a press is in effect, it hides any tooltip the overlay is asked to show, in the same update, so it is never drawn.
- The result is how macOS behaves: after a click, a button's tooltip stays hidden until you move the pointer away. Moving off and back shows it again.
- The overlay is found on the root's first render (`prepare`), not when the plugin is built, so the order in which plugins are registered doesn't matter. (Looking it up in `new` found nothing: the first version did, and didn't work.)
- GPUI's own `.tooltip(…)` (used with `LinesTooltip`, e.g. in the status bar) is drawn per frame, so it can't outlive its element and isn't involved.
- The bar's own `ui::hide_tooltip` call stays as a backup, for when the pointer drifts more than 6 points while still on the button.

**Verified (sandbox, Xvfb):**
- With the bar's own fix switched off for the test, Commit Merge: the bar and the tooltip were both gone, and stayed gone after moving the pointer away and elsewhere.
- Refresh in the Git tab: the tooltip shows on hover, is hidden after the click while the pointer rests, and shows again after leaving and coming back.

**Manual checks (Mac)**
- [ ] Hover a toolbar button until its tooltip shows, click it, keep still: no tooltip. Move off and back: the tooltip shows.
- [ ] Close a doc tab with its × after its tooltip showed: no tooltip is left behind.
- [ ] Commit Merge / Continue in the merge in progress bar: no tooltip is left after the bar closes.

## Rollback for a file, a folder or the whole project (owner's request, 2026-12-07)

The owner asked for git rollback: for each modified file in the Files tab, for folders that contain changes, and for the entire project. It works as IntelliJ IDEA's Rollback does.

**What it does (`Git::rollback` in anveg_core).**
- It puts files back as they are in the last commit, throwing away staged and unstaged changes alike: `git restore --source=HEAD --staged --worktree`.
- Files added to git since the last commit (`git diff --cached --diff-filter=A HEAD`) are only unstaged (`git restore --staged`) and stay on disk. Restoring them from HEAD would delete them. This is IntelliJ's default too.
- Before the first commit, everything is new, so everything is unstaged (`git rm --cached`).
- A renamed file goes back to its old name; the new name is kept as a file outside git.
- It leaves alone files not in git (Untracked) and conflicts. A conflict is resolved, or the merge aborted, in the Git tab; the prompt says how many it leaves.
- Paths go to git on stdin (`--pathspec-from-file`) with `--literal-pathspecs`, so there is no limit on how many and a `*` in a name is not a wildcard.
- Undo: first, a copy of every file it overwrites goes to the Trash, in one folder "Rollback of <repository>" with the subfolders kept.

**Where it is.**
- **Files tab, right-click.** Rollback… (red) is on a changed file, on a folder with changes inside, and on a project folder. It only shows when there is something to roll back. A folder also covers every repository inside it.
- **Git tab.** A ↶ button above the changed files rolls back everything in the repository shown.
- **The prompt** names the file, or lists up to 8 paths and counts the rest. It says that new files are kept, that files not in git are left alone and that copies go to the Trash. Rollback is the red button.
- When it is done, a toast says what happened, e.g. "Rolled back 2 files and unstaged 1 file (kept on disk). Copies are in the Trash." An error is shown in a dialog, and the status is refreshed either way.

**Tests:**
- `rollback_puts_back_the_last_commit_and_keeps_new_files`: a staged and further-edited file, a rename, a deleted file with `*` in its name, a staged new file and an untracked file; first one file, then everything.
- `rollback_before_the_first_commit_unstages`.
- The prompt's text and the toast: `rollback::tests`.

**Verified (sandbox, Xvfb)**, on a repository with README.md and docs/guide.md edited, src/lib.rs edited and staged, src/util/mod.rs edited, src/new.rs added and src/scratch.txt not in git:
- Right-click src ▸ Rollback…: "Rollback 3 files in src?" listing lib.rs, new.rs and util/mod.rs. After Rollback, lib.rs and mod.rs were as committed, new.rs and scratch.txt were untracked and kept, and "Rollback of repo2/src/{lib.rs,util/mod.rs}" was in the Trash.
- Right-click README.md: "Rollback README.md?". The text for one file was then reworded to name it (checked by a test, not on screen).
- The Git tab's ↶: its tooltip shows, then "Rollback 2 files in repo2?" listed both. After Rollback only the two untracked files were left, the button went away, and no tooltip was left behind.
- The project folder's menu had no Rollback… while only files not in git were changed, and had it once src/lib.rs was edited.
- Seen once: an edit made from outside the app straight after a rollback didn't show in the Files tab until the next change. A repeat, editing right after rolling back a file, showed at once. This looks like the Linux file watcher, not rollback.

**Manual checks (Mac)**
- [ ] Edit a file, stage part of it and edit it again; right-click it in Files ▸ Rollback…: it matches the last commit, and nothing is left under Staged or Changes.
- [ ] Rollback a folder with an added (staged) new file: the file stays on disk, as untracked.
- [ ] Finder ▸ Trash has "Rollback of <repo>" with the overwritten files in their folders. Put Back brings them back.
- [ ] Right-click the project folder ▸ Rollback…: everything is rolled back except untracked files and conflicts.
- [ ] Git tab ↶: the same, for the repository shown.
- [ ] An open editor tab of a rolled-back file shows the committed text.

## Ask Claude about selected code (owner's request, 2026-12-07)

The owner asked for a way to select code and ask Claude Code about it, from the right-click menu. Before any code was written, they asked what would be sent. The answer: one line typed into the chosen session, `@path#L40-52 question`. The path is relative to the folder Claude runs in, and the lines are whole lines. Claude Code reads those lines itself. Nothing else about the editor, git or the machine is sent.

**What Claude Code does with it (checked in the installed 2.1.337).**
- Its own IDE at-mention builds `@${path.relative(cwd, file)}#L${start}-${end} ` (or `#L${n}` for one line), so the app now does exactly that, from the session's own folder.
- Some sessions attach file contents automatically. Others tell Claude to read the mentioned files with its tools ("File contents are not attached automatically in this session"). Either way, Claude Code reads the file from disk.
- I could not find in its code whether it attaches only the mentioned lines or more.

**Fixed on the way.** The old ⌘⇧L wrote the path relative to whichever project folder held the file. For a file in an extra folder that pointed at the wrong place, and worktree sessions run in `.claude/worktrees/<name>`. The path is now relative to the session's own folder, with `..` where needed (`files::relative_from`).

**How it works**
- **Right-click** in an editor tab now shows (native menu on macOS):
  - **Ask Claude…** (⌘⇧L);
  - Go to Definition and Show Code Actions (with a language server);
  - Cut, Copy and Paste (greyed out when they can't apply);
  - Select All.
  
  It replaces gpui-component's built-in menu, which can only be replaced, not extended.
- The **side-by-side diff** has the same menu (without the language server items) and ⌘⇧L, on either side.
- The **ask box** opens under the selection's last line (window coordinates from the editor's `range_to_bounds`, kept on screen). Without a position it opens at the top, centred. It has:
  - a heading, e.g. "Ask Claude about routes.rs, lines 5–8";
  - a question field;
  - a **To** picker: the running sessions, then **Start a new session**. Long names are cut; an unnamed session is named after its first message. "New session" was the first label for that last choice, but that is also what an unnamed session is called.
- **Defaults.** The box picks the shown session if it is running, else the first running one, else Start a new session.
- **Keys**
  - **Enter** pastes the message into the session's prompt and presses Enter 150 ms later, so the paste lands first. It then shows the Claude tab.
  - **⌥Enter** only types it in.
  - With nothing typed, Enter also only types the mention.
  - With Start a new session, Enter starts one with the message as its first prompt (`claude … -- <message>`). It needs a question.
- **Closing.** Esc or a click outside closes the box. Esc puts focus back in the editor.
- **Unsaved edits.** Asking saves them first if autosave can save them (`autosave_now`). Otherwise, for example with autosave off or the file changed on disk, the selected lines go in the message.
- **Code in the message.** The same happens for the left side of a diff (the staged version, or the last commit's), for the staged right side, and for unsaved edits on the editable right side. The path is then plain text, not an `@` mention, so Claude Code doesn't attach the different lines from disk:

  ````
  README.md line 1 (the staged version):
  ```
  # api-server
  ```
  is this title right?
  ````
- The editor's Ask Claude button and Edit ▸ Ask Claude About Selection… open the same box. The one-column diff has no editor, so it has no Ask Claude.

**Tests:**
- `ask_claude::tests`: a path seen from the main folder and from a worktree, a single line, the message with nothing typed, code in the message, long names cut.
- `files::tests::relative_from_walks_up_where_needed`.

**Verified (sandbox, Xvfb, with the fake `claude`, which echoes what it receives):**
- Lines 5–8 selected, right-click: the menu has Ask Claude… first, with its shortcut. The box opened under line 8, reading "Ask Claude about routes.rs, lines 5–8", aimed at the running session. Enter: the session echoed `@src/routes.rs#L5-8 why do these return constants?`.
- No session running, right-click on line 7 (Cut and Copy greyed out with nothing selected): the box defaulted to Start a new session. Enter started a session with `-- @src/routes.rs#L7 what calls handler_7?` and the Claude tab showed it.
- ⌥Enter on lines 11–13: `@src/routes.rs#L11-13 and these?` was typed into the prompt and not sent.
- ⌘⇧L with the cursor on line 5 opened the box for "line 5". Esc closed it, and the next key typed went into the editor.
- README's diff, right-click on the left (staged) side: the box said "Not on disk as selected (the staged version): the code goes in the message." Enter sent the path, the fenced line and the question.
- Seen: after ⌥Enter, the next question is added straight after the text left in the prompt (the app can't see what is in the prompt).

**Manual checks (Mac)**
- [ ] Right-click a selection in a file: a native menu with Ask Claude… at the top, and Cut, Copy, Paste and Select All working as before.
- [ ] Ask Claude…, type a question, Enter: the Claude tab shows the question sent, and Claude answers about those lines.
- [ ] ⌥Enter: the mention and question are in Claude's prompt, not sent.
- [ ] To ▸ Start a new session: a new session starts with the question.
- [ ] A file in an extra folder: the mention starts with `../` and Claude finds the file.
- [ ] A worktree session: the mention points at the right file from inside the worktree.
- [ ] Turn autosave off, edit, Ask Claude: the box says the code goes in the message, and Claude gets your unsaved lines.
- [ ] In a side-by-side diff, ask about a line on the left: the older version goes in the message.
- [ ] Esc returns to the editor; a click outside the box closes it.

## Diff tabs follow the Git status (owner's request, 2026-12-07)

The owner asked what happens to open diff tabs after a commit, when they no longer show anything real. Before this change they stayed open and only reloaded. A Changes or Staged tab then read "No differences" or "No changes.". An Untracked tab (side-by-side or one-column) kept showing the whole file as new, because it always compares against nothing. The owner asked to close them, "if you're looking at it also close it since it doesn't make any sense".

**How it works.** After every Git status refresh, each file diff tab (`DocKey::GitDiff`, either layout) is checked against the file's sections in the new status (`diff_tabs::fate`):
- **The change is still there** (or the file is conflicted): the tab stays and reloads, as before.
- **The change moved:**
  - staging a file turns its Changes tab into a Staged tab;
  - `git add` does the same for an Untracked tab;
  - unstaging moves a Staged tab back to Changes, or to Untracked for a new file.
  
  The tab changes in place, in the split pane too. If a tab for the new kind is already open, this one closes and that one is shown in its place.
- **The change is gone** (committed, rolled back, unstaged into nothing): the tab closes, including the one you're looking at. The next tab is shown, as when you close it yourself.
- **A file with staged and unstaged edits.** A Staged tab doesn't become a Changes tab when the file already had unstaged changes before the refresh, because that is a commit, not a move. It closes. Each tab remembers the file's sections from the last refresh for this.
- **Unknown status.** While the status isn't known (still loading, git failed, a repository not in the Git tab), nothing is touched.
- **Restored tabs.** Tabs restored at launch are checked the same way, so stale ones from last time close at the first refresh.
- **Unsaved edits.** A side-by-side diff with edits on its right side not yet on disk is never closed or switched.

**Fixed on the way.** In the side-by-side diff, a reload after a git operation replaced the right side with the disk's text even while edits were waiting to be saved (the 500 ms autosave). The banner then said "Your edits here are not saved yet" over edits that were already gone. Now the reload keeps them:
- the left side updates;
- if the file changed underneath, the banner asks;
- the pending save also stops and asks, because the base it checks against is still the old text.

"Reload (drop my edits)" now also asks for a git refresh, so the tab closes if nothing is left to show.

**Tests:** `diff_tabs::tests`:
- a change that is still there keeps its tab, including a conflict;
- committed, rolled-back and committed-new-file tabs close;
- stage, unstage, unstage of a new file and `git add` switch the tab;
- a Staged tab whose file already had unstaged edits closes after a commit, and staging the rest of a partly staged file still switches.

**Verified (sandbox, Xvfb, git run from a shell beside the app):**
- **Setup.** Open tabs: a.txt (changes), b.txt (staged), c.txt (staged and changes, two tabs) and n.txt (untracked, shown).
- **`git add n.txt a.txt`:** the shown tab became "n.txt (staged)" in place, with "Last commit" vs "Staged". a.txt's tab moved to staged.
- **`git commit`:** every tab closed except c.txt (changes), which was shown next.
- **Restored tabs.** Relaunched with all five tabs saved: the stale ones closed at the first refresh and c.txt (changes) stayed.
- **Unsaved edits.** Typed "edited" on c.txt's right side and ran `git restore c.txt` before the save: the tab stayed with the edits and the banner.
  - "Keep mine (overwrite)" wrote them; status shows c.txt changed and the tab stays.
  - "Reload (drop my edits)" closed the tab, since nothing was left to show.

**Manual checks (Mac)**
- [ ] Open a changed file's diff from the Git tab and commit it: the tab closes, even while it's shown.
- [ ] Open a diff from Changes and stage the file: the tab becomes the staged diff (title "… (staged)"). Unstage it: it's back to "… (changes)".
- [ ] Open an Untracked file's diff and commit the file: the tab closes instead of showing the whole file as new.
- [ ] A file with staged and unstaged edits, both tabs open, commit: only the Changes tab remains.
- [ ] Rollback… a file with its diff open: the tab closes.
- [ ] Edit the right side of a side-by-side diff and roll the file back from Terminal within half a second: the tab stays with your edits and the "changed on disk" banner.
- [ ] Same with the one-column diff layout (Unified): tabs close and switch the same way.
- [ ] Quit with a stale diff tab saved, commit from Terminal, relaunch: the tab is gone.

## Diffs open at the first change (owner's request, 2026-12-07)

The owner asked that clicking a changed file show its changes, "ideally as if the result of first next change search". Before this, the side-by-side diff opened at the top of the file, so a change far down meant scrolling or pressing ⌄ first. There was a second oddity too: the first ⌄ went to the *second* change, because the view started out counting itself as on the first.

**How it works**
- A side-by-side diff (`SplitDiffView`) now scrolls to its first change when it opens, exactly as Next change does: three lines of context above it, both sides lined up. The first ⌄ then goes to the second change.
- The scroll waits for the editors' first layout, because the line height isn't known before that. Until then the view asks for another frame (`request_animation_frame`).
- **Only on open.** Reloads after git operations or saves keep your place, and so does showing a tab that is already open. A tab rebuilt as another kind (staged after staging, for example) is a new view, so it opens at its first change.
- The one-column diff already shows only the changed parts, starting with the first, so it is unchanged.

**Verified (sandbox, Xvfb):**
- long.txt (200 lines) with lines 120 and 170 changed. Clicking it in the Git tab opened the side-by-side diff showing lines 117–147, line 120 highlighted on both sides.
- ⌄ went to line 170.
- The Unified layout showed the two hunks from the top.

**Manual checks (Mac)**
- [ ] Click a file whose only change is far down: the diff opens on that change.
- [ ] ⌄ goes to the second change, ⌃ wraps to the last.
- [ ] Stage a hunk or edit the right side: the view stays where it is.
- [ ] Switch to another tab and back: the diff stays where you left it.

## Switch Project: the picked project comes to the front of a reopened window (owner's request, 2026-12-07)

The owner searched for a project in Switch Project and chose "Open the Whole Window". The window came back with another of its projects in front, the tab that had been shown when it closed, so they had to click their project's tab.

**Fix.** `windows::reopen_window` takes the project to put in front (`front`). The switcher's "Open the Whole Window" passes the project you picked (`SwitcherEvent::ReopenWindow { window, front }`). File ▸ Open Recent ▸ <window> and the Welcome window still pass none, so they bring the window back as it was. If every project of the closed window is already open elsewhere, the picked one is the one shown.

The switcher's other choices already put the project in front, so they are unchanged: Open in This Window, Add to "…", Open Just This Project and New Window each add it as the active tab and bring its window forward.

**Verified (sandbox, Xvfb).**
- **Setup:** a closed window with api-server and newproj, newproj in front. The proj window was open.
- **Steps:** Switch Project, typed "api", picked api-server, then Open the Whole Window (2 projects).
- **Result:** the new window "api-server, newproj" opened with api-server's tab in front.

**Manual checks (Mac)**
- [ ] Close a window with two projects while the second is shown. In another window, use Switch Project to find the first one and choose Open the Whole Window: it opens with the first project in front.
- [ ] File ▸ Open Recent ▸ that window: it comes back with the tab that was shown when it closed.

## Icons in the dropdown menus (owner's request, 2026-12-07)

The owner asked for "a cool icon for rollback (and maybe other dropdown menu elements)". Every action menu drawn by gpui-cn now has a Lucide icon on each row. gpui-cn sets aside an icon column for the whole menu as soon as one row has an icon, so a menu with only some icons looks unfinished.

**The icons, menu by menu**
- **Files tab right-click:**
  - Open (file-input), Mention in Claude (@);
  - New File (file-plus), New Folder (folder-plus), Rename (pencil-line);
  - Add to Git / Stage Changes (square-plus);
  - **Rollback… (undo-2, red).** It is the same curved arrow as the ↶ Rollback button above the Git tab's changed files, so the two read as one action;
  - Reveal in Finder (folder-open), Copy Path (copy), Copy Relative Path (clipboard-copy);
  - Move to Trash… (trash, red).
- **Session right-click:** Open (message-circle), Open in Split View (columns-2), Rename (pencil-line), Fork Session (git-fork), Stop (circle-stop), Copy Session ID (copy), Show Transcript in Finder (folder-open), Delete… (trash, red).
- **New Session's ⌄:** New Session in Worktree (git-branch-plus).
- **A project tab's menu:** Move to New Window (app-window), Move to Window ▸ (square-arrow-out-up-right), Rename Window (pencil-line), Close Project (×).
- **The session bar's ⋯ menu:**
  - Compact (fold-vertical), Rewind (rewind), Clear Conversation (brush-cleaning);
  - Context Usage (gauge), Plan Usage (chart-column), Status (info), Memory (brain), Create CLAUDE.md (file-pen), Recap (scroll-text), Export Conversation (file-output), Plan Mode (list-checks);
  - Side Question (message-circle-question-mark), Edit Session Buttons (settings-2);
  - your own buttons listed there have no icon.
- **Left plain:** the Recent commit messages list and Ask Claude's "To" picker are lists to choose from, not actions. The editor's right-click menu is a native macOS menu.

**Found on the way.** The app embeds only gpui-kit's default icons plus the list in `app_assets.rs`. An `IconName` that is in neither draws as nothing, with no error: the first try showed blank gaps for six of these. The 20 new icons are now in that list, each adding a few hundred bytes.

**Test:** `app_assets::tests::every_icon_the_app_uses_is_bundled` reads every `IconName::…` in the app's source and checks that the app's assets load it. With Trash taken out of the list it failed with `["Trash"]`.

**Verified (sandbox, Xvfb):** each menu above opened with every row's icon drawn:
- the Files right-click on a changed file;
- a session's right-click;
- a project tab's right-click;
- New Session's ⌄;
- the ⋯ menu of a running session.

**Manual checks (Mac)**
- [ ] Right-click a changed file in the Files tab: every row has an icon; Rollback… and Move to Trash… are red with red icons.
- [ ] The same for a session, a project tab, New Session's ⌄ and the session bar's ⋯.
- [ ] Light appearance: the icons are dark on the light menu.

## Tab menu: close others, to the left or right, all (owner's request, 2026-12-07)

The owner asked for tab management, "for example close to left, close to right, close all", for the editor tabs and the diff tabs.

**How it works.** Right-click any document tab (a file, a git diff, a commit, a pull request, a CI run…) for this menu, with icons:
- **Close**: the same as the tab's ×.
- **Close Other Tabs**, greyed out with one tab.
- **Close Tabs to the Left** / **Close Tabs to the Right**, greyed out at either end.
- **Close All Diff Tabs**: git file diffs, commits and compares. Greyed out when there are none.
- **Close All Tabs.**

**Details**
- **Only document tabs.** The Claude and Terminal tabs aren't document tabs, and none of these items touch them.
- **Which tab is shown.** When the shown tab is among those closed and the right-clicked one stays, the right-clicked one is shown. For example, Close Other Tabs on README leaves README showing.
- **Unsaved edits**:
  - what autosave can save is saved first, and those tabs close straight away, as with ×;
  - if one file has edits autosave can't save, the usual "Save changes to …?" question appears;
  - if several do, one question lists them all, with Cancel, Don't Save and Save All.
- **The split pane.** A tab shown in the split pane closes there too.

**Code.** `tab_menu.rs`:
- `pick(keys, at, which)` chooses the tabs;
- `ProjectWindow::doc_tab_menu` builds the menu;
- `close_docs` closes several tabs, with the one question.

The tab strip wraps each document tab in a `ContextMenu` with its own `MenuState`. The four new icons are in `app_assets.rs`, and the bundled-icon test covers them.

**Tests:** `tab_menu::tests`:
- each choice around the middle tab of five (file, diff, file, diff…);
- nothing to the left of the first tab or right of the last;
- commits and compares count as diff tabs, a merge doesn't.

**Verified (sandbox, Xvfb).** Tabs open: README.md, x.txt, x.txt (diff), y.txt, y.txt (diff).
- **Close Tabs to the Right** on x.txt (diff): README.md, x.txt and x.txt (changes) were left, and the diff stayed shown.
- **Close Other Tabs** on README.md, with the x.txt diff showing: only README.md was left, and it was shown. On the first tab, Close Tabs to the Left was greyed out.
- **Close All Tabs with unsaved edits** (autosave off, x.txt and y.txt edited):
  - the three clean tabs closed at once;
  - "Save changes to 2 files?" listed x.txt and y.txt;
  - Save All wrote both files, and every document tab closed.

**Manual checks (Mac)**
- [ ] Right-click a tab: the menu has the six items with icons; the right ones are greyed out on the first and last tab and with one tab.
- [ ] Close Tabs to the Left / Right and Close Other Tabs close the right tabs; the right-clicked tab is shown afterwards.
- [ ] Close All Diff Tabs closes git diffs and commits and leaves files open.
- [ ] With autosave off and two files edited, Close All Tabs asks once; Cancel keeps both, Don't Save closes them without saving.
- [ ] A tab shown in the split pane closes there too.

---

## Branches: a tidy list and a menu for each branch (owner's request, 2026-12-13)

The owner found the Branches tab unclear: names were cut off by three buttons on every row, only a small ● marked the current branch, and clicking a row switched to it with no warning. The owner chose to keep the list and tidy it, to open a menu on click (as IntelliJ IDEA's branch popup does), and which actions it offers.

**The list**
- Each row shows the full branch name, a **current** tag on the checked-out branch (which is also highlighted), ↑ commits to push and ↓ commits to pull against its upstream, **upstream gone** when the remote branch was deleted, and the last commit's age and subject.
- No buttons on the rows. A ⋯ at the end shows there is a menu. **Clicking or right-clicking a row opens the branch's menu** at the pointer; nothing happens until an item is chosen.
- New Branch… stays at the top, with a hint "Click a branch for its actions".

**The menu** (icons on every item)
- **Another local branch X:** Switch to X; New Branch from X…; Merge X into *current*; Rebase *current* onto X; Push X (or **Publish X** when it has no upstream or its upstream is gone; greyed out with nothing to push or no remote); Rename X…; Delete X… (red).
- **The current branch:** New Branch from it…; Push / Publish; Rename….
- **A remote branch origin/X:** Switch to X (a local branch tracking it); New Branch from origin/X…; Merge; Rebase; **Delete X on origin…** (red, asks first).

**What the actions do**
- **Switch takes uncommitted changes along.** Git carries them itself when it can. When the other branch changed the same files, they are saved in the stash, the switch is made, and they are put back ("Switched to X. Your uncommitted changes came along."). Where they clash with the other branch, the files are left under Conflicts with a "Switched to X, but some of your changes clash" notice (Merge… / Later), and the stash keeps a copy.
- **Merge X into current** (`git merge --no-edit --autostash`). When it's done, it asks **"Merged X into current — delete X?"** with Keep or Delete. A local branch is deleted with the safe `git branch -d`; a remote one is deleted on its remote. The offer is not made for long-lived branches (main, master, develop, development, trunk) or for the branch the current one tracks (that merge is a pull). If the current branch already had everything, it says so ("current already has X") and still offers to delete.
- **Rebase current onto X** (`git rebase --autostash`) gives a toast when it's done.
- **Conflicts.** A merge or rebase that stops at conflicts says so, explains that the uncommitted changes are put aside until it is finished or aborted, and shows Git ▸ Changes, where the amber bar has Abort and Commit Merge / Continue. If the uncommitted changes clash when put back, the usual clash notice appears.
- **Push / Publish another branch** pushes it to the branch it tracks (by name there, `X:Y` if different), or publishes it to origin (or the first remote) with `--set-upstream`. **Delete on origin** runs `git push origin --delete X`. Both run like Push, with progress, Cancel, the Git log and the Activity log.

**Code**
- `anveg_core::git`:
  - `Branch` has `ahead`, `behind` and `upstream_gone` (from `%(upstream:track)`);
  - `NetworkOp::PushBranch` / `DeleteRemoteBranch`;
  - `merge_branch`, `rebase_onto` → `Integrated` (Done, UpToDate, Stopped, ChangesClash);
  - `switch_keeping` → `Switched` (Done, Carried, Clashed);
  - `unmerged_paths` and `split_remote_branch` (longest remote name first).
- `anveg_app/src/git_panel/branches.rs` (new): the list, the menu (`actions(b)` decides the items), and the actions. The panel draws the menu through one `ContextMenu` around the list; the rows open it with `MenuState::open` at the pointer.
- `clash_prompt_for` gives the clash notice its wording for a switch, merge or rebase.
- Four icons were added to `app_assets.rs`: ArrowRightLeft, GitMerge, GitPullRequestArrow and CloudUpload. The bundled-icon test now also reads files in sub-folders; it caught them missing.

**Tests**
- `git::tests::branch_tracking_and_remote_names`: ahead/behind/gone parsing, `split_remote_branch` with a remote name containing "/", and the push / delete arguments.
- `git::tests::merging_and_rebasing_branches`: a merge keeps uncommitted changes; merging again is UpToDate; a conflicting merge stops with the file listed; a rebase.
- `git::tests::switching_takes_changes_along`: Done, Carried (stash emptied, the other branch's change and yours both in the file), and Clashed.
- `branches::tests::menus_and_delete_offers`: the items for current, local and remote branches; push / publish; when deleting is offered.

**Verified (sandbox, Xvfb)**, in a repository on feature-x with an edited src/main.rs and untracked files:
- The list showed full names (bugfix/login, release/1.2, topic/search), "current ↑1" on feature-x, and ⋯ on each row. Clicking topic/search opened its menu at the pointer, with every icon drawn.
- **Merge topic/search into feature-x**: fast-forwarded (↑2), src/main.rs still edited; "Merged topic/search into feature-x" offered Delete, which ran `git branch -d topic/search`.
- **Switch to main** (main changed the same lines of src/main.rs): on main, src/main.rs conflicted, the stash kept "Anveg: your changes while switching to main", and the notice read "Switched to main, but some of your changes clash".
- **Merge clash into feature-x** (both changed README.md): stopped with README.md under Conflicts and the Merging bar shown. Abort put src/main.rs back as edited.
- **Publish bugfix/login**: `git push --set-upstream origin bugfix/login`; origin/bugfix/login appeared under Remote.
- **Right-click origin/bugfix/login ▸ Delete bugfix/login on origin…**: after the question, the branch was gone from the remote and the local branch showed "upstream gone". (The toast then said "sent 0 commits"; it now says "Deleted bugfix/login on origin.")
- **Switch to remote-only** from origin/remote-only: a local remote-only branch tracking it was created and checked out.

**Manual checks (Mac)**
- [ ] Git ▸ Branches: full names, "current" on the checked-out branch, ↑/↓ counts, ⋯ on each row.
- [ ] Clicking a row and right-clicking it both open its menu at the pointer; Esc or clicking elsewhere closes it, and nothing has changed.
- [ ] Switch to another branch with an edited file the other branch also changed: you arrive with your edit (or a clash notice if the same lines changed).
- [ ] Merge a finished feature branch: it's merged, and "delete it?" deletes it; merging main into a branch doesn't offer to delete main.
- [ ] Merge a conflicting branch: the notice, the amber bar, and Abort brings your uncommitted changes back.
- [ ] Rebase onto main: a toast says it's done.
- [ ] Publish a new local branch; Push greys out when it has nothing to push.
- [ ] Delete a branch on origin from the Remote list: it asks first, then the branch is gone from GitHub.

---

## Toolbar commands: the command is checked and completed as you type (owner's request, 2026-12-13)

The owner asked that Toolbar Commands check that a command actually exists, and offer completions.

**Checking.** Under each command field, a line says what each program of the command is:
- builtins, programs on the login shell's PATH (`make → /usr/bin/make`), and files in the project (`./scripts/deploy.sh (in the project)`) get one muted line with a ✓;
- a name not on PATH is looked up in the user's interactive login shell (`command -v`), so aliases and functions from its startup files are recognised (`alias ll='ls -la'`). Until the shell answers, it says "Looking for … in your shell…";
- problems show in red with a warning icon:
  - "No command named “mkae” was found. Did you mean make?" with a **Use make** button that puts the right name in;
  - a path that doesn't exist;
  - a folder, or a file not marked executable (chmod +x).

Every program of the line is checked: those after `&&`, `||`, `;`, `|` and `&`, after `VAR=value` prefixes, and after `sudo`, `time`, `env`, `nohup` and the like. Quoted text and redirections are understood. Words with `$…` or backquotes are not checked. A warning doesn't stop the command from being saved or run.

**Completing.** While the command field has focus, a list under it offers completions for the word before the cursor (when the cursor is at the end):
- **the program:** builtins and the programs on the PATH that start with what was typed, shortest first, each with its folder;
- **a path** (`./`, `../`, `~/`, or with a `/`): files and folders in the project; a folder is completed with `/` so its contents come next. Hidden ones only when a dot is typed;
- **arguments:**
  - `npm run` / `bun run` / `yarn` / `pnpm` → package.json scripts with what each runs;
  - `make` → Makefile targets: after the first target, more only once a letter is typed, and none already given;
  - `just` → justfile recipes;
  - `cargo`, `git`, `go`, `swift`, `npm`, `bun`, `yarn`, `pnpm` → their common subcommands, each with a short description;
  - a file after `>`.

**Keys.** ↑/↓ choose, Tab or ↩ complete, Esc closes. A click also completes. Choosing a program or subcommand adds a space and shows what can come next: `make ` lists the targets, `npm run ` the scripts. With the list closed, ↩ saves the field as before.

**Code**
- `anveg_core::shell_command` (new):
  - `split` and `programs` read a command line;
  - `check(program, &Index)` → `Found` (Builtin, OnPath, File, NotExecutable, NoSuchFile, or Missing with the closest name: one edit for names of 4 letters or fewer, two for longer, swaps counted as one);
  - `complete(line, &Index)`;
  - `Index::build` collects the PATH's executables, package.json scripts (sorted by name), Makefile targets and justfile recipes;
  - `shell_knows` asks the shell, passing the name as an argument, never inside the script.
- `commands_view.rs`:
  - the index is built in the background when the tab opens, and again when a command field gets focus and the index is more than 15 s old;
  - checking and completing run in the background on each change, and the newest result wins;
  - a shell lookup runs 0.7 s after typing stops on a name, once per name;
  - the keys are taken with `capture_action` (MoveUp, MoveDown, IndentInline, Enter, Escape) only while the list is open;
  - the list is drawn with `deferred(anchored())`, so it sits above the rows below.

**Tests** (`shell_command::tests`):
- the programs of lines with `&&`, pipes, `;`, `&`, `sudo -E`, `time`, `2>&1`, `VAR=1`, quotes, `$EDITOR` and subshells;
- checks: builtin, on PATH, a project script, a non-executable file, a missing file, typos (carg → cargo, cagro → cargo, gti → git), and an unknown name;
- Makefile, justfile and package.json parsing;
- completions: programs (with builtins), subcommands, scripts with details, make targets (not again after one; not one already given), just recipes, paths (folders, hidden files, after `>`), nothing inside quotes;
- asking `/bin/sh`: `sh` is known, an unknown name isn't, and `x; touch pwned` runs nothing.

**Verified (sandbox, Xvfb)**, with a test project that has a Makefile, a package.json and `scripts/deploy.sh`:
- **On opening:** "echo building; sleep 20; echo done" showed "✓ echo (shell builtin) · sleep → /usr/bin/sleep".
- **Typing `ma`** listed man, make, mawk… with their folders. ↓ then Tab gave `make `, and the targets appeared at once (all, build, test, lint). Clicking `test` gave `make test`, which was saved to projects.json.
- **`mkae test`** showed "No command named “mkae” was found. Did you mean make?". **Use make** fixed it, and the check line then read "make → /usr/bin/make".
- **`ll && ./scr`**, with `alias ll='ls -la'` in the test home's .bash_profile:
  - `./scripts/` was offered; ↩ took it and `./scripts/deploy.sh` was offered next; Tab took it;
  - the line read "✓ alias ll='ls -la' · ./scripts/deploy.sh (in the project)".
- **`npm run `** listed dev, build and preview with "vite", "vite build" and "vite preview". (They then came in the file's order; they are now sorted by name, as the full build's JSON parser keeps the file's order and the core tests' doesn't.)

**Manual checks (Mac)**
- [ ] Toolbar Commands: each existing command shows where its programs are (e.g. `cargo → ~/.cargo/bin/cargo`, with your zsh PATH).
- [ ] Type `carg`: "Did you mean cargo?" appears once you stop typing, and Use cargo fixes it.
- [ ] An alias or function from ~/.zshrc is recognised (after a moment).
- [ ] Typing `car` offers cargo; Tab, then the cargo subcommands; ↩ completes; Esc closes; ↩ with the list closed saves the field.
- [ ] `npm run ` lists the package.json scripts, and `make ` the Makefile targets.
- [ ] `./` lists the project's files; choosing a folder lists its contents next.
- [ ] The list draws over the next command's row, not under it.

## Toolbar commands: run in the background

Each command in Toolbar Commands has a new switch, **Run in the background**. When it is on, running the command (by its button, its shortcut or Run) doesn't bring its terminal tab to the front: you stay on Claude, a file or whatever else is showing. The command still runs in its own terminal tab, so its output is there whenever you want it.
- The toolbar button shows a spinner while it runs (hover: "Build is running in the background: its terminal tab has the output.").
- A notice says "Build is running in the background…" when it starts, or "Restarting Build in the background." if it was still running, and "Build has finished. Its terminal tab has the output." when the shell is back at its prompt.
- It is off by default and saved with each command (`background` in projects.json; older files load as off).

The command's switches now sit together on an **Options** line (Show in toolbar, New terminal each time, Run in the background), with Run, ↑, ↓ and Delete on a line of their own below, so the row no longer wraps awkwardly.

**Code**
- `ProjectCommand.background` (`#[serde(default)]`).
- `run_project_command`: for a background command, the tab isn't switched, and the terminal view is only made visible if it is the one already showing.
- `watch_background_run` polls the terminal's `is_busy` every 0.5 s. A run counts as finished once the terminal has been seen busy and is idle again, or is idle after 2 s (for very quick commands). The watch is kept in `ProjectWindow::background_runs`, which drives the spinner.

**Tests**: `project_commands_round_trip_with_defaults` checks that an older entry loads with `background` off.

**Verified (sandbox, Xvfb)**, with Build = `echo building; sleep 5; echo done`:
- The switch saved `"background": true` to projects.json.
- On the Claude tab, clicking Build left the Claude tab showing, showed the spinner on the Build button and the "running in the background" notice. About 5 s later the notice read "Build has finished…" and the spinner was gone.
- The Build tab held "building / done".
- Hello (switch off) still brought its terminal tab to the front.

**Manual checks (Mac)**
- [ ] Turn on Run in the background for a command; run it from its button and from its ⌘ shortcut while on the Claude tab: the Claude tab stays, the button spins, and the finished notice appears.
- [ ] Run it again while it's still running: "Restarting … in the background", and only one finished notice at the end.
- [ ] Its terminal tab has the output; a command with the switch off still comes to the front.
- [ ] The Options line wraps neatly in a narrow window.

## Top bar: tabs and toolbar commands kept apart

With many tabs open, the last tab ran straight into the toolbar command buttons. Both were the same plain buttons, so it wasn't clear where the tabs stopped and the commands began. Now:
- **Commands are a group of their own:** after a thin divider, in an outlined box (Build, Hello… and the ⚙ that opens Toolbar Commands), with Split after it. With no commands in the toolbar, only the ⚙ shows, with no box.
- **Each tab is one piece:** its name and its × sit together in one chip. The shown tab is filled and in medium weight; the others are dimmer and light up on hover. Tab text is the buttons' size (13 px), so everything lines up.
- **Cut-off tabs fade out:** when tabs are scrolled out of sight, the strip fades at that edge (left, right or both), so a half-visible tab no longer butts against the divider.

**Code**
- `panes.rs`:
  - `tab_chip()` builds a tab (a stateful div that takes the click). The × buttons stop propagation, so closing a tab doesn't first show it.
  - `render_tab_strip` puts the strip in a relative box with gradient overlays (`linear_gradient` to the window background), shown from `tab_scroll`'s offset and maximum offset.
  - The order of the strip's children is unchanged, so `show_current` still scrolls the shown tab into view.
- `workspace_ui.rs`: `render_command_buttons` outlines the group when at least one command is in the toolbar.

**Verified (sandbox, Xvfb)**, in dark and light themes, with four diff tabs and Toolbar Commands open:
- the strip scrolled to the shown tab with a fade on the left;
- after scrolling back, the fade was on the right;
- the divider and the outlined group sat between the tabs and Build;
- clicking http.rs showed it, and button.rs's × closed that tab without switching to it.

**Manual checks (Mac)**
- [ ] With many tabs open, the tabs fade before the divider and never touch the command buttons, in both light and dark.
- [ ] Clicking a tab shows it; its × closes it; right-click still opens the tab menu; dragging a file tab onto a pane still works.
- [ ] The command buttons still run, show their spinner when running in the background, and the ⚙ opens Toolbar Commands.
- [ ] Scrolling the strip sideways (trackpad) moves the fades with it.

## Markdown preview: selecting the first letter of a wrapped row

In the Markdown preview, dragging over a word that starts a wrapped row (e.g. "Monero" at the start of a line) left out its first letter. Double-clicking the word worked.

**Cause.** The bug was in the rich-text component (gpui-base 0.8.1), not the app. GPUI reports the index at a soft wrap as the end of the row before. The selection code took that as where the row's first character is drawn, so a drag on that row never covered it. A selection starting there also painted a sliver at the end of the row above.

**Fix.** gpui-base 0.8.1 is now vendored in `vendor/gpui-base` with a small patch, and used through `[patch.crates-io]`.
- The patch is `char_start_position`, which places that character at the start of its own row. It is used for selection, Copy and painting.
- Details and how to remove the patch are in `vendor/gpui-base/PATCHED.md`. gpui-base 1.0.0 has rewritten this code, so the copy can go when gpui-kit is upgraded.
- The vendored crate is excluded from the workspace, so the five gates don't run over its code.
- Apache-2.0; added to THIRD_PARTY.md.

**Tests.** `wrapped_row_selection_tests` in the vendored crate uses a stand-in layout that reports wrap indices the way GPUI does:
- a drag from left of the wrapped row's first letter selects it (in both directions);
- starting past the middle of that letter leaves it out;
- the first row is unchanged;
- a newline stays at the end of its row.

Without the patch, the drag test fails with 6..7 for 5..7, which is the reported bug. All 1495 of the crate's tests pass with the patch.

**Verified (sandbox, Xvfb)**, previewing a long paragraph with the reported text:
- Before the patch, dragging from left of "anything," (first word of row 2) selected "nything,".
- After it, the drag selects "anything,".
- A drag from the start of row 3 into row 4 paints from the row's left edge, with nothing on the row above, and Copy gives "addressable niche. However, …".

**Manual checks (Mac)**
- [ ] In a Markdown preview, drag over the first word of a wrapped row starting just left of it: the first letter is selected (and copied with ⌘C).
- [ ] Dragging from the end of one row into the next still selects across rows as before.
- [ ] Selection in Claude's chat text (other rich text) still behaves.

## Find (⌘F and Edit ▸ Find)

⌘F and Edit ▸ Find did nothing. There were four separate causes.

1. **Wired to the session filter.** ⌘F and the menu item ran Filter Sessions, which focuses the filter field on the Sessions sidebar tab. With the Files or Git tab shown, that field isn't drawn, so nothing happened. A file's own Find bar only opened from the editor's ⌘F binding, and only while the editor had focus.
2. **Focus fell out of the window.** After some clicks no shortcut or menu item worked at all, not only Find:
   - gpui-cn's `Root` tracks a focus handle on the window surface. A click that nothing inside claimed (blank space, a label) moved focus there, outside the project window's action handlers.
   - When a file finished loading, focus stayed on the "Opening…" placeholder's handle, which was no longer drawn.
   - With the Files or Git tab shown, `focus_main` focused the session list, which isn't drawn then.
3. **The Find bar dropped letters.** Typing "beta" slowly left only "t" or "ta". This was a gpui-base bug (see below).
4. **Terminals and Claude sessions have no Find.** gpui-cn's terminal exposes only the visible screen: no scrollback, range selection or scroll to a row. Find there needs gpui-cn to add that.

**Changes**
- New `Find` action on ⌘F and Edit ▸ Find. `find_here` opens the Find bar in the focused file, diff or merge tab, or else in the shown one:
  - a side-by-side diff searches the working (right) side; a merge searches the result;
  - a Markdown preview switches to the source first;
  - elsewhere a notice says Find isn't available there and points to ⇧⌘F.
- Filter Sessions moved to ⌥⌘F (Edit menu too). It now shows the Sessions tab before focusing the filter.
- The project window's root tracks a fallback focus handle, so clicks on blank space keep focus inside it. `focus_main` uses that handle when the session list isn't shown.
- The editor focuses its text once loaded if its placeholder had focus. `focus_main` re-asks the view for its handle on the next frame instead of keeping the placeholder's.
- **gpui-base patch 2** (`vendor/gpui-base`, `set_search_query`): changing the query no longer moves the search session's `anchor_offset`. gpui-component's Find panel took the moved anchor as search being opened again and selected the whole query, so the next key replaced it. Test `test_typing_a_query_keeps_the_sessions_anchor` fails without the patch. Details in `vendor/gpui-base/PATCHED.md`.

**Not changed.** Inside a focused editor, ⇧⌘F still opens the editor's Replace (gpui-base binds it in the editor's context, which wins over Find in Files). Find in Files works from anywhere else, from the Edit menu, or from the Files toolbar.

**Verified (sandbox, Xvfb)**, with Find temporarily also on ⌥F, since Super shortcuts don't reach the app under Xvfb:
- clicking blank space on the session start screen, then Find: the terminal notice appeared (shortcuts still worked);
- opening a file from the Files tree, then Find, then typing b, e, t slowly: the Find bar read "bet", 1/1 match;
- a Markdown file in preview, then Find: it switched to the source with the Find bar open; "more" typed slowly found 1/1;
- Filter Sessions from the Files tab: the Sessions tab showed with the filter focused, and "hel" filtered the list.

**Manual checks (Mac)**
- [ ] ⌘F in a file opens its Find bar with the selection as the query; typing a word slowly keeps every letter; Enter and the arrows move between matches.
- [ ] Edit ▸ Find does the same, also right after clicking blank space in the window or a sidebar label.
- [ ] ⌘F in a side-by-side diff searches the right side; in a merge, the middle; in a Markdown preview, it switches to the source.
- [ ] ⌘F in a terminal or Claude tab shows the "isn't available" notice.
- [ ] ⌥⌘F (and Edit ▸ Filter Sessions) shows the Sessions tab and focuses the filter.
- [ ] After opening a file from the Files tree, ⌘S, ⌘W and the other shortcuts work without clicking into the file first.

## ⇧⌘F inside an editor, and Find not moving the text

Two requests: ⇧⌘F should open Find in Files even inside an editor, and ⌘F shouldn't move the text until you type or search.

**⇧⌘F.** gpui-base binds ⇧⌘F to its Replace in its own "Input" key context. That context is deeper than our window-wide binding, so inside an editor ⇧⌘F opened the editor's Replace.
- We now also bind ⇧⌘F to Find in Files in the "Input" context. It is bound after gpui-kit's own bindings, and among bindings in the same context the later one wins.
- Replace moves to ⌘R (as in IntelliJ IDEA) and gets an Edit ▸ Replace menu item. It goes through the same `find_here` as Find, now with a `replace` flag, so it also works when focus isn't in the editor.

**The text moving.** The Find bar sits above the editor and makes it shorter from the top, so every line moved down by the bar's height and back up when it closed. Neither ⌘F nor opening the bar scrolls to the caret: in Xvfb, scrolling away from the caret (with the wheel, after a click, with focus elsewhere, with a saved query or with a selected word) and pressing Find always kept the same line at the top of the view.
- Fix: **gpui-base patch 3** (`TextElement::prepaint`). When only the viewport's top edge moved, the editor scrolls by the same amount, so the text stays where it was on screen. The top lines go under the bar while it's open, as with a floating find widget.
- A file shorter than the view can't scroll, so its text still moves down. Nothing is hidden then.
- Test: `a_bar_above_the_editor_leaves_the_text_in_place`, which fails without the patch. All 1497 tests in the crate pass. Details in `vendor/gpui-base/PATCHED.md`.

**Verified (sandbox, Xvfb)**, with temporary stand-in keys, since ⌘ shortcuts don't reach the app under Xvfb:
- In a 300-line file scrolled to line 46 with the caret on line 58, Find: line 58 stayed at the same place on screen, and lines 46–47 went under the bar. Closing the bar put them back. Replace (the taller bar) did the same.
- ⌃H, which gpui-base binds to Replace in an editor on Linux, was bound to Find in Files the same way as ⇧⌘F. With the caret in the editor it opened Find in Files, so our later binding wins in the editor's context.
- In a short side-by-side diff, Find opened on the working side. The text moved down, since it can't scroll.

**Manual checks (Mac)**
- [ ] With the caret in a file, ⇧⌘F opens Find in Files (also from the Find bar's field).
- [ ] ⌘R and Edit ▸ Replace open the Find bar with the replace field, in a file, a diff's working side and a merge result.
- [ ] In a long, scrolled file, ⌘F doesn't move the text, whether the caret is in view or not. Typing a query, Enter and the arrows still jump to matches, and Esc leaves the text where it was.
- [ ] In a long side-by-side diff, Find on one side doesn't throw the two sides out of line.
- [ ] Banners above an editor (file changed on disk) don't move the text either.

## Tooltips in the editor's Find bar

The Find bar's buttons (match case, replace, previous, next, close) had no tooltips, though the Find in Files popup's did.

**Cause.** The Find bar comes from gpui-component. Its buttons had no tooltip text, and that wasn't the only problem: gpui-component shows tooltips only through its own window state, a plugin this app doesn't install, because gpui-cn's plugin draws the window's overlays. So every gpui-component tooltip in the app was dropped silently. The Find in Files popup uses gpui-cn's buttons, whose tooltips go to gpui-cn's overlay.

**Fix.** gpui-component 0.8.1 is now vendored too, in `vendor/gpui-component`, with a small patch (details in its `PATCHED.md`):
- `set_tooltip_overlay_fallback` lets gpui-component send tooltips to another overlay of the same gpui-base type when its own window state is missing. At start, the app points it at gpui-cn's overlay (`tooltip_guard.rs`). That overlay is the one the app's tooltip guard already watches, so the guard covers these tooltips too.
- The Find bar's buttons get tooltips: Match case, Replace (⌘R), Previous match (⇧↩), Next match (↩) and Close (Esc).
- Apache-2.0, like gpui-base; added to THIRD_PARTY.md.

**Verified (sandbox, Xvfb).** In a file's Find bar, hovering showed "Match case", "Replace (⌘R)" and "Close (Esc)" in the app's tooltip style, and clicking the match-case button hid its tooltip.

**Manual checks (Mac)**
- [ ] Hovering each button in a file's Find bar shows its tooltip, in light and dark.
- [ ] Clicking a button hides its tooltip until the pointer moves away; closing the bar with × doesn't leave a tooltip behind.
- [ ] Other tooltips (toolbar, Find in Files, tabs) still behave as before.

## Two tab rows: sessions and terminals above, files below

The Claude, terminal and file tabs and the toolbar commands shared one row. With a few files open, the Claude and Terminal tabs scrolled out of sight on the left, and the row was hard to read. The owner chose two rows (option "Two rows (Recommended)" of three offered: two rows; one row with the sessions pinned; two rows with the commands on the file row).

**Done**
- **Top row** (in the title bar, beside the sidebar's tabs): Claude, the terminals and "+", then the toolbar commands and Split, as before. It scrolls on its own if there are many terminals.
- **File row** below it, shown only while a file, diff, commit, pull request or CI run is open:
  - its tabs scroll on their own, with the same edge fades;
  - each tab has an icon by type (the file's type, a diff icon for changes, a page otherwise);
  - a ⌄ at the end lists every open tab, with the shown one ticked, then Close All Tabs. Picking one shows it and scrolls the row to it.
- Right-click, dragging a tab onto a pane, the ● for unsaved edits and the × are unchanged.
- Only one tab is highlighted across both rows: the one shown.

**Code**
- `panes.rs`: `render_tab_strip` now builds the top row only, and the new `render_doc_strip` builds the file row. The shared `with_fades` helper draws the fades for both. The file row goes between the title bar and the banner.
- `project_window.rs`: a `doc_scroll` handle and an `open_files_menu` menu state. `show_current` scrolls the row that holds the shown tab.
- `tab_menu.rs`: `doc_icon` and `open_files_menu`.

**Verified (sandbox, Xvfb)**
- With 8 files and 2 terminals open, Claude, Terminal 1 and Terminal 2 stayed in the top row, and the files scrolled in theirs with a fade.
- The ⌄ list showed all 8 with icons, the shown one ticked. Picking build.sh showed it and scrolled the row back to the start.
- Clicking Claude showed the start screen with the file row still there.
- Diff tabs (main.rs changes, http.rs new) showed the diff icon, in the light theme.

**Manual checks (Mac)**
- [ ] With many files open, Claude and the terminals stay visible; ⌘T, ⌘1…9 and ⇧⌘[ / ] still switch.
- [ ] The file row appears with the first open file and goes away with the last one closed.
- [ ] The ⌄ list shows every tab; choosing one shows it; Close All Tabs asks about unsaved edits as before.
- [ ] Right-click on a file tab, dragging it onto a pane, and the trackpad's sideways scroll on both rows still work.
- [ ] In the split view, the rows still belong to the main pane as before.

## Terminals: ⌘K clears, and a right-click menu

The owner asked for ⌘K to clear the terminal, and for a right-click menu with copy, paste and clear.

**Done**
- **⌘K** clears the screen and the scrollback in every terminal (the Claude tab and the shells), as Ghostty's ⌘K does:
  - at a shell prompt, the prompt and anything typed are drawn again at the top;
  - while a program runs, its current line moves to the top and the lines above it go;
  - on a full-screen program's screen (vim, less), nothing happens.
- **Right-click** in a terminal opens a menu: Copy (only when text is selected), Paste and Clear, each with its shortcut. The selection stays while the menu is open. The menu opens even under a program that reports the mouse: such a program no longer gets right clicks.
- gpui-cn's Clear only sent ^L, which left the scrollback, and nothing public could erase it. So gpui-cn 0.9.0 is now vendored and patched (`vendor/gpui-cn`, `PATCHED.md`; Apache-2.0 with the MIT Muxy portions, as before; THIRD_PARTY.md updated).

**Code**
- `vendor/gpui-cn`: `TerminalInput::ClearScreen`, handled in `Core::input`, with three tests; `TerminalState::clear_screen`. The `Clear` action calls it.
- `crates/anveg_term/src/lib.rs`: ⌘K bound to `Clear`; the menu (`ContextMenu` around the terminal, `menu_entries`); right-click passthrough off; `TerminalView::clear`.
- `crates/anveg_app/src/app_assets.rs`: the ClipboardPaste icon.

**Verified (sandbox, Xvfb; a temporary ⌥K stood in for ⌘K, which doesn't reach the app there)**
- After 80 lines of output, with three lines selected, right-click showed Copy, Paste and Clear with their shortcuts, and the selection stayed.
- Copy, then Paste from the menu, put the three lines on the shell's command line (as a bracketed paste). With nothing selected, Copy was greyed out.
- Clear from the menu at the prompt: the screen emptied, the prompt came back at the top with the pasted text, and scrolling up showed no older lines.
- The shortcut while `cat` ran, with "typing" entered: "typing" moved to the top row with the cursor after it, and the scrollback was empty.
- The vendored crate's 256 tests pass, including the three new ones.

**Manual checks (Mac)**
- [ ] ⌘K in a shell tab after some output: the prompt is at the top and nothing is left above it when scrolling up.
- [ ] ⌘K in the Claude tab while Claude Code runs: the screen clears and Claude Code goes on drawing below (as in Ghostty).
- [ ] ⌘K in vim or less does nothing.
- [ ] Right-click with and without a selection: Copy is enabled only with one; Paste pastes; Clear clears; the menu shows ⌘C, ⌘V and ⌘K.
- [ ] Right-click opens the menu in a program that uses the mouse (for example `htop`, or vim with `:set mouse=a`).
- [ ] ⌃-click (the Mac's other right click) opens the menu too.

## Show History of a file or folder, and Get a revision

The owner asked for a file's git history, "and also ability to retrieve that history into current file (without changing anything in git) it should work both for files and for folders".

**Done**
- **Show History** opens from:
  - the Files tab's right-click menu (any file or folder in a repository, the project folder too);
  - a file's tab, its diff tab or its merge tab (right-click);
  - the editor's right-click menu.
- **The History tab:**
  - The commits that changed the file or folder are listed on the left, newest first (up to 1000). Each row shows the subject, short hash, author and age, plus "renamed from …", "added" or "deleted" for a file, or how many files changed for a folder.
  - A file's history follows renames.
  - The selected commit's change to that file or folder is shown on the right, in the usual diff view; the Split / Unified switch works.
  - ↑ ↓ Home End move through the list.
  - Whole Commit opens everything that commit changed.
  - Right-click a row for Get This Revision…, Show Whole Commit and Copy Commit Hash.
  - The list reloads when HEAD moves (a commit, a pull, a switch).
- **Get…** puts the file or folder on disk as it was in the chosen commit:
  - Nothing in git changes: the index, the branch and the history stay as they are, so the result shows as changes to commit or roll back.
  - For a folder, the files from then are written or brought back, and files in git now that weren't there then are removed. Files not in git are left alone.
  - For a file renamed since, that commit's content goes into the file under its current name.
  - It asks first. For a file the question names it; for a folder it lists what is changed, brought back and removed (8 names per group, then a count). When nothing would change, a notice says so.
  - A copy of every file overwritten or removed goes to the Trash first, in a folder named "Before getting … from …".
  - Open editors are saved first, so a pending autosave can't land on top. An editor showing a file that Get changed reloads it, as for any change on disk.
  - Get is greyed out on a commit that deleted the file.

**Code**
- `anveg_core::git`:
  - `path_log` (`git log --name-status`, `--follow -M` for a file) and `parse_path_log`;
  - `commit_diff_paths`;
  - `revision_plan` (`git diff --name-status <commit> -- path`, with a content check for files on disk that git doesn't track now);
  - `get_revision`: `git restore --source=<commit> --worktree`, which doesn't touch the index, or the blob through `cat-file --filters` when the file had another name then;
  - `PathCommit`, `PathChange`, `RevisionPlan`.
  - Three tests: following a rename, getting a folder without touching the index or HEAD, getting a file from before a rename.
- `history_view.rs` (new): the view, the question and the notice (three tests).
- `DocKey::History`, `DiffSource::CommitPaths`, and the `ShowHistory` / `GetRevision` workspace events. `ProjectWindow::show_history` finds the innermost repository; `get_revision` saves the editors, then runs it in the background.
- Menus: `files_panel.rs`, `tab_menu.rs`, `ask_claude::code_menu` (new `ShowFileHistory` action). Icons: FileClock, FolderClock, ArchiveRestore, GitCommitHorizontal, Hash.

**Verified (sandbox, Xvfb, test repo with 10 commits)**
- Files ▸ README.md ▸ Show History listed its 3 commits ("added" on the first), with the selected commit's change to README.md.
- Get on "Initial commit": the question named the file and the commit. After Get, README.md had its first content, showed as M in Files and in the Git tab's count, and the index and HEAD were unchanged. A copy was in the Trash, and the notice said what was done.
- Files ▸ docs ▸ Show History listed 3 commits with "1 file" each. Get on the first commit listed "Changed: docs/notes.txt" and "Removed…: docs/guides/intro.md". After it, notes.txt was back to its first version and intro.md was gone (and its empty folder with it); the index was unchanged.
- Show History from the editor's right-click and from a file tab's right-click opened the same tab. The row menu showed its three items; ↑ moved the selection and the diff.

**Manual checks (Mac)**
- [ ] Show History from the Files tab (file, folder, project folder), a file tab and the editor's right-click.
- [ ] A file renamed in the past: the rows before the rename show it under its old name, and the diff shows the rename. Get from before the rename writes the current file.
- [ ] Get on a file with unsaved edits open in an editor: the edits are saved first, the file then shows the old content, and the saved version is in the Trash.
- [ ] Get on a folder: what is changed, brought back and removed matches the question; files not in git stay; `git status` shows the changes and `git diff --cached` is as before.
- [ ] After a commit, the History tab's list gains the new commit.
- [ ] Copy Commit Hash, Whole Commit, and the Split / Unified switch in the History tab.

---

## Blame in the line-number gutter (2026-12-21)

The owner asked for blame next to the line numbers. Plan agreed first: author and relative age, off by default with a right-click toggle, click opens History at that commit.

**Done**
- Right-click in a file ▸ **Show Blame** / **Hide Blame**, per tab, off by default.
- Before each line number: the author (10 characters, cut with "…") and the age ("3 wk ago", "2 yr ago"), in the line number's colour, so the current line's is brighter. The text is on the first line of each run of lines from one commit; the bar is on every line.
- The bar at the gutter's edge is blue, solid for changes from the last week, fading (by the log of the age) to faint at two years. Lines changed here or in the working tree say "Not committed", with a grey bar.
- Hover a label: a card with the author, the local date and time, the whole commit message (12 lines at most), the short hash and "Click to show in History".
- Click a label: the file's History tab opens (or comes forward) with that commit selected and its diff shown. A commit older than the list's 1,000 rows gets a notice instead.
- Blame runs on the editor's text, saved or not (`git blame --contents -`, with the file's line endings and final newline), so labels follow edits: it runs again 0.4 s after typing stops, a newer run replacing an older one. It also runs again after each git refresh (a commit, a pull, a switch).
- Not for: files git doesn't track ("No blame: x isn't committed yet."), files outside a repository, a repository without commits, binary and non-UTF-8 files, files over the editor's size limit or over 20,000 lines. Each says why in a notice. A later failure (the file deleted meanwhile) keeps the labels showing.
- `relative` times past a year now read "N yr ago" (they read "13 mo ago" before), everywhere they're used.

**Code**
- gpui-base patch 4 (`vendor/gpui-base/PATCHED.md`): `GutterLabels` / `GutterLabel`, `set_gutter_labels`, `gutter_label_at`, the column in layout and paint. Test `gutter_labels_widen_the_gutter_and_hit_by_line`; all 1498 crate tests pass.
- `anveg_core::git`: `Git::blame` (`--porcelain --contents -`, then the commits' whole messages in one `git log --no-walk --stdin`), `parse_blame`, `Blame`, `BlameCommit`. Test `blame_reads_the_editors_text` (edited and added lines are uncommitted, the rest keep their commits; an untracked file fails).
- `anveg_core::time`: `date_time_label` / `local_date_time_label`, and the year bucket in `relative` (tests updated).
- `blame.rs` (new): label text, bar colour, the hover card, error wording (three tests).
- `editor_view.rs`: `toggle_blame`, `run_blame`, `blame_done`, hover and click on a wrapper around the editor (`capture_any_mouse_down` stops the click reaching the editor only when it lands on a label), `git_changed`. New `ToggleBlame` action; `code_menu` takes `blame: Option<bool>` in place of `history: bool`.
- `history_view.rs`: `select_sha`, now or once the list loads. New `WorkspaceEvent::ShowHistoryAt`; `ProjectWindow::show_history` takes the commit; `reload_git_docs` tells editors.

**Verified (sandbox, Xvfb, test repo)**
- src/main.rs (4 commits and an uncommitted line) ▸ Show Blame: each run of lines had "T  3 wk ago" on its first line, matching `git blame`; the last line said "Not committed". The menu then said Hide Blame, and Hide Blame removed the column.
- Hovering line 4 showed "T · Nov 26, 2026 at 2:14am", "Tweak the totals", "3397730 · Click to show in History".
- Clicking line 10's label opened History: main.rs with "Add the logs panel" selected and its diff. With that tab open, clicking line 1's label selected "Initial commit".
- Typing a new first line: after a moment it said "Not committed" and every other label moved down with its line.
- A commit made in a terminal: the labels on the committed lines changed to "Blamer  just now" with a solid bar.
- Show Blame on an untracked file: the notice "No blame: http.rs isn't committed yet.", and no column.

**Manual checks (Mac)**
- [ ] Show Blame on a file with a long history: labels line up with the numbers, the column doesn't cover text, scrolling keeps them in step.
- [ ] Soft wrap on: a wrapped line has its label on its first row only. Folding a block hides its lines' labels.
- [ ] Hover card near the window's right and bottom edges stays on screen; it goes away when the mouse leaves the gutter.
- [ ] Clicking a label opens History at that commit; clicking a "Not committed" label does nothing; clicking line numbers and fold arrows still works as before.
- [ ] Type, paste and undo: labels catch up a moment later. Commit from the Git tab: the lines become committed.
- [ ] A CRLF file and a file without a final newline: unchanged lines keep their commits (not "Not committed").
- [ ] Light and dark appearance: the label text and bars are readable.
- [ ] Two tabs of the same repository: blame is on only where it was turned on.

---

## Idle CPU, watcher memory, and a false "changed on disk" (2026-12-22)

The owner asked for CPU use near zero when idle, and less memory. Measured first; these are the changes agreed on.

**Done**
- **File watching sleeps until something changes.** `notify-debouncer-full` woke every quarter of its delay, forever (about 27 times a second for the app and 20 for each open project). It's replaced by `anveg_core::debounce`: a thread that waits on a channel, then hands over one batch per delay. The dependency is gone.
- **No more scan of the whole project on macOS.** That library also walked every file under a recursive watch, on the UI thread, and kept the list in memory, to match up renames the app doesn't use. A Linux benchmark of that walk over this repository (88,000 files) took 0.3–1.5 s and 24 MB.
- **The caret stops blinking after 10 seconds** without a key, a click or a focus change, and stays on. Every blink redrew the window. The next key starts it again.
- **Builds no longer run `git status` over and over.** `git status` now also reports what git ignores, and the Git panel skips changes there (`target/`, `node_modules/`, log files). The first change in a new ignored folder still causes one refresh.
- **Fixed: "This file changed on disk" after the app's own save.** Typing on the last, empty line of a file saved it with a final newline the editor's text didn't have, so the app took its own save for someone else's edit, and autosave stopped. A disk check that overlaps a save is now also ignored (the save's own event checks again).
- **Fixed: one folder watched in two ways.** The system's watcher keeps one mode per path. The Files tab watching a repository's top folder replaced the Git panel's watch of everything below it, or removed it when it stopped. A path now has one watch, in the widest mode any subscription needs.
- When the system reports lost events, every subscriber looks again.

**Code**
- `anveg_core::debounce` (new, three tests), used by `fswatch.rs` and `watcher.rs`. `fswatch.rs`: `Watched` counts per path; test `a_flat_watch_leaves_a_recursive_one_alone`.
- `anveg_core::git`: `Ignored` in `Status`, from `--ignored=matching` (a folder with a tracked file in it isn't listed, so its files still count). Test `status_knows_what_is_ignored`.
- `anveg_core::files::is_saved_text`, with a test; `EditorView::writes`.
- gpui-base patch 5 (`vendor/gpui-base/PATCHED.md`): `IDLE_BLINKS`. Test `an_idle_cursor_stays_on_until_the_next_input`; all 1499 crate tests pass.

**Verified (sandbox, Xvfb, debug build; drawing is done by the CPU there, so it costs far more than on a Mac)**
- Watcher threads: 0 wake-ups a second (47 before). The whole app: 65 a second; the rest is GPUI's X11 frame timer, which is Linux only.
- Caret in the editor: 18% CPU while blinking, 1.7% after it stops, the same as with nothing focused. Typing starts it again.
- 20 writes to `target/` over 8 s: one refresh. A new file in a closed folder: one refresh, and the folder turned red.
- Typing on the last, empty line of Cargo.toml with pauses for autosave: saved each time, no notice. A change from outside was then still loaded.

**Not done**
- On macOS GPUI asks for a frame at every screen refresh while a window is visible, even with nothing to draw (done next, below).
- The whole text is copied on every key in the editor; finished tasks are kept until their view closes.
- The terminal's cursor blink setting (off by default) still blinks without end (fixed below, "App identifier, idle report, small fixes").

**Manual checks (Mac)**
- [ ] `scripts/measure-idle.sh 60` with nothing focused, and with the caret in an editor left alone for 15 seconds: note both numbers here.
- [ ] The caret blinks after a click or a key, and stays on after about 10 seconds.
- [ ] Open the Files and Git tabs of a large repository: no pause.
- [ ] With the Files tab open, change a file in a closed subfolder from a terminal: the folder's colour changes.
- [ ] Run a build with the Git tab open: the panel stays calm, and a real change still shows.
- [ ] Type on the last line of a file, pausing: no "changed on disk". Change the file in another editor while it has unsaved edits: the notice shows.

---

## An idle window stops asking for frames (macOS) (2026-12-22)

The follow-up to the idle CPU work. On macOS a visible window woke the app at every screen refresh, even with nothing to draw.

**Done**
- `gpui-pre-macos` 0.3.10 is now a patched copy (`vendor/gpui-pre-macos/PATCHED.md`). After 30 refreshes in a row with nothing to draw (a quarter of a second at 120 Hz, half a second at 60 Hz), the window leaves the display link. Anything that needs a frame joins it again and draws at once.
- `ANVEG_KEEP_DISPLAY_LINK=1` turns this off, for comparing and for ruling it out.
- Upgrading GPUI instead isn't possible yet: 0.3.11 and later do this themselves, but gpui-cn 0.9.0 needs gpui-kit 0.8.1, which pins 0.3.10.

**Verified**
- The pausing rule's two tests pass, and the crate type-checks for macOS. **It has not run on a Mac.**
- The real app on Linux, with a throwaway copy of GPUI's Linux backend following the same rule: it paused after each burst and stayed paused while idle. It drew again for a file changed from outside, hovering, a menu opening and closing, a key after 14 idle seconds, and terminal output after 4 quiet seconds. No screen was stale. This checks that GPUI asks for every frame it needs; it doesn't check the macOS code.

**Manual checks (Mac)**
- [ ] Idle CPU with and without the patch: start the app from a terminal, leave it alone for 15 seconds, run `scripts/measure-idle.sh 60`; then again with `ANVEG_KEEP_DISPLAY_LINK=1` set. Note both numbers here.
  - First run by the owner (2026-12-22): 0.05% CPU and 139 MB, the same both ways. The idle goal is met, but this doesn't show what the patch does: a hidden or covered window gets no frames either way, and the script takes the first `anveg-code` process it finds. Compare idle wake-ups with the window in view.
- [ ] After a minute idle: the first key, click, scroll and hover respond at once.
- [ ] A quiet terminal: `sleep 10; echo done` shows without touching the app. A Claude session's output and status keep updating while you only watch.
- [ ] Resize the window, enter and leave full screen, switch Spaces, minimize and restore, cover and uncover it: never blank or stale.
- [ ] Move the window between two displays (different refresh rates if possible), unplug one, sleep and wake the Mac: it still draws.
- [ ] Two windows, one idle and one busy: both respond. Closing a window doesn't crash.
- [ ] Scrolling and typing are as smooth as before.
- [ ] If anything looks frozen, try the same with `ANVEG_KEEP_DISPLAY_LINK=1`.

---

## Typing in large files, and finished tasks (2026-12-22)

**Done**
- Typing in a large source file no longer costs more than in a small one. Each key used to copy the whole file about six times and compare it several times: for the unsaved mark, for the language server, and again for the completion request.
  - The editor's text, the saved text and the language server's copy are now ropes that share memory. `rope_change.rs` compares two versions and works out the `didChange` edit, and skips the pieces they share without reading them.
  - With blame on, the file is prepared for git in the background, after the typing pause. It was done on every key.
  - gpui-component looked through every function in the file on each key to update the fold arrows. It now looks only where the edit was (`vendor/gpui-component/PATCHED.md`, change 2).
- Views let go of finished background tasks (`TaskList` in `task_list.rs`). An editor, a panel or a diff used to keep one small finished task per save, refresh or load until it was closed.
- The file tree had a workaround for that which could drop folder listings still running, once more than 64 had been started. It's gone.

**Measured** (Linux, optimized build, fake language server, typing about 18 keys a second; time on the main thread per key)

| File | Before | After |
|---|---|---|
| 20 KB | 21.7 ms | 22.5 ms (no real change) |
| 575 KB | 21.1 ms | 18.6 ms |
| 5 MB | 38.1 ms | 18.8 ms |

At 5 MB, handling the key itself went from about 31 ms to 6 ms. Most of what remains is drawing the window, which this machine does in software, so expect other numbers on a Mac. Memory barely changed (481 MB before, 465 MB after, with all three files open).

**Verified**
- `rope_change.rs` tests: 120 edits over a long text with accents and emoji, each applied the way a server does. The new fold search gives the same answer as the old one for 55,200 ranges in Rust, Python and JSON files.
- In the app with a large file: the unsaved mark, autosave, undo back to the saved text, reload after an outside change, the server's problem marks on the right line, blame with an unsaved line.

**Not done**
- The editor counts characters in positions for language servers, while servers count UTF-16 units (fixed next, below).
- The split diff and the merge view still copy their text on each key (fixed later, below).

**Manual checks (Mac)**
- [ ] Open a source file of several MB and type quickly, near the top and in the middle: no lag.
- [ ] Fold arrows, colors and problem marks stay on the right lines while typing, pasting and undoing.
- [ ] Undo to the saved text: the unsaved dot goes away.

---

## Language servers: emoji, and formats with several edits (2026-12-22)

**Fixed**
- After an emoji on the same line, completion, hover and go to definition asked about a place too early, and what the server sent back was misplaced too. Problem marks were off, and Format or an accepted completion could replace the wrong text: `a😀 bad x` became `a😀 bgoodx`.
- Format scrambled the text when the server sent several edits and an earlier one changed the length, with or without emoji. Each edit was applied to the result of the ones before it, but servers mean the original text.
- Both are in gpui-base's editor (`vendor/gpui-base/PATCHED.md`, 6 and 7).

**Also**
- Format is one step to undo, and keeps the caret's line and column and the scroll position.
- The problem list shows the same column as the status bar, and clicking a problem goes to it. Go to definition in another file lands on the right column too (`Column` in `workspace.rs`).
- `scripts/fake-lsp` counts UTF-16 like real servers, sends one format edit per line, and its hover names the word.

**Verified**
- New tests in gpui-base for both; each failed before its fix. All 1501 tests in the crate pass.
- In the app, with three emoji before the word: the mark under it, hover, the problem list, Format over four lines, and one undo back to the original.

**Not verified**
- With a real language server: only with `fake-lsp`.

**Manual checks (Mac)**
- [ ] In a Rust, Go or TypeScript file with an emoji in a string: completion, hover and ⌘-click after it on the same line.
- [ ] ⌥⇧F on a badly formatted file: the result matches the formatter's own, and one ⌘Z brings the old text back.

---

## Typing in the split diff and the merge view (2026-12-22)

**Done**
- Each key copied the whole file twice and compared all of it with the other side. Now only the lines around the edit are compared (`side_diff::follow_edit`, `merge3::follow_edit`, `rope_change::line_edit`), and the texts are ropes that share memory with the editors.
- The split diff compares the whole file in the background 0.3 seconds after the last key, as that may line the sides up better.
- It also reloads after each autosave. That comparison now runs in the background too. It froze the window for up to a second in a large file.
- Changes off screen are no longer drawn between the panes, and the line lists aren't copied for every frame.

**Fixed on the way**
- **Stage, Revert and the merge could use the wrong lines** where the same lines repeat (`{`, `}`, blank lines). `similar` 2.7 sometimes reports a wrong position for an added or removed block, and we used it. Positions are now counted from the lines themselves. With short random texts made of such lines, staging every change gave a wrong file in 467 of 20,000 cases before.
- A lone carriage return in a line counted as a line end when comparing but nowhere else, which shifted every change after it.
- The buttons between the panes were placed with the previous frame's positions, and could stay in the wrong place after a jump. A frame is added when the positions change.

**Measured** (Linux, optimized build, 580 KB file with 426 changes, main thread)

| | Before | After |
|---|---|---|
| Split diff, per key | 41 ms | 17 ms |
| Split diff, in the 3 s after typing stops | 850–1200 ms | 220–240 ms |
| Merge view, per key | 32 ms | 19 ms |

**Verified**
- Random edits (about 9,000 for the changes, 20,000 for the changed lines): the changes always describe both texts correctly.
- In the app: typing a new block, autosave, Stage and Revert of one change, typing at the end of the file; in the merge view typing, taking both sides of a conflict and saving. The files on disk and in the index had exactly the expected differences; the merge matched `git merge-file` everywhere else.

**Not done**
- After Stage, the split diff jumps to the top of the file. It did before too. (Fixed next, below.)

**Manual checks (Mac)**
- [ ] Type in the split diff of a large file with many changes, pausing now and then: no stutter, and the colours follow.
- [ ] Stage and revert single changes there; check with `git diff --cached` and `git diff`.
- [ ] In a merge, type in the result above and inside a conflict, then take a side.

---

## The split diff keeps its place (2026-12-22)

**Fixed**
- After Stage or Unstage of one change, the split diff jumped to the top of the file. So it did when the file changed on disk. Replacing a side's text scrolls that side to the top, and the other one followed. Now the side whose text stayed the same keeps its place, and the other lines up with it.

**Verified**
- In the app, partway down a 20,000-line file: Stage, Unstage, and a line added from outside. The view stayed where it was, the sides stayed lined up when scrolling after it, and git had only the change that was clicked. Next and Previous change work as before.

**Manual checks (Mac)**
- [ ] Stage several changes one after the other down a long file: the view stays put each time.
- [ ] The same with Unstage in the staged view.

---

## App identifier, idle report, small fixes (2026-12-22)

**Identifier**
- The app is now `com.netforza.anveg.code` (owner's choice; it was the placeholder `dev.anveg.code`). Projects, settings and notes don't depend on it. The Keychain service keeps its old name on purpose, so the GitHub sign-in stays.
- `scripts/install-macos.sh` asks the installed copy to quit by the identifier in that copy's Info.plist. It used the new one, which an older copy doesn't have.

**Idle report (temporary)**
- Anveg Code ▸ Measure Idle Use… answers whether the display-link patch is worth keeping: CPU time alone was too coarse (0.05% either way). It measures 4 × 30 s with the pausing on, off, on, off, and offers a report to copy: CPU, interrupt and idle wake-ups, context switches, instructions, the kernel's energy counter, screen refreshes and drawn frames. It warns when the window wasn't in view or the app was busy. Numbers only: no names or paths. It is also in the log.
- The patched macOS backend can switch the pausing while running, and counts frames. `ANVEG_KEEP_DISPLAY_LINK=1` still works.
- `docs/TODO.md` lists what to remove afterwards.

**Fixes**
- With terminal cursor blink on, the cursor stays on after 10 quiet seconds instead of blinking (and redrawing) forever. Output, typing or focus starts it again.
- The window no longer redraws when a re-scan of the sessions finds nothing new.
- Opening a conflicted file compares the versions on a background thread.

**Verified**
- 257 gpui-cn tests, with a new one for the cursor; 4 new tests for the report.
- In the app (Linux, debug): a full measurement through to the clipboard (the macOS counters show as dashes there). A focused terminal with blink on: about 14% CPU for 10 seconds, then 1%; typing started it again. A 16,000-line conflicted file opens with its 426 merged changes and 71 conflicts. A new session's transcript appeared in the list and went when deleted.
- **Not run on a Mac:** the macOS counters and switch, and both scripts' changes. The Rust code type-checks for macOS.

**Manual checks (Mac)**
- [ ] With the old version open, `scripts/install-macos.sh --open`: it quits the old one, installs and opens the new one, with the same projects. GitHub is still signed in.
- [ ] Allow notifications when asked, then get one from a finished session.
- [ ] Measure Idle Use…: no warning in the report. Paste the report into the chat, and note its averages here.
- [ ] With terminal cursor blink on: it stops blinking after about 10 seconds and starts again on a key.

---

## Files that didn't show in the Files tab (2026-12-23)

The owner missed a file that had been created.

**Fixed**
- A closed folder isn't watched, but opening it again showed the list from before without reading the folder, so files made meanwhile never appeared. Opening a folder now always lists it again; the old list shows until the new one is there.
- macOS: `notify` has one event stream for all paths and restarts it, from "now", each time a path is added or removed (opening a folder or a file). A change in between was lost. After a restart, everything that watches files now looks again.
- macOS reports real paths, so a folder opened through a symbolic link never got its events. Both spellings match now.
- Two listings of one folder could finish in the wrong order, leaving the older one. Only the latest counts.
- A changed `.gitignore` or `.ignore` lists all open folders again, not only its own.

**Added**
- The open folders are listed again when the app comes to the front: a net for changes that nothing reports (network folders, sleep). A list that didn't change doesn't redraw.

**Not changed**
- Files that `.gitignore` covers stay hidden until Show Ignored Files (the eye button) is on.

**Verified (Linux, debug build)**
- Open a folder, close it, create a file in it, open it: missing in the old build, there in the new one. A pattern added to `.gitignore` hid a file in an open subfolder, and it came back when removed. With file watching unavailable, a new file appeared when the window was activated again.
- New tests: a new watch makes the others look again (with the macOS behaviour switched on), and matching through a link.
- **Not run on a Mac:** the macOS stream itself. The code type-checks.

**Manual checks (Mac)**
- [ ] Open a folder, close it, have Claude create a file in it, open it: the file is there.
- [ ] With a folder open, have Claude create files while you open and close other folders: all of them show.
- [ ] Create a file in Finder in an open folder, and come back: it's there.

---

## Plan usage when a session starts (2026-12-25)

The owner started a new session and the meter still showed the numbers from older sessions; `/usage` in Claude Code had the right ones.

**Why.** Claude Code gives the status line the plan's limits only after a session's first reply. A new session had nothing to report, so the meter kept the last numbers any session had sent. Use elsewhere (claude.ai, another terminal) was invisible until the next reply here.

**Fixed**
- When a session starts, and when the usage panel opens, the app asks Claude Code for what `/usage` shows (`anveg_core::plan_read`): `claude --print` with a `get_usage` control request and no prompt. No model runs, so it doesn't count against the plan. Claude Code uses its own sign-in; the app never sees it. `--safe-mode --strict-mcp-config --no-session-persistence`: none of the user's hooks, plugins or MCP servers run, and no session is saved.
- At most once a minute, not while the numbers are under a minute old, and 5 minutes after a failure. There is no timer: nothing runs while the app is idle.
- A fresh reading replaces the numbers, also with lower ones. Before, a lower number in the same window was always refused, so another account or plan kept showing the old one until the reset.
- An idle session whose status line runs again (a mode change) with its old numbers no longer counts as news, so "Updated … ago" is right and old numbers can't undo a reading.
- Reset times up to 2 minutes apart are the same window: the status line has whole seconds, `/usage` fractions.
- A 5-hour window that hasn't started since the last reset shows 0% and "Starts with your next message", not "–".

This changes the earlier rule "no extra requests" (2026-11-28): Claude Code now makes one small request when a session starts.

**Known limits**
- The Agent SDK calls `get_usage` experimental. If it changes, or in a Claude Code without `--safe-mode`, the reading fails (a line in the log) and the meter works as before, from the status line.
- When Claude Code's usage page limits requests, it gives its last numbers, up to an hour old. Those only fill gaps and don't count as an update.
- A session left alone doesn't refresh the meter; opening the panel does.

**Verified (Linux)**
- Claude Code 2.1.358 itself, with a made-up sign-in and a local stand-in for its server (nothing left the machine): the answer has both limits after 0.3 s; it waits for a slow server (4 s); a just-reset window has no reset time; refused requests give old numbers without `model_scoped`, or none; no prompt is sent and no session is saved.
- In the app with fake-claude (it now answers the request from a `fake-usage` file, and like Claude Code leaves the limits out before the first reply): a new session showed 61% before anything was typed; a second one within the minute did not ask again; after use elsewhere, the next new session showed 66%; opening the panel took over a lower number and showed "0% used · Starts with your next message"; a reply updated the meter as before.
- New tests: fresh and old readings, repeated reports, a window that hasn't started, Claude Code's answers and refusals, and the whole reading against fake-claude.
- **Not run on a Mac**, or with a real sign-in.

**Manual checks (Mac)**
- [ ] Use Claude elsewhere (claude.ai or a terminal), then start a session here: within a second or two the meter matches `/usage`, before you type anything.
- [ ] Open the usage panel after a few minutes: it says "Updating…", then "Updated just now".
- [ ] Start a session after the 5-hour limit has reset: 0% and "Starts with your next message", or the new window's numbers.
- [ ] No keychain prompt appears when a session starts.

---

## Removed worktrees stayed in the Git tab (2026-12-29)

In one project Claude Code made several worktrees, merged them and removed them. The Git tab went on listing them, with their uncommitted files in the count, until the app was restarted.

**Why.** Claude's worktrees are in `.claude/worktrees/` inside the project, so each is listed as a repository of its own. Repositories were only ever added to the list. In a removed one `git status` fails, and the app then kept the last status it had.

**Fixed**
- Each refresh checks that a listed repository is still there (`git::is_repo_root`: a `.git` folder, or a `.git` file that points to an existing one). One that is gone leaves the list and the count, and is no longer watched. This also covers a folder left behind without its repository, where git would answer for the outer one.
- A repository where git only failed for now keeps its last status, as before.
- The panel stays on the repository it shows when the list changes; it remembered a position before, so it could have moved to another one. When the shown one is gone, it goes to the main one.
- Diff tabs of a removed worktree close, unless they have unsaved edits.
- A refresh that ran while the list changed could give one repository's status to another for a moment. Results go by path now.
- A worktree outside the project that comes, goes or changes branch updates the Worktrees list at once.
- Switching repositories with the buttons at the top now also switches to that repository's unfinished commit message right away.

**Verified (Linux)**
- Three worktrees with 4 new files each, the Git tab on one of them, then committed, merged and removed: the old build kept all three and a count of 12; the new one shows the main repository with nothing to commit. With an open diff from a removed worktree, the tab closed and the other worktree stayed. No refresh ran in the 10 seconds after.
- New tests: worktrees removed in three ways, dropping them in a refresh, and which changes in `.git/worktrees` count.
- **Not run on a Mac.**

**Manual checks (Mac)**
- [ ] Have Claude work in worktrees, merge and remove them, with the Git tab open and with another tab open: they leave the Git tab and the count.
