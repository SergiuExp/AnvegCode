//! Comparing two versions of an editor's text: whether they differ, and what
//! to tell a language server.
//!
//! These run for every key typed. A version made by editing another shares
//! all its memory with it except around the edit, and shared pieces aren't
//! read at all, so the cost hardly grows with the file.

use anveg_lsp::lsp_types::{Position, Range, TextDocumentContentChangeEvent};
use gpui_kit::component::Rope;
use gpui_kit::component::input::RopeExt as _;

/// Whether two texts are the same. Like `==`, but fast for ropes that share
/// memory.
pub fn same_text(a: &Rope, b: &Rope) -> bool {
    a.len() == b.len() && common_len(a.chunks(), b.chunks(), false) == a.len()
}

/// The single-range change that turns `old` into `new` (common start and end
/// removed), for incremental `didChange`.
pub fn incremental_change(old: &Rope, new: &Rope) -> TextDocumentContentChangeEvent {
    let mut start = common_len(old.chunks(), new.chunks(), false);
    // Two different characters can share their first bytes.
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = common_len(
        old.chunks_at(old.len()).0.reversed(),
        new.chunks_at(new.len()).0.reversed(),
        true,
    )
    .min(old.len().min(new.len()) - start);
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    TextDocumentContentChangeEvent {
        range: Some(Range {
            start: position(old, start),
            end: position(old, old.len() - end),
        }),
        range_length: None,
        text: new.slice(start..new.len() - end).to_string(),
    }
}

/// How many bytes `a` and `b` have in common at their start, or at their end
/// when they yield their chunks from the `back`.
fn common_len<'a>(
    mut a: impl Iterator<Item = &'a str>,
    mut b: impl Iterator<Item = &'a str>,
    back: bool,
) -> usize {
    let (mut left, mut right): (&[u8], &[u8]) = (&[], &[]);
    let mut common = 0;
    loop {
        while left.is_empty() {
            let Some(chunk) = a.next() else {
                return common;
            };
            left = chunk.as_bytes();
        }
        while right.is_empty() {
            let Some(chunk) = b.next() else {
                return common;
            };
            right = chunk.as_bytes();
        }
        let len = left.len().min(right.len());
        let (l, r);
        if back {
            (left, l) = left.split_at(left.len() - len);
            (right, r) = right.split_at(right.len() - len);
        } else {
            (l, left) = left.split_at(len);
            (r, right) = right.split_at(len);
        }
        // The same memory, or else the same text.
        if std::ptr::eq(l, r) || l == r {
            common += len;
            continue;
        }
        return common
            + if back {
                l.iter().rev().zip(r.iter().rev()).take_while(|(a, b)| a == b).count()
            } else {
                l.iter().zip(r).take_while(|(a, b)| a == b).count()
            };
    }
}

/// The LSP position (line, UTF-16 column) of byte `offset`. The editor's own
/// `offset_to_position` counts characters instead.
fn position(text: &Rope, offset: usize) -> Position {
    let line = text.offset_to_point(offset).row;
    Position {
        line: line as u32,
        character: text.slice(text.line_start_offset(line)..offset).len_utf16() as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apply a change the way a server does.
    fn apply(old: &str, change: &TextDocumentContentChangeEvent) -> String {
        let range = change.range.unwrap_or_default();
        let start = anveg_lsp::position_to_offset(old, range.start);
        let end = anveg_lsp::position_to_offset(old, range.end);
        format!("{}{}{}", &old[..start], change.text, &old[end..])
    }

    fn check(old: &str, new: &str) -> TextDocumentContentChangeEvent {
        let change = incremental_change(&Rope::from(old), &Rope::from(new));
        assert_eq!(apply(old, &change), new, "{old:?} -> {new:?}");
        change
    }

    #[test]
    fn small_changes() {
        let c = check("hello world", "hello brave world");
        assert_eq!(c.text, "brave ");
        let c = check("a\nb\nc", "a\nc");
        assert_eq!(c.text, "");
        assert_eq!(
            c.range,
            Some(Range::new(Position::new(1, 0), Position::new(2, 0)))
        );
        // Overlapping start and end; characters sharing bytes; UTF-16.
        check("aaa", "aaaa");
        check("aaaa", "aa");
        assert_eq!(check("ππ", "πxπ").text, "x");
        check("é", "è");
        check("ñ", "±");
        assert_eq!(
            check("😀a", "😀b").range,
            Some(Range::new(Position::new(0, 2), Position::new(0, 3)))
        );
        assert_eq!(check("same", "same").text, "");
        for (a, b, same) in [("", "", true), ("ab", "ab", true), ("ab", "ac", false), ("a", "ab", false)] {
            assert_eq!(same_text(&Rope::from(a), &Rope::from(b)), same);
        }
        check("", "new");
        check("old", "");
    }

    #[test]
    fn edits_all_over_a_long_text() {
        let mut text: String = (0..4000).map(|i| format!("line {i}: πé😀 text\n")).collect();
        let mut rope = Rope::from(text.as_str());
        for (i, insert) in ["x", "", "é\nb", "😀", "", "a long piece of text"]
            .iter()
            .cycle()
            .take(120)
            .enumerate()
        {
            let clip = |at: usize| (0..=at).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
            let start = clip((i * 7919 * 31) % text.len());
            let end = clip((start + i % 5).min(text.len())).max(start);
            let (old_text, old) = (text.clone(), rope.clone());
            text.replace_range(start..end, insert);
            // Edited in place, like the editor's, so chunks don't line up.
            rope.remove(start..end);
            rope.insert(start, insert);
            let change = incremental_change(&old, &rope);
            assert_eq!(apply(&old_text, &change), text);
            assert_eq!(same_text(&old, &rope), old_text == text);
            assert!(same_text(&rope, &Rope::from(text.as_str())));
            assert!(change.text.len() <= insert.len());
        }
    }
}
