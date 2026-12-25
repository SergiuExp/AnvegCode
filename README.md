# Anveg Code

A lightweight, native macOS app for managing many [Claude Code](https://code.claude.com) sessions across projects.

- Each **project** (a main folder plus optional extra folders) opens as a **tab** in the app's window; the tabs run across the top. A project can be moved to a window of its own (right-click its tab, or the Window menu) to group projects in several windows, and **Merge All Windows** brings them back together.
- The **left side** lists the project's Claude Code sessions: live status, names, filter, and worktree groups.
- The **right side** runs the real `claude` terminal UI in an embedded terminal (Ghostty's libghostty-vt). Next to it are tabs for ordinary shells, and an optional split view.
- A **status bar** along the bottom of each project window: the git branch with commits to push (↑) and pull (↓), how many sessions are running and how many need input, the newest Git or GitHub log line (red when it failed), and Logs and Notes toggles. Each item is clickable: the branch shows the Git tab, the counts show the sessions (or the first one waiting), the log line opens that log.
- A **Notes** panel (Notes in the status bar, ⌘⌥N) keeps plain-text notes per project in tabs. A note can be sent to the selected session or start a new session, after which it moves to the Archive tab. Notes are stored in the app's data folder, not in the project.
- A **session bar** above each Claude session, in three groups: the model · effort (click to change them), how full the context is and Stop; your own buttons (▶, each sends a command or message); and the plan usage at the end. Compact joins the bar once the context is 70% full. A ⋯ menu holds Compact, Rewind, Clear, less used commands (/context, /usage, /btw…), Edit Session Buttons…, and any of your buttons that don't fit when the window is narrow. Buttons are only usable when the session can take them.
- **Plan usage** at the end of the session bar (Pro, Max and Ultra plans): the fuller of the 5-hour and weekly limits as a small meter (or always one of them: choose in its panel). Click it for both limits, when each resets, and this session's estimated cost. When a limit is reached, the bar and the session's row in the list say "Limit reached · resets 3:45pm", and the session isn't stopped for being idle, so Claude Code can carry on by itself after the reset. The numbers come from Claude Code's status line after each reply. When a session starts or you open the panel, the app also asks Claude Code for what its `/usage` shows, at most once a minute, so use elsewhere (claude.ai, another terminal) is counted too; no model runs, it doesn't count against the plan, and the app never sees your sign-in.
- **Switch Project** (the button left of the project tabs, or ⇧⌘P): a dropdown with a filter field, the open projects in every window (with each one's window), then the recent ones. Typing filters both by name or folder. An open project is shown. For a recent one it asks how to open it: back into the window it was closed from (or a new window), its whole closed window with the other projects, with the one you picked in front (or just it), or in this window (or a new one).
- The **welcome window** shows the app's icon and actions on the left and a searchable list of recent windows and projects on the right; type to filter and Enter to open the first match.
- **Recent windows:** closing a window with several project tabs keeps it in File ▸ Open Recent and on the welcome window, so it can come back whole (its tabs in order, each with its open files and sidebar tab, its name and frame) besides reopening each project on its own. The last 10 are kept.
- In **full screen**, the project tabs row starts with the close and exit-full-screen window buttons; macOS's slide-down title bar is hidden so nothing covers the app.
- **Settings** (⌘,) has a sidebar of sections (General, Appearance, Claude, Sessions, Terminal, Editor, Git, GitHub) and a search field that shows every matching setting across them. **Appearance** is System, Light or Dark; the terminals, editor and diffs follow it, and System switches live with macOS.
- A short, low **bass-riff chime when Claude finishes** a turn (Settings: off, only when you are not looking, or always).
- **Toolbar commands** per project (build, run, test…): buttons in the top bar and optional ⌘ shortcuts that run a shell command in a terminal tab of their own (or a new tab each time). Turn on “Run in the background” for a command to leave what you're looking at alone: its button shows a spinner while it runs, and a notice says when it has finished. Each button gets an icon picked from its name (Build a hammer, Test a flask, Debug a bug, Deploy a rocket…), or one you choose from 28 built-in icons, or none. While you type a command, it is completed (programs on your shell's PATH, files in the project, package.json scripts, Makefile targets, just recipes, and cargo, git, go, swift, npm, bun, yarn and pnpm subcommands; ↑↓, Tab or ↩, Esc), and the line under it says where each program it runs is found, or warns when one doesn't exist, with a one-click fix for a likely typo (“Did you mean make?”). Aliases and functions from your shell's startup files count too.
- **Find** (⌘F, or Edit ▸ Find) opens the Find bar in the file, diff or merge tab you're in, and **Replace** (⌘R, or Edit ▸ Replace) opens it with the replace field. The text stays where it is until you type a query or move between matches. In a Markdown preview it switches to the source first. Terminals and Claude sessions have no Find yet. **Filter Sessions** is ⌥⌘F.
- **Show History** of a file or folder (right-click it in the Files tab, right-click a file's tab, or right-click in the editor): a tab lists the commits that changed it, newest first (a file's history follows renames), with the selected commit's change to it beside the list; ↑ ↓ move through them, and Whole Commit opens everything that commit changed. **Get…** puts the file or folder on disk as it was in that commit without changing anything in git (the index, the branch and the history stay as they are, so the result shows as changes you can commit or roll back): for a folder, files from then are written or brought back and files in git now that weren't there then are removed, while files not in git are left alone. It asks first, listing what changes, and a copy of every file overwritten or removed goes to the Trash.
- **Show Blame** (right-click in a file): before each line number, who last changed that line and how long ago, with a bar at the edge that fades with age; lines you changed and haven't committed say "Not committed". The text shows on the first line of each run of lines from one commit. Hover a label for the commit's hash, date and full message; click it to open the file's History at that commit. It follows your edits as you type, refreshes after a commit, and is per tab (Hide Blame turns it off). Not for files git doesn't track yet, binary files or very large files.
- **Terminals** (Claude's and the shells): ⌘K clears the screen and the scrollback, as in Ghostty. At a shell prompt the prompt is drawn again; while a program runs, its current line moves to the top; a full-screen program (vim, less) is left alone. Right-click for **Copy** (when text is selected), **Paste** and **Clear**. ⌘C, ⌘V, ⌘A, ⌘↑ / ⌘↓ and ⌘= / ⌘- / ⌘0 work as before.
- **Find in Files** (⇧⌘F, also inside an editor; Edit menu, or the Files toolbar): a popup with two tabs. **In Files** searches the text of every file in the project and lists each matching line under its file, with the matches highlighted; **File Names** (⇧⌘O) lists the files whose name matches (a `/` in the query matches the path). Options: match case, whole words, regular expression, and include files `.gitignore` leaves out (to find `.env`, say), plus a file mask such as `*.rs, !*.lock`. Results appear as they are found; Enter or a click opens the file at the match. The popup keeps its query and results until you open it again.
- The sidebar also has **Files** (a lazy file tree and ⌘P quick open: folders have filled folder icons and files an icon by type; names are coloured by git (red not in git, orange ignored, blue edited, green added); the arrow keys move through the tree; a toolbar has Go to File, Find in Files, New File, New Folder, Collapse All, Show Ignored and Refresh; right-click a changed file, a folder with changes in it or the project folder for **Rollback…**, which puts them back as in the last commit, staged changes and not, as IntelliJ IDEA does: new files you added are only unstaged, files not in git are left alone, and a copy of each overwritten file goes to the Trash first), **Git** (its tab shows how many files are not committed, in red when there's a conflict; status with new files listed under Untracked and those `.gitignore` ignores on request, side-by-side diffs that open at the first change, where the working file can be edited and each change reverted or staged on its own, commit (changed files as a folder tree or a flat list; a checkbox on every file and folder, all checked by default, picks what goes in, and a folder's checkbox takes or leaves out everything in it; one message field whose first line is the summary (Settings ▸ Git can add a grey tip when it's longer than the 72 characters GitHub shows in full); an unfinished message is kept until you commit, and Recent reuses earlier ones), Commit and Commit and Push, Rollback… for every change in the repository (the ↶ above the changed files), Update Project (pull, keeping your uncommitted changes as IntelliJ IDEA does: saved first and put back after) and Push, a **three-pane merge** for conflicted files (yours, the result and theirs side by side; changes only one side made are merged for you, and each conflict is settled with » / « / × or by editing the result; while a merge, rebase, cherry-pick or revert is stopped part way, an amber bar shows it with Abort, Skip and Continue or Commit Merge), **branches** (each with its full name, a current tag, ↑/↓ against its upstream and its last commit; click or right-click one for its menu: Switch, which takes your uncommitted changes along, New Branch from it, Merge into the current branch, which then offers to delete the merged branch, Rebase the current branch onto it, Push or Publish, Rename, Delete, and Delete on the remote), remotes, history, stash, and an activity log of what each push sent and each pull or fetch received) and **GitHub** (pull requests and CI, through GitHub's API; sign in with your browser or a token) tabs. **Publish to GitHub** turns a project into a new GitHub repository, and **Open from GitHub** clones one and opens it. Files, diffs, pull requests and CI runs open as tabs on the right, in their own row below the Claude and terminal tabs (which, with the toolbar commands, keep the top row to themselves), each with an icon by type; the ⌄ at the end of the row lists them all; right-click a tab for Close, Close Other Tabs, Close Tabs to the Left / Right, Close All Diff Tabs and Close All Tabs (asking once about any unsaved edits); a file's diff tab follows its git status: it closes once the change is committed or rolled back (even while you're looking at it) and turns into the staged diff when you stage the file (and back when you unstage it), but a side-by-side diff with edits not saved yet stays; files open in a code editor with syntax highlighting and language servers, and are saved automatically as you work (Settings ▸ Editor ▸ Save automatically). Images (PNG, JPEG, GIF, SVG, WebP, BMP, ICO, TIFF) open in an image viewer with zoom; an SVG can switch to its source and back.

The app does not reimplement Claude Code's interface. It starts, resumes, forks, renames, stops, and deletes sessions around it, and can type file and line mentions into Claude's prompt. The session bar's buttons type their command and press Enter, as you would. **Ask Claude** (right-click in an editor or a side-by-side diff, ⌘⇧L, or Edit ▸ Ask Claude About Selection…) opens a small box under the selected lines: type a question, pick a running session or start a new one, and Enter sends `@path#L40-52 your question` to it, as Claude Code's own IDE mention (⌥Enter only types it into the prompt). Claude Code reads those lines itself; when they aren't what's on disk (unsaved edits that aren't saved automatically, or the staged or last-commit side of a diff), the selected code goes in the message instead. See [`docs/build-plan.md`](docs/build-plan.md) and [`docs/next-phases.md`](docs/next-phases.md) for the design, [`docs/PROGRESS.md`](docs/PROGRESS.md) for status, decisions, and manual test checklists, and [`docs/TODO.md`](docs/TODO.md) for what is postponed (Phase 7: per-session change review).

## Platform

macOS 12+ (Apple silicon and Intel). Linux and Windows are deferred. The code also compiles on Linux, but only so the cloud containers it is developed in can build and test it.

## Requirements

- **Rust 1.98.1**. `rust-toolchain.toml` pins it, so `rustup` installs it automatically. GPUI's macOS backend needs Rust 1.98 or newer.
- **Xcode Command Line Tools** (`xcode-select --install`): GPUI compiles its Metal shaders with them.
- **Network access on the first build.** `ghostty-vt-sys` downloads the prebuilt libghostty-vt 1.0.1 XCFramework (about 16 MB) from `release.files.ghostty.org` and verifies its SHA-256. **No Zig is needed on macOS.**
  - For an offline build, set `GHOSTTY_RELEASE_DIR` to a directory holding the release files (see the `ghostty-vt-sys` crate's README).
  - Zig **0.17** is needed only to build libghostty-vt from source (`GHOSTTY_VT_FROM_SOURCE=1`, or on Linux).
- **Claude Code** installed (`claude` on your login shell's `PATH`, or set its path in Settings).
- Optional: **`git`** (the Git tab), and **language servers** such as `rust-analyzer`, `typescript-language-server`, `pyright-langserver` or `gopls` (Settings ▸ Editor ▸ Language servers). All are found on your login shell's `PATH` and run as separate processes.

## Build and run

Build the whole workspace once, so the `anveg-hook` helper sits next to the app binary. Live session status needs it.

```bash
cargo build --release
```

```bash
./target/release/anveg-code
```

For development, `scripts/run-dev.sh` builds the debug app and the helper and runs it, with its own settings (see [Files](#files)).

### The app bundle

```bash
scripts/bundle-macos.sh
```

This builds `dist/Anveg Code.app` with the helper inside, and signs it ad hoc for local use. Options:

- `UNIVERSAL=1 scripts/bundle-macos.sh` builds for both Apple silicon and Intel.
- `BUNDLE_ID=…` overrides the identifier `com.netforza.anveg.code`.

Notifications only work from the bundled app; under `cargo run` they are written to the log.

### Install in /Applications

```bash
scripts/install-macos.sh --open
```

This builds the bundle (as above) and installs it as `/Applications/Anveg Code.app`, replacing an older copy. If that copy is running, it is asked to quit first; it may ask whether to stop running sessions. Leave out `--open` to install without launching. Other options:

- `DEST=~/Applications scripts/install-macos.sh` installs for your user only.
- `UNIVERSAL=1` and `BUNDLE_ID=…` work as for `bundle-macos.sh`.

Your settings, projects and notes stay where they are, in `~/Library/Application Support/Anveg Code/`.

### Measure idle use (temporary)

**Anveg Code ▸ Measure Idle Use…** measures CPU, wake-ups and frames for about 2½ minutes while the app is left alone, with the pausing of idle windows on and off in turn, and offers a report to copy. The report holds numbers only.

## Checks

Every milestone must pass these:

```bash
cargo build
```

```bash
cargo clippy --all-targets -- -D warnings
```

```bash
cargo test
```

```bash
cargo deny check licenses
```

From a Linux machine, `scripts/check-macos.sh` type-checks the macOS build, including the macOS-only code, without linking. It compiles the tree-sitter grammars' C code with `zig cc` when there is no Apple toolchain.

## Tools

- `scripts/fake-claude`: a stand-in for `claude` used by the tests and for trying the UI without model calls. Put it on `PATH` as `claude`, or set it in Settings ▸ Claude ▸ Path.
- Debug builds only: `ANVEG_GITHUB_API=<url>` points the GitHub client at a fake API server, and `ANVEG_PICK_FOLDER=<dir>` answers the folder picker of Open from GitHub (Xvfb has no native dialog).
- `scripts/fake-lsp`: a tiny language server (python3) for trying diagnostics, completion, hover and formatting; set it as a server command in Settings.
- `scripts/measure-idle.sh [seconds]`: idle CPU and memory of a running Anveg Code.
- **App icon:** `assets/icon/AppIcon.svg` is the source; `assets/icon/AppIcon.icns` is what the bundle uses. After editing the SVG, render it with `node scripts/render-icon.js assets/icon/AppIcon.svg <dir>` (needs Playwright's Chromium) and pack it with `scripts/make-icns.py <dir> assets/icon/AppIcon.icns`.

## GitHub

The app talks to GitHub's API directly (the `gh` CLI is not needed). Sign in from the GitHub tab or Settings ▸ GitHub:

- **Sign in with GitHub** shows a code to enter at github.com/login/device. It needs an OAuth App's client ID (with Device Flow enabled) in Settings ▸ GitHub, the `ANVEG_GITHUB_CLIENT_ID` environment variable, or baked in at build time (`ANVEG_GITHUB_CLIENT_ID=… cargo build --release`).
- Or paste a **personal access token** (classic, with the `repo`, `read:org` and `workflow` scopes; or a fine-grained one).

The token is kept in the macOS Keychain, never in a file or the log. git uses it for https remotes on github.com (through a `GIT_ASKPASS` helper that answers only github.com prompts), so pushing, pulling and cloning need no separate login. Sign Out removes it.

The **logs panel** along the bottom of each project (Logs in the status bar, View ▸ Logs, ⌥⌘L, or click the log line in the status bar) shows what the app did this run. The **Git** log lists every git command that changes a repository or reaches a remote (stage, commit, push, pull, fetch, branches, stashes, clone, …) with ✓ or ✗, how long it took and what git printed. The **GitHub** log lists each GitHub operation, the requests inside it, the git steps of Publish, checkout and clone, and sign-in. A tab whose newest line is a failure gets a red dot, and while the panel is closed the status bar shows the newest line. Drag the panel's top edge to resize it. Select and copy from it, or use Copy. The logs are kept in memory only, never contain the token, passwords in URLs or request bodies, and start empty on each launch.

## Files

- **Settings, projects, window state, and the session cache:** `~/Library/Application Support/Anveg Code/`
- **Log:** `~/Library/Logs/Anveg Code/anveg-code.log`. Set `RUST_LOG=debug` for more detail.
- **Debug builds** (`cargo run`) use `Anveg Code Dev` in place of `Anveg Code` in both paths above, so debugging never touches the installed app's settings; their window titles end in "(Dev)". Set `ANVEG_HOME=<dir>` to keep everything in `<dir>/support` and `<dir>/logs` instead (e.g. a throwaway sandbox), with any build.
- **Claude Code's own files** (`~/.claude`, or the directory `claude auth status` reports) are only read. The one exception: Delete moves a session's transcript to the Trash.

## License

Apache-2.0. Third-party notices are in [`THIRD_PARTY.md`](THIRD_PARTY.md).
