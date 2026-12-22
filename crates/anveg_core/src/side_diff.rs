//! The model behind the split (side-by-side) diff: which lines changed on
//! each side, what changed inside a changed line, how a line on one side
//! lines up with the other (for synchronised scrolling), and the text
//! operations behind Revert, Stage and Unstage of one hunk.
//!
//! Lines are counted from 0, end at `\n` only (as in git) and include it,
//! so a missing newline at the end of a file is a difference like any other.

use std::ops::Range;

use similar::{Algorithm, DiffOp};

/// Lines longer than this (in bytes) get no inside-the-line highlights.
const INLINE_MAX_LINE: usize = 2_000;
/// When more than this share of a line changed, the inside-the-line
/// highlights are dropped: the whole line is new anyway.
const INLINE_MAX_SHARE: f64 = 0.7;

/// [`follow_edit`] compares at most this many line pairs (lines on the left
/// times lines on the right), to stay fast enough to run for every key.
const FOLLOW_MAX_PAIRS: usize = 250_000;

/// One block of changed lines: `left` was replaced by `right`. Either range
/// may be empty (a pure insertion or deletion); an empty range still has a
/// position (the line before which the other side's lines go).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub left: Range<usize>,
    pub right: Range<usize>,
    /// What changed inside paired lines: (line, byte range within the
    /// line). Lines are paired top to bottom.
    pub left_inline: Vec<(usize, Range<usize>)>,
    pub right_inline: Vec<(usize, Range<usize>)>,
}

impl Hunk {
    pub fn is_insertion(&self) -> bool {
        self.left.is_empty()
    }

    pub fn is_deletion(&self) -> bool {
        self.right.is_empty()
    }
}

/// The lines of `text`, with their endings.
fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// The changed blocks from lines `a` to lines `b`, as (range in a, range
/// in b).
fn changed_lines(a: &[&str], b: &[&str]) -> Vec<(Range<usize>, Range<usize>)> {
    let mut out: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    // Counted here: with repeated lines, `similar` 2.7 can give a deletion
    // or an insertion a wrong position on the side where it is empty.
    let (mut i, mut j) = (0, 0);
    for op in similar::capture_diff_slices(Algorithm::Myers, a, b) {
        let (x, y) = (i..i + op.old_range().len(), j..j + op.new_range().len());
        (i, j) = (x.end, y.end);
        if matches!(op, DiffOp::Equal { .. }) {
            continue;
        }
        match out.last_mut() {
            Some((lx, ly)) if lx.end == x.start && ly.end == y.start => {
                lx.end = x.end;
                ly.end = y.end;
            }
            _ => out.push((x, y)),
        }
    }
    out
}

/// The changed blocks from `a` to `b` as (range in a, range in b).
pub(crate) fn changes(a: &str, b: &str) -> Vec<(Range<usize>, Range<usize>)> {
    changed_lines(&lines(a), &lines(b))
}

/// The changed blocks between `left` and `right`, top to bottom.
pub fn hunks(left: &str, right: &str) -> Vec<Hunk> {
    let (old_lines, new_lines) = (lines(left), lines(right));
    let mut out: Vec<Hunk> = changed_lines(&old_lines, &new_lines)
        .into_iter()
        .map(|(left, right)| Hunk {
            left,
            right,
            left_inline: Vec::new(),
            right_inline: Vec::new(),
        })
        .collect();
    for hunk in &mut out {
        for (i, j) in hunk.left.clone().zip(hunk.right.clone()) {
            let (a, b) = (old_lines[i], new_lines[j]);
            if let Some((ra, rb)) = inline_changes(a, b) {
                hunk.left_inline.extend(ra.into_iter().map(|r| (i, r)));
                hunk.right_inline.extend(rb.into_iter().map(|r| (j, r)));
            }
        }
    }
    out
}

/// Which lines an edit replaced: `start..old_end` of the text before it
/// became `start..new_end`. The lines around them are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineEdit {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

impl LineEdit {
    /// Where a line below the edit is now.
    fn shift(&self, line: usize) -> usize {
        line + self.new_end - self.old_end
    }
}

/// The changed blocks after an edit of the right side, from the blocks
/// before it. Only the lines around the edit are compared: `left_text` and
/// `right_text` give the text of some lines of each side (the right one
/// after the edit).
///
/// The result always describes the two texts correctly, but [`hunks`] may
/// line them up better: run that once the typing pauses.
pub fn follow_edit(
    hunks: &[Hunk],
    edit: LineEdit,
    left_text: impl FnOnce(Range<usize>) -> String,
    right_text: impl FnOnce(Range<usize>) -> String,
) -> Vec<Hunk> {
    // The blocks the edit touches. An unchanged line separates them from
    // the others.
    let first = hunks.partition_point(|h| h.right.end < edit.start);
    let last = hunks.partition_point(|h| h.right.start <= edit.old_end).max(first);
    let (above, touched, below) = (&hunks[..first], &hunks[first..last], &hunks[last..]);
    // What to compare again. On an unchanged line, both sides are as far
    // from the end of the block above it.
    let to_left = |line: usize, above: Option<&Hunk>| match above {
        Some(h) => h.left.end + (line - h.right.end),
        None => line,
    };
    let (left_start, right_start) = match touched.first() {
        Some(h) if h.right.start <= edit.start => (h.left.start, h.right.start),
        _ => (to_left(edit.start, above.last()), edit.start),
    };
    let (left_end, right_end) = match touched.last() {
        Some(h) if h.right.end >= edit.old_end => (h.left.end, h.right.end),
        _ => (to_left(edit.old_end, touched.last().or(above.last())), edit.old_end),
    };
    let (left, right) = (left_start..left_end, right_start..edit.shift(right_end));

    let middle = if left.is_empty() && right.is_empty() {
        Vec::new()
    } else if left.len() * right.len() > FOLLOW_MAX_PAIRS || left.is_empty() || right.is_empty() {
        // One block, with the highlights its other lines had.
        let keep = |line: usize| {
            if line < edit.start {
                Some(line)
            } else {
                (line >= edit.old_end).then(|| edit.shift(line))
            }
        };
        let paired = !left.is_empty() && !right.is_empty();
        vec![Hunk {
            left_inline: touched
                .iter()
                .filter(|_| paired)
                .flat_map(|h| h.left_inline.iter().cloned())
                .collect(),
            right_inline: touched
                .iter()
                .filter(|_| paired)
                .flat_map(|h| &h.right_inline)
                .filter_map(|(line, r)| Some((keep(*line)?, r.clone())))
                .collect(),
            left,
            right,
        }]
    } else {
        let mut middle = self::hunks(&left_text(left.clone()), &right_text(right.clone()));
        for h in &mut middle {
            h.left = h.left.start + left.start..h.left.end + left.start;
            h.right = h.right.start + right.start..h.right.end + right.start;
            h.left_inline.iter_mut().for_each(|(line, _)| *line += left.start);
            h.right_inline.iter_mut().for_each(|(line, _)| *line += right.start);
        }
        middle
    };
    let below = below.iter().cloned().map(|mut h| {
        h.right = edit.shift(h.right.start)..edit.shift(h.right.end);
        h.right_inline.iter_mut().for_each(|(line, _)| *line = edit.shift(*line));
        h
    });
    above.iter().cloned().chain(middle).chain(below).collect()
}

/// Words, runs of spaces, and single other characters.
fn tokens(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut kind = None;
    for (i, ch) in line.char_indices() {
        let k = if ch.is_alphanumeric() || ch == '_' {
            1
        } else if ch == ' ' || ch == '\t' {
            2
        } else {
            3
        };
        if kind != Some(k) || k == 3 {
            if i > start {
                out.push(&line[start..i]);
            }
            start = i;
            kind = Some(k);
        }
    }
    if start < line.len() {
        out.push(&line[start..]);
    }
    out
}

/// Changed byte ranges in a line.
type Ranges = Vec<Range<usize>>;

/// The changed byte ranges inside two paired lines, or `None` when the
/// highlights would not help (very long lines, or nearly all changed).
fn inline_changes(a: &str, b: &str) -> Option<(Ranges, Ranges)> {
    let trim = |s: &str| s.trim_end_matches(['\n', '\r']).len();
    let (a, b) = (&a[..trim(a)], &b[..trim(b)]);
    if a.len() > INLINE_MAX_LINE || b.len() > INLINE_MAX_LINE || a == b {
        return None;
    }
    let (ta, tb) = (tokens(a), tokens(b));
    let offsets = |t: &[&str]| {
        let mut v = Vec::with_capacity(t.len() + 1);
        let mut at = 0;
        v.push(0);
        for s in t {
            at += s.len();
            v.push(at);
        }
        v
    };
    let (oa, ob) = (offsets(&ta), offsets(&tb));
    let mut ra: Vec<Range<usize>> = Vec::new();
    let mut rb: Vec<Range<usize>> = Vec::new();
    let push = |v: &mut Vec<Range<usize>>, r: Range<usize>| {
        if r.is_empty() {
            return;
        }
        match v.last_mut() {
            Some(last) if last.end == r.start => last.end = r.end,
            _ => v.push(r),
        }
    };
    for op in similar::capture_diff_slices(Algorithm::Myers, &ta, &tb) {
        if matches!(op, DiffOp::Equal { .. }) {
            continue;
        }
        let (x, y) = (op.old_range(), op.new_range());
        push(&mut ra, oa[x.start]..oa[x.end]);
        push(&mut rb, ob[y.start]..ob[y.end]);
    }
    let share = |v: &[Range<usize>], len: usize| {
        if len == 0 {
            1.0
        } else {
            v.iter().map(|r| r.len()).sum::<usize>() as f64 / len as f64
        }
    };
    if share(&ra, a.len()) > INLINE_MAX_SHARE && share(&rb, b.len()) > INLINE_MAX_SHARE {
        return None;
    }
    Some((ra, rb))
}

/// Where `line` (possibly fractional) on one side lines up on the other:
/// equal stretches map one to one, a changed block maps proportionally.
pub fn map_line(hunks: &[Hunk], line: f64, from_left: bool) -> f64 {
    let mut delta = 0.0;
    for h in hunks {
        let (src, dst) = if from_left {
            (&h.left, &h.right)
        } else {
            (&h.right, &h.left)
        };
        let (s0, s1) = (src.start as f64, src.end as f64);
        if line < s0 {
            break;
        }
        if line < s1 {
            let t = (line - s0) / (s1 - s0);
            return dst.start as f64 + t * (dst.end - dst.start) as f64;
        }
        delta = dst.end as f64 - s1;
    }
    line + delta
}

/// The byte range of `lines` in `text` (lines include their endings).
pub fn line_bytes(text: &str, lines: Range<usize>) -> Range<usize> {
    let starts = line_starts(text);
    let at = |i: usize| starts.get(i).copied().unwrap_or(text.len());
    at(lines.start)..at(lines.end)
}

/// The byte offset where each line starts (one entry per line).
pub fn line_starts(text: &str) -> Vec<usize> {
    let mut v = vec![0];
    v.extend(
        text.match_indices('\n')
            .map(|(i, _)| i + 1)
            .filter(|&i| i < text.len()),
    );
    if text.is_empty() {
        v.clear();
    }
    v
}

/// `text` with the lines `lines` replaced by `with`.
fn splice(text: &str, lines: Range<usize>, with: &str) -> String {
    let r = line_bytes(text, lines);
    let mut out = String::with_capacity(text.len() + with.len());
    out.push_str(&text[..r.start]);
    out.push_str(with);
    out.push_str(&text[r.end..]);
    out
}

/// Revert one hunk: `right` with the hunk's lines put back as on the left.
/// Also Unstage (right is the index, left is HEAD).
pub fn revert(left: &str, right: &str, hunk: &Hunk) -> String {
    splice(right, hunk.right.clone(), &left[line_bytes(left, hunk.left.clone())])
}

/// Take one hunk over: `left` with the hunk's lines as on the right. This
/// is Stage (left is the index, right is the working file).
pub fn accept(left: &str, right: &str, hunk: &Hunk) -> String {
    splice(left, hunk.left.clone(), &right[line_bytes(right, hunk.right.clone())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_replacements_insertions_and_deletions() {
        let left = "a\nb\nc\nd\ne\n";
        let right = "a\nB\nc\nx\ny\nd\n";
        let h = hunks(left, right);
        assert_eq!(h.len(), 3);
        assert_eq!((h[0].left.clone(), h[0].right.clone()), (1..2, 1..2));
        assert!(h[1].is_insertion());
        assert_eq!((h[1].left.clone(), h[1].right.clone()), (3..3, 3..5));
        assert!(h[2].is_deletion());
        assert_eq!((h[2].left.clone(), h[2].right.clone()), (4..5, 6..6));
    }

    #[test]
    fn inline_changes_cover_only_what_changed() {
        let h = hunks("let total = price * 2;\n", "let total = price * 3;\n");
        assert_eq!(h[0].left_inline, vec![(0, 20..21)]);
        assert_eq!(h[0].right_inline, vec![(0, 20..21)]);
        // A renamed word.
        let h = hunks("fn old_name(x: u32)\n", "fn new_name(x: u32)\n");
        assert_eq!(h[0].left_inline, vec![(0, 3..11)]);
        assert_eq!(h[0].right_inline, vec![(0, 3..11)]);
        // Nearly everything changed: no inline highlights.
        let h = hunks("abc def\n", "xyz uvw\n");
        assert!(h[0].left_inline.is_empty());
        // Insertion only on the right: the left range is empty.
        let h = hunks("call(a)\n", "call(a, b)\n");
        assert_eq!(h[0].right_inline, vec![(0, 6..9)]);
        assert!(h[0].left_inline.is_empty());
    }

    #[test]
    fn revert_and_accept_one_hunk() {
        let left = "a\nb\nc\nd\n";
        let right = "a\nB\nc\nd\ne\n";
        let h = hunks(left, right);
        assert_eq!(h.len(), 2);
        // Revert the first: only the second change stays.
        assert_eq!(revert(left, right, &h[0]), "a\nb\nc\nd\ne\n");
        // Revert the insertion at the end.
        assert_eq!(revert(left, right, &h[1]), "a\nB\nc\nd\n");
        // Stage only the first.
        assert_eq!(accept(left, right, &h[0]), "a\nB\nc\nd\n");
        assert_eq!(accept(left, right, &h[1]), "a\nb\nc\nd\ne\n");
    }

    #[test]
    fn a_missing_final_newline_is_a_change() {
        let h = hunks("a\nb", "a\nb\n");
        assert_eq!(h.len(), 1);
        assert_eq!(revert("a\nb", "a\nb\n", &h[0]), "a\nb");
        assert_eq!(accept("a\nb", "a\nb\n", &h[0]), "a\nb\n");
        // From and to empty files.
        let h = hunks("", "x\n");
        assert_eq!(revert("", "x\n", &h[0]), "");
        assert_eq!(accept("", "x\n", &h[0]), "x\n");
    }

    #[test]
    fn repeated_lines() {
        // `similar` gives the insertions here a wrong place on the left.
        let (left, right) = ("{\na\n\na\n}\n", "{\na\na\n{\na\n}\n{\nb\n");
        let h = hunks(left, right);
        check(&h, left, right);
        let staged = h.iter().rev().fold(left.to_owned(), |text, h| accept(&text, right, h));
        assert_eq!(staged, right);
    }

    #[test]
    fn only_a_line_feed_ends_a_line() {
        // A lone carriage return doesn't, here or in `line_starts`.
        let (left, right) = ("a\rb\nc\nd\n", "a\rb\nC\nd\n");
        let h = hunks(left, right);
        assert_eq!((h[0].left.clone(), h[0].right.clone()), (1..2, 1..2));
        assert_eq!(accept(left, right, &h[0]), right);
    }

    /// What must hold for any list of blocks between two texts: in order,
    /// apart, and with the same lines around them.
    fn check(hunks: &[Hunk], left: &str, right: &str) {
        let (l, new) = (lines(left), lines(right));
        let (mut i, mut j) = (0, 0);
        for (n, h) in hunks.iter().enumerate() {
            assert!(n == 0 || h.left.start > i, "touching blocks: {hunks:?}");
            assert!(!h.left.is_empty() || !h.right.is_empty());
            assert_eq!(l[i..h.left.start], new[j..h.right.start], "{left:?} {right:?}");
            (i, j) = (h.left.end, h.right.end);
            assert!(h.left_inline.iter().all(|(n, r)| h.left.contains(n) && r.end <= l[*n].len()));
            assert!(h.right_inline.iter().all(|(n, r)| h.right.contains(n) && r.end <= new[*n].len()));
        }
        assert_eq!(l[i..], new[j..], "{left:?} {right:?}");
    }

    #[test]
    fn blocks_follow_random_edits() {
        let mut seed: u64 = 7;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let text = |v: &[String]| v.concat();
        let (mut same, mut total) = (0, 0);
        for round in 0..300 {
            let left: Vec<String> = (0..rnd(12)).map(|i| format!("line {}\n", i % 5)).collect();
            let mut right = left.clone();
            let mut h = hunks(&text(&left), &text(&right));
            for _ in 0..30 {
                let start = rnd(right.len() + 1);
                let old_end = (start + rnd(3)).min(right.len());
                let mut new: Vec<String> = (0..rnd(3)).map(|_| format!("line {}\n", rnd(6))).collect();
                // After a last line without a newline there is no new line.
                if start > 0 && start == right.len() && !right[start - 1].ends_with('\n') {
                    continue;
                }
                // Now and then no newline at the end of the text.
                if round % 3 == 0 && old_end == right.len() && !new.is_empty() {
                    new.push("end".into());
                }
                let edit = LineEdit { start, old_end, new_end: start + new.len() };
                right.splice(start..old_end, new);
                let full = hunks(&text(&left), &text(&right));
                check(&full, &text(&left), &text(&right));
                h = follow_edit(&h, edit, |r| text(&left[r]), |r| text(&right[r]));
                check(&h, &text(&left), &text(&right));
                same += usize::from(h == full);
                total += 1;
            }
        }
        // Even with so many repeated lines, mostly what a full one finds.
        assert!(same * 2 > total, "{same} of {total}");
    }

    #[test]
    fn a_huge_block_is_not_compared_for_every_key() {
        let numbered = |tag: &str| (0..2000).map(|i| format!("{tag} number {i}\n")).collect::<String>();
        let (left, right) = (numbered("the old line"), numbered("the new line"));
        let h = hunks(&left, &right);
        assert_eq!((h.len(), h[0].right_inline.len()), (1, 2000));
        let typed = right.replacen("line number 1000\n", "line number\n1000\n", 1);
        let edit = LineEdit { start: 1000, old_end: 1001, new_end: 1002 };
        let h = follow_edit(&h, edit, |_| unreachable!(), |_| unreachable!());
        assert_eq!((h[0].left.clone(), h[0].right.clone()), (0..2000, 0..2001));
        assert_eq!((h[0].right_inline.len(), h[0].right_inline[1000].0), (1999, 1002));
        check(&h, &left, &typed);
    }

    #[test]
    fn lines_map_across_sides() {
        // Two lines inserted after line 1.
        let h = hunks("a\nb\nc\n", "a\nx\ny\nb\nc\n");
        assert_eq!(map_line(&h, 0.0, true), 0.0);
        assert_eq!(map_line(&h, 1.0, true), 3.0);
        assert_eq!(map_line(&h, 2.5, true), 4.5);
        assert_eq!(map_line(&h, 3.0, false), 1.0);
        // Inside the inserted lines, the left stays at the gap.
        assert_eq!(map_line(&h, 2.0, false), 1.0);
    }

    #[test]
    fn line_starts_and_bytes() {
        assert_eq!(line_starts("a\nbc\n"), vec![0, 2]);
        assert_eq!(line_starts("a\nbc"), vec![0, 2]);
        assert_eq!(line_starts(""), Vec::<usize>::new());
        assert_eq!(line_bytes("a\nbc\nd", 1..2), 2..5);
        assert_eq!(line_bytes("a\nbc\nd", 3..3), 6..6);
    }
}
