//! Find in Files and Find File Name: search the project's folders for text
//! in files, or for file names (Edit ▸ Find in Files…, ⇧⌘F).
//!
//! The walk respects `.gitignore` and the other ignore files, as the Files
//! tab does, unless ignored files are asked for; `.git` is always skipped.
//! It runs on several threads and hands each file's matches over as soon as
//! they are found, so the list fills while the search runs. A search stops
//! early when cancelled or once [`MAX_MATCHES`] matches are found.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use ignore::{WalkBuilder, WalkState};
use regex::{Regex, RegexBuilder};

/// A search stops after this many matches (lines, or file names).
pub const MAX_MATCHES: usize = 2000;
/// At most this many matching lines are listed per file.
pub const MAX_LINES_PER_FILE: usize = 200;
/// Larger files are skipped (logs, dumps, bundles).
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Long lines are cut to about this many characters around the match.
const MAX_LINE_CHARS: usize = 220;

/// What to look in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The text inside files.
    #[default]
    Contents,
    /// File names (or relative paths, when the query has a `/`).
    Names,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// Also files that `.gitignore` and the other ignore files leave out.
    pub include_ignored: bool,
}

/// One matching line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineMatch {
    /// 1-based.
    pub line: u32,
    /// 1-based, in characters, of the first match on the line.
    pub column: u32,
    /// The line, without its indentation, cut around the match when long.
    pub text: String,
    /// The matches in `text`, as byte ranges.
    pub ranges: Vec<Range<usize>>,
}

/// A file with matches: its lines (contents), or where its name matches
/// (names).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatch {
    /// Which of the searched folders it is in.
    pub root: usize,
    /// Relative to that folder.
    pub rel: PathBuf,
    pub lines: Vec<LineMatch>,
    /// Names mode: the matches in the shown label (the file name, or the
    /// relative path for a query with `/`), as byte ranges.
    pub name_ranges: Vec<Range<usize>>,
    /// Contents mode: more lines matched than are listed.
    pub more_lines: bool,
}

impl FileMatch {
    /// The matches it counts for.
    pub fn count(&self) -> usize {
        if self.lines.is_empty() { 1 } else { self.lines.len() }
    }
}

/// How a search went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub files_searched: usize,
    pub files_matched: usize,
    pub matches: usize,
    /// Stopped at [`MAX_MATCHES`].
    pub truncated: bool,
    pub cancelled: bool,
}

/// The regular expression for a query: the text as typed (or as a regex),
/// for whole words only, and ignoring case unless asked not to.
pub fn matcher(text: &str, options: Options) -> Result<Regex, String> {
    if text.is_empty() {
        return Err("Type something to find.".to_owned());
    }
    let pattern = if options.regex {
        text.to_owned()
    } else {
        regex::escape(text)
    };
    let pattern = if options.whole_word {
        format!(r"\b(?:{pattern})\b")
    } else {
        pattern
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(!options.match_case)
        .size_limit(8 * 1024 * 1024)
        .build()
        .map_err(|e| match e {
            regex::Error::Syntax(s) => {
                // The last line of the parser's message says what is wrong.
                let why = s.lines().last().unwrap_or("").trim().trim_start_matches("error: ");
                format!("Not a valid regular expression: {why}")
            }
            _ => "The regular expression is too large.".to_owned(),
        })
}

/// Which files to search: "*.rs, *.toml" keeps those, "!*.lock" leaves
/// some out. A pattern with `/` is matched against the path from the
/// project folder ("src/**/*.ts"), others against the file name. Empty:
/// every file.
#[derive(Clone, Debug, Default)]
pub struct Mask {
    include_names: Option<GlobSet>,
    include_paths: Option<GlobSet>,
    exclude_names: Option<GlobSet>,
    exclude_paths: Option<GlobSet>,
}

impl Mask {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut sets: [Vec<String>; 4] = Default::default();
        for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (exclude, glob) = match part.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, part),
            };
            if glob.is_empty() {
                continue;
            }
            let by_path = glob.contains('/');
            let i = usize::from(exclude) * 2 + usize::from(by_path);
            sets[i].push(glob.trim_start_matches("./").to_owned());
        }
        let build = |globs: &[String]| -> Result<Option<GlobSet>, String> {
            if globs.is_empty() {
                return Ok(None);
            }
            let mut b = GlobSetBuilder::new();
            for g in globs {
                let glob = GlobBuilder::new(g)
                    .case_insensitive(true)
                    .literal_separator(false)
                    .build()
                    .map_err(|_| format!("“{g}” isn't a valid file mask."))?;
                b.add(glob);
            }
            b.build().map(Some).map_err(|e| e.to_string())
        };
        Ok(Self {
            include_names: build(&sets[0])?,
            include_paths: build(&sets[1])?,
            exclude_names: build(&sets[2])?,
            exclude_paths: build(&sets[3])?,
        })
    }

    /// Whether a file (its path from the project folder) is searched.
    pub fn allows(&self, rel: &Path) -> bool {
        let name = rel.file_name().map(Path::new).unwrap_or(rel);
        let hit = |set: &Option<GlobSet>, p: &Path| set.as_ref().is_some_and(|s| s.is_match(p));
        if hit(&self.exclude_names, name) || hit(&self.exclude_paths, rel) {
            return false;
        }
        let any_include = self.include_names.is_some() || self.include_paths.is_some();
        !any_include || hit(&self.include_names, name) || hit(&self.include_paths, rel)
    }
}

/// A search to run: where, what (the query as typed, and its matcher),
/// and which files.
pub struct Request {
    pub roots: Vec<PathBuf>,
    pub mode: Mode,
    pub query: String,
    pub regex: Regex,
    pub mask: Mask,
    pub options: Options,
}

/// Search `request.roots` and hand each file with matches to `found` (from
/// any of the walk's threads) as soon as it is done. `found` returning
/// false, or `cancel` becoming true, stops the search.
pub fn search(request: &Request, cancel: &AtomicBool, found: &(dyn Fn(FileMatch) -> bool + Sync)) -> Summary {
    let Request {
        roots,
        mode,
        query,
        regex,
        mask,
        options,
    } = request;
    let (mode, options) = (*mode, *options);
    let searched = AtomicUsize::new(0);
    let matched = AtomicUsize::new(0);
    let matches = AtomicUsize::new(0);
    let full = AtomicBool::new(false);
    let by_path = query.contains('/');
    for (i, root) in roots.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) || full.load(Ordering::Relaxed) {
            break;
        }
        let respect = !options.include_ignored;
        let walker = WalkBuilder::new(root)
            .hidden(false)
            .git_ignore(respect)
            .git_global(respect)
            .git_exclude(respect)
            .ignore(respect)
            .parents(respect)
            .require_git(false)
            .filter_entry(|e| e.file_name() != ".git")
            .build_parallel();
        walker.run(|| {
            let (searched, matched, matches, full) = (&searched, &matched, &matches, &full);
            Box::new(move |entry| {
                if cancel.load(Ordering::Relaxed) || full.load(Ordering::Relaxed) {
                    return WalkState::Quit;
                }
                let Ok(entry) = entry else {
                    return WalkState::Continue;
                };
                if !entry.file_type().is_some_and(|t| t.is_file()) {
                    return WalkState::Continue;
                }
                let path = entry.path();
                let Ok(rel) = path.strip_prefix(root) else {
                    return WalkState::Continue;
                };
                if !mask.allows(rel) {
                    return WalkState::Continue;
                }
                searched.fetch_add(1, Ordering::Relaxed);
                let hit = match mode {
                    Mode::Names => match_name(rel, by_path, regex).map(|name_ranges| FileMatch {
                        root: i,
                        rel: rel.to_path_buf(),
                        lines: Vec::new(),
                        name_ranges,
                        more_lines: false,
                    }),
                    Mode::Contents => search_file(path, regex).map(|(lines, more_lines)| FileMatch {
                        root: i,
                        rel: rel.to_path_buf(),
                        lines,
                        name_ranges: Vec::new(),
                        more_lines,
                    }),
                };
                let Some(hit) = hit else {
                    return WalkState::Continue;
                };
                let n = hit.count();
                let total = matches.fetch_add(n, Ordering::Relaxed) + n;
                matched.fetch_add(1, Ordering::Relaxed);
                if !found(hit) {
                    return WalkState::Quit;
                }
                if total >= MAX_MATCHES {
                    full.store(true, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                WalkState::Continue
            })
        });
    }
    Summary {
        files_searched: searched.into_inner(),
        files_matched: matched.into_inner(),
        matches: matches.into_inner(),
        truncated: full.into_inner(),
        cancelled: cancel.load(Ordering::Relaxed),
    }
}

/// Names mode: where the query matches the file's name (or its relative
/// path, for a query with `/`). `None` when it doesn't.
fn match_name(rel: &Path, by_path: bool, regex: &Regex) -> Option<Vec<Range<usize>>> {
    let label = if by_path {
        rel.to_string_lossy().replace('\\', "/")
    } else {
        rel.file_name()?.to_string_lossy().into_owned()
    };
    let ranges: Vec<Range<usize>> = regex
        .find_iter(&label)
        .filter(|m| !m.is_empty())
        .map(|m| m.range())
        .collect();
    (!ranges.is_empty()).then_some(ranges)
}

/// Contents mode: the file's matching lines, skipping large and binary
/// files. `None` when nothing matches.
fn search_file(path: &Path, regex: &Regex) -> Option<(Vec<LineMatch>, bool)> {
    let size = std::fs::metadata(path).ok()?.len();
    if size > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    // Most files don't match: one pass over the whole text first.
    if !regex.is_match(&text) {
        return None;
    }
    Some(match_lines(&text, regex))
}

/// The matching lines of `text`, at most [`MAX_LINES_PER_FILE`], and
/// whether there were more.
pub fn match_lines(text: &str, regex: &Regex) -> (Vec<LineMatch>, bool) {
    let mut out = Vec::new();
    for (n, raw) in text.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let ranges: Vec<Range<usize>> = regex
            .find_iter(line)
            .filter(|m| !m.is_empty())
            .map(|m| m.range())
            .collect();
        let Some(first) = ranges.first() else {
            continue;
        };
        if out.len() == MAX_LINES_PER_FILE {
            return (out, true);
        }
        let column = line[..first.start].chars().count() + 1;
        let (text, ranges) = shown_line(line, &ranges);
        out.push(LineMatch {
            line: u32::try_from(n + 1).unwrap_or(u32::MAX),
            column: u32::try_from(column).unwrap_or(u32::MAX),
            text,
            ranges,
        });
    }
    (out, false)
}

/// The line as listed: without its indentation, and cut to about
/// [`MAX_LINE_CHARS`] around the first match ("…" where cut), with the
/// match ranges moved to fit.
fn shown_line(line: &str, ranges: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
    let indent = line.len() - line.trim_start().len();
    let first = ranges.first().map_or(indent, |r| r.start);
    let mut start = indent.min(first);
    let mut end = line.trim_end().len().max(ranges.last().map_or(0, |r| r.end));
    if line[start..end].chars().count() > MAX_LINE_CHARS {
        // Some context before the match, the rest after it.
        let before: usize = line[start..first].chars().rev().take(40).map(char::len_utf8).sum();
        start = first - before;
        let after: usize = line[start..]
            .chars()
            .take(MAX_LINE_CHARS)
            .map(char::len_utf8)
            .sum();
        end = start + after;
    }
    let mut text = String::new();
    let lead = if start > indent { "…" } else { "" };
    text.push_str(lead);
    text.push_str(&line[start..end]);
    if end < line.trim_end().len() {
        text.push('…');
    }
    let shift = lead.len();
    let moved = ranges
        .iter()
        .filter(|r| r.start >= start && r.end <= end)
        .map(|r| (r.start - start + shift)..(r.end - start + shift))
        .collect();
    (text, moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn opts() -> Options {
        Options::default()
    }

    fn run(roots: &[PathBuf], mode: Mode, query: &str, options: Options, mask: &str) -> (Vec<FileMatch>, Summary) {
        let regex = matcher(query, options).unwrap_or_else(|e| panic!("{e}"));
        let mask = Mask::parse(mask).unwrap_or_else(|e| panic!("{e}"));
        let out = Mutex::new(Vec::new());
        let cancel = AtomicBool::new(false);
        let request = Request {
            roots: roots.to_vec(),
            mode,
            query: query.to_owned(),
            regex,
            mask,
            options,
        };
        let summary = search(&request, &cancel, &|m| out.lock().map(|mut v| v.push(m)).is_ok());
        let mut found = out.into_inner().unwrap_or_default();
        found.sort_by(|a, b| a.rel.cmp(&b.rel));
        (found, summary)
    }

    fn tree() -> anyhow::Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::create_dir_all(root.join("src/net"))?;
        std::fs::create_dir_all(root.join(".git"))?;
        std::fs::write(root.join(".gitignore"), ".env\ntarget/\n")?;
        std::fs::write(root.join(".env"), "API_KEY=secret\n")?;
        std::fs::write(root.join("src/main.rs"), "fn main() {\n    let api = Api::new();\n    api.run();\n}\n")?;
        std::fs::write(root.join("src/net/api.rs"), "pub struct Api;\n// rapid\n")?;
        std::fs::write(root.join("README.md"), "The API.\r\n")?;
        std::fs::write(root.join("logo.png"), b"\x89PNG\0\0api")?;
        std::fs::write(root.join(".git/config"), "api")?;
        Ok(dir)
    }

    #[test]
    fn finds_text_in_files() -> anyhow::Result<()> {
        let dir = tree()?;
        let roots = vec![dir.path().to_path_buf()];
        let (found, summary) = run(&roots, Mode::Contents, "api", opts(), "");
        let files: Vec<String> = found.iter().map(|f| f.rel.display().to_string()).collect();
        // Not .env (ignored), the PNG (binary) or .git.
        assert_eq!(files, vec!["README.md", "src/main.rs", "src/net/api.rs"]);
        assert_eq!(summary.matches, 5);
        let main = &found[1];
        assert_eq!(main.lines[0].line, 2);
        assert_eq!(main.lines[0].column, 9);
        // Indentation is dropped, and the ranges follow.
        assert_eq!(main.lines[0].text, "let api = Api::new();");
        assert_eq!(main.lines[0].ranges, vec![4..7, 10..13]);
        // CRLF lines lose their \r.
        assert_eq!(found[0].lines[0].text, "The API.");

        let case = Options { match_case: true, ..opts() };
        let (found, _) = run(&roots, Mode::Contents, "Api", case, "");
        assert_eq!(found.iter().map(|f| f.count()).sum::<usize>(), 2);

        let word = Options { whole_word: true, ..opts() };
        let (found, _) = run(&roots, Mode::Contents, "api", word, "*.rs");
        // "rapid" is not the word "api".
        assert_eq!(found.iter().map(|f| f.count()).sum::<usize>(), 3);

        let ignored = Options { include_ignored: true, ..opts() };
        let (found, _) = run(&roots, Mode::Contents, "secret", ignored, "");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rel, PathBuf::from(".env"));
        Ok(())
    }

    #[test]
    fn finds_file_names() -> anyhow::Result<()> {
        let dir = tree()?;
        let roots = vec![dir.path().to_path_buf()];
        let (found, _) = run(&roots, Mode::Names, "api", opts(), "");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rel, PathBuf::from("src/net/api.rs"));
        assert_eq!(found[0].name_ranges, vec![0..3]);
        // .env is ignored unless asked for.
        assert!(run(&roots, Mode::Names, ".env", opts(), "").0.is_empty());
        let ignored = Options { include_ignored: true, ..opts() };
        assert_eq!(run(&roots, Mode::Names, "env", ignored, "").0.len(), 1);
        // A query with / matches the path.
        let (found, _) = run(&roots, Mode::Names, "net/a", opts(), "");
        assert_eq!(found[0].name_ranges, vec![4..9]);
        let regex = Options { regex: true, ..opts() };
        let (found, _) = run(&roots, Mode::Names, r"^(main|readme)\.", regex, "");
        assert_eq!(found.len(), 2);
        Ok(())
    }

    #[test]
    fn masks_and_bad_queries() -> anyhow::Result<()> {
        let mask = Mask::parse("*.rs, src/**/*.md, !*_test.rs").map_err(anyhow::Error::msg)?;
        assert!(mask.allows(Path::new("src/main.rs")));
        assert!(mask.allows(Path::new("src/docs/a.md")));
        assert!(!mask.allows(Path::new("README.md")));
        assert!(!mask.allows(Path::new("src/main_test.rs")));
        let only_out = Mask::parse("!*.lock").map_err(anyhow::Error::msg)?;
        assert!(only_out.allows(Path::new("a.rs")));
        assert!(!only_out.allows(Path::new("Cargo.lock")));
        assert!(Mask::parse("a[").is_err_and(|e| e.contains("a[")));
        assert!(matcher("", opts()).is_err());
        let bad = Options { regex: true, ..opts() };
        assert!(matcher("(unclosed", bad).is_err_and(|e| e.starts_with("Not a valid regular expression")));
        // Plain text is taken literally.
        assert!(matcher("a.b(", opts()).is_ok_and(|r| r.is_match("x a.b( y") && !r.is_match("axb(")));
        Ok(())
    }

    #[test]
    fn long_lines_are_cut_around_the_match() {
        let regex = matcher("needle", opts()).unwrap_or_else(|e| panic!("{e}"));
        let line = format!("{}needle{}", "a".repeat(500), "b".repeat(500));
        let (lines, more) = match_lines(&line, &regex);
        assert!(!more);
        let l = &lines[0];
        assert_eq!(l.column, 501);
        assert!(l.text.starts_with('…') && l.text.ends_with('…'));
        assert!(l.text.chars().count() <= MAX_LINE_CHARS + 2);
        let r = l.ranges[0].clone();
        assert_eq!(&l.text[r], "needle");
        let many = "x\n".repeat(MAX_LINES_PER_FILE + 5);
        let (lines, more) = match_lines(&many, &matcher("x", opts()).unwrap_or_else(|e| panic!("{e}")));
        assert_eq!(lines.len(), MAX_LINES_PER_FILE);
        assert!(more);
    }
}
