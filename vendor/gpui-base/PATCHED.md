# gpui-base 0.8.1, patched for Anveg Code

This is the published `gpui-base` 0.8.1 crate (Apache-2.0, https://github.com/longbridge/gpui-kit), unchanged except as described here. The workspace's `Cargo.toml` uses it in place of the crates.io copy through `[patch.crates-io]`. It is excluded from the workspace, so the app's lints and tests don't run over it.

## The change

`src/text/inline.rs`: in rich text (`TextView`, used by the Markdown preview), dragging a selection across the start of a soft-wrapped row never selected that row's first character. Double-clicking the word worked.

GPUI's `WrappedLineLayout::position_for_index` reports the index at a soft wrap as the end of the row before, which is where a caret after that row's last character goes. The selection code used that position for the character at the index, so that character was treated as the end of the row above.

The patch adds `char_start_position`, which places such a character at the start of its own row. A newline keeps its place at the end of its row. It is used by `project_selection` (shared by drag selection and Copy), `paint_selection` and `selection_edges`. The patched code is marked "Anveg patch".

Tests: `text::inline::wrapped_row_selection_tests`. The crate's own tests aren't run by the workspace; run them with:

    CARGO_TARGET_DIR=../../target/vendor-test cargo test --features test-support --lib

(all 1495 passed with the patch).

## Removing it

gpui-base 1.0.0 rewrote this code: it walks laid-out rows and treats each wrap index as the start of the next row. When gpui-kit is upgraded to a version built on such a gpui-base:
1. delete `vendor/gpui-base`;
2. remove the `[patch.crates-io]` entry and the `exclude` line from `Cargo.toml`;
3. remove the row from `THIRD_PARTY.md`;
4. check that dragging over the first word of a wrapped row in the Markdown preview still selects its first letter.
