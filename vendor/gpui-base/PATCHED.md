# gpui-base 0.8.1, patched for Anveg Code

This is the published `gpui-base` 0.8.1 crate (Apache-2.0, https://github.com/longbridge/gpui-kit), unchanged except for the seven changes described here. The workspace's `Cargo.toml` uses it in place of the crates.io copy through `[patch.crates-io]`. It is excluded from the workspace, so the app's lints and tests don't run over it.

## The changes

### 1. Selecting the first letter of a wrapped row

`src/text/inline.rs`: in rich text (`TextView`, used by the Markdown preview), dragging a selection across the start of a soft-wrapped row never selected that row's first character. Double-clicking the word worked.

GPUI's `WrappedLineLayout::position_for_index` reports the index at a soft wrap as the end of the row before, which is where a caret after that row's last character goes. The selection code used that position for the character at the index, so that character was treated as the end of the row above.

The patch adds `char_start_position`, which places such a character at the start of its own row. A newline keeps its place at the end of its row. It is used by `project_selection` (shared by drag selection and Copy), `paint_selection` and `selection_edges`. The patched code is marked "Anveg patch".

Tests: `text::inline::wrapped_row_selection_tests`. The crate's own tests aren't run by the workspace; run them with:

    CARGO_TARGET_DIR=../../target/vendor-test cargo test --features test-support --lib

(all 1495 passed with the patch).

### 2. The editor's Find bar dropping typed letters

`src/input/editor/search.rs`, `set_search_query`: typing a query into the editor's Find bar lost letters. Typing "beta" one key at a time left only the last letter or two.

When the query changes, `set_search_query` stored the viewport start as the session's `anchor_offset`. gpui-component's search panel compares `anchor_offset` to decide whether search was opened again. Seeing a new value, it re-showed the panel and selected the whole query, so the next key replaced it.

The patch works out the anchor locally and uses it only to place the current match, leaving `anchor_offset` as `open_search` set it. The patched code is marked "Anveg patch".

Test: `test_typing_a_query_keeps_the_sessions_anchor` in `src/input/base/state.rs`. It fails without the patch.

### 3. The text jumping when the Find bar opens or closes

`src/input/base/element.rs`, `TextElement::prepaint`: opening the editor's Find bar pushed all the text down by the bar's height, and closing it pulled the text back up.

When only the viewport's top edge moved since the last frame (same bottom, left and width), the patch scrolls by the same amount, so every line stays where it was on screen. It does this through `deferred_scroll_offset`, so it doesn't apply when a scroll was already requested for that frame, and the usual clamping still applies. A file shorter than the view can't scroll, so its text still moves down. A scroll set this way also stops the editor scrolling to the caret on that resize. It applies to multi-line inputs that don't grow with their text. The patched code is marked "Anveg patch".

Test: `a_bar_above_the_editor_leaves_the_text_in_place` in `src/input/base/element.rs`, scrolled to the top and part way down. It fails without the patch. All 1497 tests in the crate pass with the three patches.

### 4. Labels in the line-number gutter (git blame)

The editor's gutter had room for line numbers and fold icons only. The app's blame view needs a short text (author and age) and a thin coloured bar before each line number.

- `src/input/base/state.rs`: new `GutterLabels { width, lines }` and `GutterLabel { text, bar }` (exported from `gpui_base::input`), and on the editor state `set_gutter_labels`, `gutter_labels` and `gutter_label_at(position)`, which gives the buffer line whose label is under the mouse, from where the labels were last painted.
- `src/input/base/layout.rs`: `LastLayout::gutter_label_width`.
- `src/input/base/element.rs`: `layout_gutter_labels` measures the column (`width` + 1 characters of the editor font, plus an 8 px inset) and adds it to the gutter's width. Prepaint shapes each visible line's label with the line number's colour (so the current line's is brighter). Paint draws the bar at the gutter's left edge, the label clipped to its column, then the number after it, and records each line's label rectangle for `gutter_label_at`. A soft-wrapped line has its label on its first row; folded lines have none. Without labels, or with line numbers off, nothing changes.

The patched code is marked "Anveg patch". Test: `gutter_labels_widen_the_gutter_and_hit_by_line` in `src/input/base/element.rs`. All 1498 tests in the crate pass with the four patches.

### 5. The caret stops blinking when idle

`src/input/base/blink_cursor.rs`: the caret of a focused input blinked forever, and each blink redraws the window, so an app left alone with the caret in an editor never went idle.

The patch counts the blinks since the last focus, key or caret move. After `IDLE_BLINKS` (10 blinks, 10 seconds) the caret stays on, with no timer. The next `pause` or `start`, which every key, click and focus already calls, starts it blinking again. The patched code is marked "Anveg patch".

Test: `an_idle_cursor_stays_on_until_the_next_input` in the same file. All 1499 tests in the crate pass with the five patches.

### 6. Positions from and to a language server

The Language Server Protocol counts columns in UTF-16 units, where an emoji is two. The editor counted characters, so after an emoji every range from a server was off: format edits and completions replaced the wrong text, and problem marks were drawn in the wrong place.

`src/input/base/rope_ext.rs` has two new methods, `lsp_position_to_offset` and `offset_to_lsp_position`. The code in `src/input/editor/lsp/` and `src/input/editor/diagnostics.rs` uses them. Other positions (`cursor_position`, `set_cursor_position`) still count characters.

Test: `test_lsp_position` in `rope_ext.rs`.

### 7. Several edits from a language server

`apply_lsp_edits` in `src/input/editor/lsp/mod.rs` applied a list of edits one after the other, but the protocol's ranges all refer to the text before any of them. When an edit changed the length, the ones after it landed in the wrong place and garbled the text.

The patch works out all the ranges first and applies them from the end, as one undo step (`replace_sorted_ranges_silent` in `src/input/base/state.rs`). Inserts at one place keep their order. Overlapping edits, which the protocol forbids, are ignored.

Test: `test_lsp_edits_refer_to_the_original_text` in `state.rs`. All 1501 tests in the crate pass with the seven patches.

## Removing it

gpui-base 1.0.0 rewrote the selection code: it walks laid-out rows and treats each wrap index as the start of the next row. When gpui-kit is upgraded to a version built on such a gpui-base:
1. delete `vendor/gpui-base`;
2. remove the `[patch.crates-io]` entry and the `exclude` line from `Cargo.toml`;
3. remove the row from `THIRD_PARTY.md`;
4. check that dragging over the first word of a wrapped row in the Markdown preview still selects its first letter;
5. check that typing a word slowly into a file's Find bar (⌘F) keeps every letter;
6. check that opening and closing the Find bar in a scrolled file leaves the text where it is;
7. the app's blame (right-click in a file ▸ Show Blame) needs `set_gutter_labels` and `gutter_label_at` or an equivalent; keep this patch, or move blame to the new version's own gutter API if it has one.
8. check that the caret stops blinking about 10 seconds after the last key, and that `scripts/measure-idle.sh` shows no CPU use then.
9. check that Format works on a file with emoji and with several edits; the app uses `lsp_position_to_offset` and `offset_to_lsp_position`.
