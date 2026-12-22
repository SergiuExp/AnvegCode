//! Comparing two versions of an editor's text: whether they differ, which
//! lines changed, and what to tell a language server.
//!
//! These run for every key typed. A version made by editing another shares
//! all its memory with it except around the edit, and shared pieces aren't
//! read at all, so the cost hardly grows with the file.

use anveg_lsp::lsp_types::{Range, TextDocumentContentChangeEvent};
use anveg_core::side_diff::LineEdit;
use gpui_kit::component::Rope;
use gpui_kit::component::input::RopeExt as _;

/// Whether two texts are the same. Like `==`, but fast for ropes that share
/// memory.
pub fn same_text(a: &Rope, b: &Rope) -> bool {
    a.len() == b.len() && common_len(a.chunks(), b.chunks(), false) == a.len()
}

/// `text` as a rope; the one `shown` in an editor when that is the same, so
/// that they share their memory.
pub fn shared(shown: &Rope, text: &str) -> Rope {
    if *shown == *text { shown.clone() } else { Rope::from(text) }
}

/// The lines `range` (counted from 0, their endings included).
pub fn lines(text: &Rope, range: std::ops::Range<usize>) -> String {
    text.slice(line_bytes(text, range)).to_string()
}

/// The bytes of the lines `range`.
pub fn line_bytes(text: &Rope, range: std::ops::Range<usize>) -> std::ops::Range<usize> {
    text.line_start_offset(range.start)..text.line_start_offset(range.end)
}

/// The lines that differ between `old` and `new`: everything between the
/// first and the last change.
pub fn line_edit(old: &Rope, new: &Rope) -> LineEdit {
    let (start, end) = common_ends(old, new);
    let (old_end, new_end) = (old.len() - end, new.len() - end);
    let starts_line = |text: &Rope, at: usize| at == 0 || text.byte(at - 1) == b'\n';
    // In the middle of a line in either one, that line changed too.
    let whole = starts_line(old, old_end) && starts_line(new, new_end);
    let line_after = |text: &Rope, at: usize| {
        // At the end of a text that ends in a newline there is no line.
        let none = at == text.len() && starts_line(text, at);
        text.offset_to_point(at).row + usize::from(!whole && !none)
    };
    LineEdit {
        start: old.offset_to_point(start).row,
        old_end: line_after(old, old_end),
        new_end: line_after(new, new_end),
    }
}

/// How many bytes two texts have in common at their start, and after that at
/// their end. Never splits a character.
fn common_ends(old: &Rope, new: &Rope) -> (usize, usize) {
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
    (start, end)
}

/// The single-range change that turns `old` into `new` (common start and end
/// removed), for incremental `didChange`.
pub fn incremental_change(old: &Rope, new: &Rope) -> TextDocumentContentChangeEvent {
    let (start, end) = common_ends(old, new);
    TextDocumentContentChangeEvent {
        range: Some(Range {
            start: old.offset_to_lsp_position(start),
            end: old.offset_to_lsp_position(old.len() - end),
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

#[cfg(test)]
mod tests {
    use super::*;
    use anveg_lsp::lsp_types::Position;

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
    fn changed_lines() {
        let edit = |old: &str, new: &str| {
            let (a, b) = (Rope::from(old), Rope::from(new));
            let e = line_edit(&a, &b);
            // The lines around it are the same, and it is within the texts.
            let (l, r): (Vec<_>, Vec<_>) =
                (old.split_inclusive('\n').collect(), new.split_inclusive('\n').collect());
            assert_eq!(l[..e.start], r[..e.start], "{old:?} {new:?} {e:?}");
            assert_eq!(l[e.old_end..], r[e.new_end..], "{old:?} {new:?} {e:?}");
            assert_eq!(lines(&b, e.start..e.new_end), r[e.start..e.new_end].concat());
            (e.start, e.old_end, e.new_end)
        };
        assert_eq!(edit("a\nb\nc\n", "a\nbx\nc\n"), (1, 2, 2));
        assert_eq!(edit("a\nb\nc\n", "a\nb\n\nc\n"), (2, 2, 3));
        assert_eq!(edit("a\nb\nc\n", "a\nc\n"), (1, 2, 1));
        assert_eq!(edit("a\nb\n", "a\nb\nc"), (2, 2, 3));
        // The last line gets its newline.
        assert_eq!(edit("a\nb", "a\nb\n"), (1, 2, 2));
        assert_eq!(edit("", "a\nb\n"), (0, 0, 2));
        assert_eq!(edit("a\nb", ""), (0, 2, 0));
        let mut seed: u64 = 3;
        for _ in 0..20_000 {
            let mut text = || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let n = (seed >> 33) as usize;
                (0..n % 8).map(|i| ["a", "\n", "é", "\n", "b\n", "\r"][(n >> (3 * i + 4)) % 6]).collect::<String>()
            };
            let (old, new) = (text(), text());
            edit(&old, &new);
        }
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
