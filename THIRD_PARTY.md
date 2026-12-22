# Third-party components

Rust crate dependencies, and their licenses, are checked with `cargo deny check licenses` (policy in `deny.toml`). This file lists components that ship with the app beyond ordinary crate code, and components whose license needs a note.

| Component | Where it comes from | License | Notes |
|---|---|---|---|
| libghostty-vt 1.0.1 (Ghostty terminal core) | `ghostty-vt-sys`: statically linked prebuilt XCFramework | MIT | Also ships Ghostty's terminfo entry (`xterm-ghostty`) and shell-integration scripts, which are written to the app's resources at runtime. |
| gpui-cn terminal (portions derived from Herdr and Muxy) | `gpui-cn` crate | Apache-2.0; Muxy portions MIT | See `LICENSE-MUXY` in the gpui-cn crate. |
| Lucide icons | `gpui-kit-assets` crate | ISC | Embedded SVG icons. |
| GPUI | `gpui-pre` crates (Zed) | Apache-2.0 | Only the Apache-2.0 GPUI crates are used; no Zed GPL code. |
| Light terminal palette | `crates/anveg_term/src/lib.rs` | Apache-2.0 (this project) | Written for Anveg Code; the dark palette is Ghostty's default. |
| gpui-component (editor, diff view, Markdown, tree-sitter highlighting) | `gpui-component` crate via `gpui-kit` | Apache-2.0 | Bundled tree-sitter grammars (Rust, TypeScript/TSX, JavaScript, Python, Go, JSON, TOML, YAML, Markdown, HTML, CSS, Bash, Swift, C, C++, diff) are MIT crates; their highlight queries ship inside the binary. |
| gpui-base 0.8.1 (patched) | `vendor/gpui-base`, a copy of the crate used in place of the published one (`[patch.crates-io]` in `Cargo.toml`) | Apache-2.0 | Seven changes, marked "Anveg patch" and described in `vendor/gpui-base/PATCHED.md`: rich-text selection takes the first character of a wrapped row; the editor's Find bar keeps typed letters; the text stays still when the Find bar opens or closes; the editor's gutter can show a label before each line number (used for git blame); the caret stops blinking after 10 idle seconds; positions from language servers are read as UTF-16; several edits from a server are applied to the text they were made for. The crate's `LICENSE-APACHE` is kept with it. |
| gpui-cn 0.9.0 (patched) | `vendor/gpui-cn`, a copy of the crate used in place of the published one (`[patch.crates-io]` in `Cargo.toml`) | Apache-2.0; Muxy portions MIT | Two changes, marked "Anveg patch" and described in `vendor/gpui-cn/PATCHED.md`: the terminal's Clear (⌘K) erases the screen and the scrollback, as Ghostty's does, and a blinking terminal cursor stays on when idle. The crate's `LICENSE-APACHE` and `LICENSE-MUXY` are kept with it. |
| gpui-component 0.8.1 (patched) | `vendor/gpui-component`, a copy of the crate used in place of the published one (`[patch.crates-io]` in `Cargo.toml`) | Apache-2.0 | Two changes, marked "Anveg patch" and described in `vendor/gpui-component/PATCHED.md`: its tooltips can show through gpui-cn's overlay (and the editor's Find bar buttons have tooltips), and typing in a large file looks for foldable blocks only where the edit was. The crate's `LICENSE-APACHE` is kept with it. |
| gpui-pre-macos 0.3.10 (patched) | `vendor/gpui-pre-macos`, a copy of the crate used in place of the published one (`[patch.crates-io]` in `Cargo.toml`) | Apache-2.0 | One change, marked "Anveg patch" and described in `vendor/gpui-pre-macos/PATCHED.md`: a window with nothing to draw stops asking for frames (with counters for the temporary idle report). The crate's `LICENSE-APACHE` is kept with it. |
| Language servers, `git` | Installed by the user | Various | Run as separate processes; never bundled. |
| GitHub client: `ureq`, `rustls`, `ring`, `rustls-platform-verifier` | crates | MIT / Apache-2.0 / ISC | HTTPS to GitHub's API; certificates are checked against the operating system's trust store (no root list ships). |
| `keyring` (macOS Keychain) | crate | MIT / Apache-2.0 | Stores the GitHub token. |
| Transcript fixtures | `tests/fixtures/transcripts/` | Apache-2.0 (this project) | Recorded from Claude Code 2.1.330 test sessions and sanitized (no attachments, no personal data). |

## Licenses beyond the default allow-list

These were outside the default allow-list (build plan, section 3.2). The owner approved them on 2026-11-23:

| Crate | License | Pulled in by | Ships in the binary? |
|---|---|---|---|
| `nucleo-matcher` 0.3 | MPL-2.0 | `gpui-cn` (fuzzy matching) | yes |
| `option-ext` 0.2 | MPL-2.0 | `dirs-sys` ← `directories` / `dirs` | yes |
| `cbindgen` 0.28 | MPL-2.0 | build dependency of `gpui-pre-apple` | no (build tool) |
| `webpki-root-certs` 1.0 | CDLA-Permissive-2.0 | `ureq` ← build script of `ghostty-vt-sys` | no (build tool) |
| `enum-iterator` 2.3, `enum-iterator-derive` 1.5 | 0BSD | `gpui-component` (Phase 4 editor) | yes |
