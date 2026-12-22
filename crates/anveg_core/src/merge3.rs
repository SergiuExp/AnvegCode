//! The model behind the three-pane merge view: a conflicted file's common
//! ancestor (base), your version and their version, split into changes.
//!
//! - A change only one side made is **non-conflicting**: the result takes
//!   it as is (as `git merge` does).
//! - The same change on both sides is non-conflicting too.
//! - Different changes to the same lines are a **conflict**: the result
//!   keeps the base's lines until you choose. Changes on touching lines
//!   conflict too, as in git.
//!
//! Lines are counted from 0 and include their line endings (as in
//! [`crate::side_diff`]). The result's line ranges follow edits made to
//! it with [`follow_edit`].

use std::ops::Range;

use crate::side_diff::{self, LineEdit, changes};

/// What kind of change a chunk is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Only your side changed these lines.
    Ours,
    /// Only their side changed them.
    Theirs,
    /// Both sides made the same change.
    Both,
    /// The sides changed them differently.
    Conflict,
}

/// One change, as line ranges in the three versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub base: Range<usize>,
    pub ours: Range<usize>,
    pub theirs: Range<usize>,
    pub kind: Kind,
}

impl Chunk {
    pub fn is_conflict(&self) -> bool {
        self.kind == Kind::Conflict
    }
}

/// The text of `lines` in `text`.
pub fn lines_text(text: &str, lines: Range<usize>) -> &str {
    &text[side_diff::line_bytes(text, lines)]
}

/// The changes of a three-way merge, top to bottom.
pub fn chunks(base: &str, ours: &str, theirs: &str) -> Vec<Chunk> {
    let a = changes(base, ours);
    let b = changes(base, theirs);
    // Every change, in base order, tagged with its side (0 ours, 1 theirs).
    let mut all: Vec<(usize, Range<usize>)> = a
        .iter()
        .map(|(x, _)| (0, x.clone()))
        .chain(b.iter().map(|(x, _)| (1, x.clone())))
        .collect();
    all.sort_by_key(|(side, r)| (r.start, r.end, *side));
    // Group changes that overlap or touch in the base.
    let mut groups: Vec<(Range<usize>, [bool; 2])> = Vec::new();
    for (side, r) in all {
        match groups.last_mut() {
            Some((g, sides)) if r.start <= g.end => {
                g.end = g.end.max(r.end);
                sides[side] = true;
            }
            _ => {
                let mut sides = [false; 2];
                sides[side] = true;
                groups.push((r, sides));
            }
        }
    }
    // Where a group's base lines fall on one side: that side's changes
    // before the group shift it, the ones in it grow or shrink it. (A
    // change is in the group when it starts inside it, ends included.)
    let map = |side: &[(Range<usize>, Range<usize>)], g: &Range<usize>| -> Range<usize> {
        let (mut before, mut inside) = (0isize, 0isize);
        for (x, y) in side {
            let grow = y.len() as isize - x.len() as isize;
            if x.start < g.start {
                before += grow;
            } else if x.start <= g.end {
                inside += grow;
            }
        }
        let start = (g.start as isize + before).max(0) as usize;
        let end = (g.end as isize + before + inside).max(start as isize) as usize;
        start..end
    };
    groups
        .into_iter()
        .map(|(g, sides)| {
            let ours_r = map(&a, &g);
            let theirs_r = map(&b, &g);
            let kind = match sides {
                [true, false] => Kind::Ours,
                [false, true] => Kind::Theirs,
                _ => {
                    if lines_text(ours, ours_r.clone()) == lines_text(theirs, theirs_r.clone()) {
                        Kind::Both
                    } else {
                        Kind::Conflict
                    }
                }
            };
            Chunk {
                base: g,
                ours: ours_r,
                theirs: theirs_r,
                kind,
            }
        })
        .collect()
}

/// The result to start from: the base with every non-conflicting change
/// applied, conflicts left as in the base. Also each chunk's line range in
/// the result.
pub fn initial_result(
    base: &str,
    ours: &str,
    theirs: &str,
    chunks: &[Chunk],
) -> (String, Vec<Range<usize>>) {
    let mut out = String::with_capacity(base.len().max(ours.len()));
    let mut ranges = Vec::with_capacity(chunks.len());
    let mut base_line = 0;
    let mut out_line = 0;
    let count = |s: &str| side_diff::line_starts(s).len();
    for c in chunks {
        let same = lines_text(base, base_line..c.base.start);
        out.push_str(same);
        out_line += c.base.start - base_line;
        let text = match c.kind {
            Kind::Ours | Kind::Both => lines_text(ours, c.ours.clone()),
            Kind::Theirs => lines_text(theirs, c.theirs.clone()),
            Kind::Conflict => lines_text(base, c.base.clone()),
        };
        // A chunk's text may lack a final newline only at the end of the
        // file; anything after it then starts on a new line.
        out.push_str(text);
        let n = count(text);
        ranges.push(out_line..out_line + n);
        out_line += n;
        base_line = c.base.end;
    }
    out.push_str(lines_text(base, base_line..count(base)));
    (out, ranges)
}

/// After an edit of the result replaced the lines `old` with `new`, move
/// each chunk's range in it: lines before an edit stay, lines after it
/// shift, and an edit that touches a chunk grows or shrinks it.
pub fn follow_edit(edit: LineEdit, old: &str, new: &str, ranges: &mut [Range<usize>]) {
    let at = |r: Range<usize>| r.start + edit.start..r.end + edit.start;
    let edits: Vec<_> = changes(old, new).into_iter().map(|(x, y)| (at(x), at(y))).collect();
    if edits.is_empty() {
        return;
    }
    let shift = |line: usize, delta: isize| (line as isize + delta).max(0) as usize;
    // A start: edits before it shift it; one around it moves it to the
    // edit's new start; one right at it belongs to the chunk.
    let map_start = |s: usize| -> usize {
        let mut delta = 0;
        for (x, y) in &edits {
            if x.start >= s {
                break;
            }
            if x.end <= s {
                delta += y.len() as isize - x.len() as isize;
                continue;
            }
            return y.start;
        }
        shift(s, delta)
    };
    // An end: edits up to it shift it; one around it, or lines inserted
    // right at it, extend the chunk to the edit's new end.
    let map_end = |e: usize| -> usize {
        let mut delta = 0;
        for (x, y) in &edits {
            if x.start > e || (x.start == e && !x.is_empty()) {
                break;
            }
            if x.is_empty() && x.start == e {
                return y.end;
            }
            if x.end <= e {
                delta += y.len() as isize - x.len() as isize;
                continue;
            }
            return y.end;
        }
        shift(e, delta)
    };
    for r in ranges.iter_mut() {
        let start = map_start(r.start);
        let end = map_end(r.end).max(start);
        *r = start..end;
    }
}

/// Replacing whole lines of a text: which bytes go, what comes instead,
/// and how many lines that is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Splice {
    pub bytes: Range<usize>,
    pub text: String,
    pub lines: usize,
}

/// Replace `lines` of `text` with `with` (whole lines). The line structure
/// is kept: text after the replacement still starts on its own line, and
/// lines added after a last line without a newline start on a new one.
pub fn splice_lines(text: &str, lines: Range<usize>, with: &str) -> Splice {
    let bytes = side_diff::line_bytes(text, lines);
    let mut out = String::with_capacity(with.len() + 1);
    let after_unterminated = bytes.start == text.len() && !text.is_empty() && !text.ends_with('\n');
    if after_unterminated && !with.is_empty() {
        out.push('\n');
    }
    out.push_str(with);
    if !with.is_empty() && !with.ends_with('\n') && bytes.end < text.len() {
        out.push('\n');
    }
    Splice {
        bytes,
        text: out,
        lines: side_diff::line_starts(with).len(),
    }
}

/// Whether the text still holds git's conflict markers (`<<<<<<<`,
/// `=======`, `>>>>>>>` at the start of a line).
pub fn has_markers(text: &str) -> bool {
    let mut open = false;
    for line in text.lines() {
        if line.starts_with("<<<<<<< ") || line == "<<<<<<<" {
            open = true;
        } else if open && (line.starts_with(">>>>>>> ") || line == ">>>>>>>") {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "a\nb\nc\nd\ne\nf\ng\n";

    #[test]
    fn one_sided_changes_merge_and_overlaps_conflict() {
        // Ours changes b; theirs changes f: no conflict.
        let ours = "a\nB\nc\nd\ne\nf\ng\n";
        let theirs = "a\nb\nc\nd\ne\nF\ng\n";
        let c = chunks(BASE, ours, theirs);
        assert_eq!(c.len(), 2);
        assert_eq!(
            (c[0].kind, c[0].base.clone(), c[0].ours.clone()),
            (Kind::Ours, 1..2, 1..2)
        );
        assert_eq!((c[1].kind, c[1].theirs.clone()), (Kind::Theirs, 5..6));
        let (result, ranges) = initial_result(BASE, ours, theirs, &c);
        assert_eq!(result, "a\nB\nc\nd\ne\nF\ng\n");
        assert_eq!(ranges, vec![1..2, 5..6]);
        // Both change d differently: a conflict; the result keeps d.
        let ours = "a\nb\nc\nD1\ne\nf\ng\n";
        let theirs = "a\nb\nc\nD2\nD2b\ne\nf\ng\n";
        let c = chunks(BASE, ours, theirs);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, Kind::Conflict);
        assert_eq!((c[0].ours.clone(), c[0].theirs.clone()), (3..4, 3..5));
        let (result, ranges) = initial_result(BASE, ours, theirs, &c);
        assert_eq!(result, BASE);
        assert_eq!(ranges, vec![3..4]);
    }

    #[test]
    fn the_same_change_on_both_sides_is_no_conflict() {
        let both = "a\nb\nX\nd\ne\nf\ng\n";
        let c = chunks(BASE, both, both);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, Kind::Both);
        assert_eq!(initial_result(BASE, both, both, &c).0, both);
    }

    #[test]
    fn touching_changes_conflict_like_git() {
        let ours = "a\nB\nc\nd\ne\nf\ng\n";
        let theirs = "a\nb\nC\nd\ne\nf\ng\n";
        let c = chunks(BASE, ours, theirs);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, Kind::Conflict);
        assert_eq!(c[0].base, 1..3);
        assert_eq!((c[0].ours.clone(), c[0].theirs.clone()), (1..3, 1..3));
    }

    #[test]
    fn insertions_and_deletions_shift_later_chunks() {
        // Ours inserts two lines after a; theirs deletes f.
        let ours = "a\nx\ny\nb\nc\nd\ne\nf\ng\n";
        let theirs = "a\nb\nc\nd\ne\ng\n";
        let c = chunks(BASE, ours, theirs);
        assert_eq!(c.len(), 2);
        assert_eq!(
            (c[0].base.clone(), c[0].ours.clone(), c[0].theirs.clone()),
            (1..1, 1..3, 1..1)
        );
        assert_eq!(
            (c[1].base.clone(), c[1].ours.clone(), c[1].theirs.clone()),
            (5..6, 7..8, 5..5)
        );
        let (result, ranges) = initial_result(BASE, ours, theirs, &c);
        assert_eq!(result, "a\nx\ny\nb\nc\nd\ne\ng\n");
        assert_eq!(ranges, vec![1..3, 7..7]);
    }

    #[test]
    fn insertions_at_the_same_place_conflict() {
        let ours = "a\nmine\nb\nc\nd\ne\nf\ng\n";
        let theirs = "a\ntheirs\nb\nc\nd\ne\nf\ng\n";
        let c = chunks(BASE, ours, theirs);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, Kind::Conflict);
        assert_eq!(
            (c[0].base.clone(), c[0].ours.clone(), c[0].theirs.clone()),
            (1..1, 1..2, 1..2)
        );
        let (result, ranges) = initial_result(BASE, ours, theirs, &c);
        assert_eq!(result, BASE);
        assert_eq!(ranges, vec![1..1]);
    }

    #[test]
    fn a_missing_final_newline() {
        let base = "a\nb";
        let ours = "a\nB";
        let theirs = "A\nb";
        let c = chunks(base, ours, theirs);
        // Touching lines: a conflict.
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, Kind::Conflict);
        let base = "a\nb\nc";
        let ours = "A\nb\nc";
        let theirs = "a\nb\nC";
        let c = chunks(base, ours, theirs);
        assert_eq!(c.len(), 2);
        assert_eq!(initial_result(base, ours, theirs, &c).0, "A\nb\nC");
    }

    /// Follow a change of the whole text.
    fn follow_all(old: &str, new: &str, ranges: &mut [Range<usize>]) {
        let count = |s: &str| side_diff::line_starts(s).len();
        let edit = LineEdit { start: 0, old_end: count(old), new_end: count(new) };
        follow_edit(edit, old, new, ranges);
    }

    #[test]
    fn only_the_edited_lines_are_needed() {
        // Line 2 of a, b, c, d, e becomes two lines.
        let edit = LineEdit { start: 2, old_end: 3, new_end: 4 };
        let (mut some, mut all) = (vec![0..1, 2..3, 4..5], vec![0..1, 2..3, 4..5]);
        follow_edit(edit, "c\n", "c\nx\n", &mut some);
        follow_all("a\nb\nc\nd\ne\n", "a\nb\nc\nx\nd\ne\n", &mut all);
        assert_eq!(some, all);
        assert_eq!(some, vec![0..1, 2..4, 5..6]);
    }

    #[test]
    fn ranges_follow_edits() {
        let old = "a\nb\nc\nd\ne\n";
        let mut r = vec![1..2, 3..4];
        // Insert two lines before the first chunk: both shift.
        follow_all(old, "x\ny\na\nb\nc\nd\ne\n", &mut r);
        assert_eq!(r, vec![3..4, 5..6]);
        // Edit inside the first chunk (one line becomes three).
        let mut r = vec![1..2, 3..4];
        follow_all(old, "a\nb1\nb2\nb3\nc\nd\ne\n", &mut r);
        assert_eq!(r, vec![1..4, 5..6]);
        // Delete the line between the chunks.
        let mut r = vec![1..2, 3..4];
        follow_all(old, "a\nb\nd\ne\n", &mut r);
        assert_eq!(r, vec![1..2, 2..3]);
        // An empty chunk (a deletion) grows when lines are typed into it.
        let mut r = vec![0..1, 2..2];
        follow_all(old, "a\nb\nnew\nc\nd\ne\n", &mut r);
        assert_eq!(r, vec![0..1, 2..3]);
    }

    /// `text` with `splice` done.
    fn apply_splice(text: &str, splice: &Splice) -> String {
        let mut out = String::with_capacity(text.len() + splice.text.len());
        out.push_str(&text[..splice.bytes.start]);
        out.push_str(&splice.text);
        out.push_str(&text[splice.bytes.end..]);
        out
    }

    #[test]
    fn replacing_lines() {
        let r = |text: &str, lines, with: &str| {
            let sp = splice_lines(text, lines, with);
            (apply_splice(text, &sp), sp.lines)
        };
        assert_eq!(r("a\nb\nc\n", 1..2, "x\ny\n"), ("a\nx\ny\nc\n".into(), 2));
        assert_eq!(r("a\nb\nc\n", 1..2, ""), ("a\nc\n".into(), 0));
        assert_eq!(r("a\nb\nc\n", 3..3, "d\n"), ("a\nb\nc\nd\n".into(), 1));
        // Text without a final newline in the middle gets one.
        assert_eq!(r("a\nb\nc\n", 1..2, "x"), ("a\nx\nc\n".into(), 1));
        // Appending after a last line without a newline.
        assert_eq!(r("a\nb", 2..2, "c"), ("a\nb\nc".into(), 1));
    }

    #[test]
    fn conflict_markers() {
        assert!(has_markers(
            "a\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> other\n"
        ));
        assert!(!has_markers("a\n=======\nb\n"));
        assert!(!has_markers("<<<<<<< not closed\n"));
    }

    /// Random small files: wherever git merges cleanly, so do we, with the
    /// same text; and we see a conflict exactly where git does.
    #[test]
    fn agrees_with_git_merge_file() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let d = dir.path();
        let mut seed: u64 = 12345;
        let mut rnd = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..400 {
            let base: Vec<String> = (0..rnd(8) + 1).map(|i| format!("l{i}")).collect();
            let mut mutate = |v: &Vec<String>, tag: &str| {
                let mut v = v.clone();
                for _ in 0..rnd(3) {
                    let at = rnd(v.len() as u64 + 1) as usize;
                    match rnd(3) {
                        0 if at < v.len() => {
                            v.remove(at);
                        }
                        1 if at < v.len() => v[at] = format!("{tag}{}", rnd(3)),
                        _ => v.insert(at, format!("{tag}{}", rnd(3))),
                    }
                }
                v
            };
            let (ours, theirs) = (mutate(&base, "o"), mutate(&base, "t"));
            let join = |v: &Vec<String>| v.iter().map(|l| format!("{l}\n")).collect::<String>();
            let (b, o, t) = (join(&base), join(&ours), join(&theirs));
            std::fs::write(d.join("o"), &o)?;
            std::fs::write(d.join("b"), &b)?;
            std::fs::write(d.join("t"), &t)?;
            let out = std::process::Command::new("git")
                .args(["merge-file", "-p", "o", "b", "t"])
                .current_dir(d)
                .output()?;
            let git_clean = out.status.code() == Some(0);
            let c = chunks(&b, &o, &t);
            assert_eq!(
                git_clean,
                !c.iter().any(Chunk::is_conflict),
                "{b:?} {o:?} {t:?}"
            );
            if git_clean {
                let (result, _) = initial_result(&b, &o, &t, &c);
                assert_eq!(String::from_utf8_lossy(&out.stdout), result);
            }
        }
        Ok(())
    }
}
