//! Toolbar command lines: which programs a line runs, whether each one
//! exists, and completions while it is typed.
//!
//! A command is typed into an interactive login shell in the project's main
//! folder, so a program can be a shell builtin, a file in the project
//! (`./build.sh`), anything on the login shell's `PATH`, or an alias or
//! function from the user's shell files. The first three are checked here
//! from an [`Index`]; the last needs the shell itself ([`shell_knows`]).
//!
//! The line is split the way a shell would, roughly: quotes, `&&`, `||`,
//! `;`, `|`, `&`, redirections and `VAR=value` prefixes are understood;
//! words with `$` or backquotes are not checked.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::claude_env::{EnvMap, INHERITED_CLAUDE_MARKERS, output_with_timeout};

/// Shell builtins and keywords (POSIX, bash and zsh) a command can start
/// with.
pub const BUILTINS: &[&str] = &[
    "!", ".", ":", "[", "[[", "{", "alias", "autoload", "bg", "bindkey", "break", "builtin",
    "case", "cd", "command", "continue", "declare", "dirs", "disown", "do", "done", "echo", "elif",
    "else", "emulate", "esac", "eval", "exec", "exit", "export", "false", "fc", "fg", "fi", "for",
    "function", "getopts", "hash", "history", "if", "jobs", "kill", "let", "local", "noglob",
    "nocorrect", "popd", "print", "printf", "pushd", "pwd", "read", "readonly", "rehash",
    "return", "select", "set", "setopt", "shift", "source", "test", "then", "time", "times",
    "trap", "true", "type", "typeset", "ulimit", "umask", "unalias", "unset", "unsetopt", "until",
    "wait", "whence", "where", "which", "while",
];

/// Words after which the next word is a program again (`sudo make`,
/// `time cargo test`, `if test …; then …`).
const PREFIXES: &[&str] = &[
    "!", "builtin", "caffeinate", "command", "do", "elif", "else", "env", "exec", "if", "nice",
    "nohup", "noglob", "nocorrect", "sudo", "then", "time", "until", "while", "xargs", "{",
];

/// A word of a command line, unquoted, with where it is in the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    /// Byte range in the line, quotes included.
    pub start: usize,
    pub end: usize,
    /// Has `$…` or backquotes: its value is only known when it runs.
    pub dynamic: bool,
    /// The file of a redirection (`> out.txt`), not an argument.
    pub redirect: bool,
}

/// The words of one simple command, between `&&`, `||`, `;`, `|`, `&`.
pub type Segment = Vec<Word>;

/// The line split into segments of words. `open` is true when the line
/// ends inside quotes; `ends_word` when its last character ends a word
/// (a space or an operator), so the next word is empty.
pub struct Split {
    pub segments: Vec<Segment>,
    pub open: bool,
    pub ends_word: bool,
}

pub fn split(line: &str) -> Split {
    let mut segments: Vec<Segment> = vec![Vec::new()];
    let mut word: Option<Word> = None;
    let mut quote: Option<char> = None;
    let mut redirect_next = false;
    let mut chars = line.char_indices().peekable();
    let finish = |word: &mut Option<Word>, segments: &mut Vec<Segment>, end: usize| {
        if let Some(mut w) = word.take() {
            w.end = end;
            if let Some(seg) = segments.last_mut() {
                seg.push(w);
            }
        }
    };
    let mut ends_word = true;
    while let Some((i, ch)) = chars.next() {
        ends_word = false;
        if let Some(q) = quote {
            let w = word.get_or_insert_with(|| new_word(i, redirect_next));
            if ch == q {
                quote = None;
            } else if ch == '\\' && q == '"' {
                if let Some((_, next)) = chars.next() {
                    w.text.push(next);
                }
            } else {
                if ch == '$' && q == '"' || ch == '`' {
                    w.dynamic = true;
                }
                w.text.push(ch);
            }
            continue;
        }
        match ch {
            ' ' | '\t' | '\n' => {
                if word.is_some() {
                    redirect_next = false;
                }
                finish(&mut word, &mut segments, i);
                ends_word = true;
            }
            ';' | '|' | '&' | '(' | ')' => {
                finish(&mut word, &mut segments, i);
                redirect_next = false;
                if segments.last().is_some_and(|s| !s.is_empty()) {
                    segments.push(Vec::new());
                }
                ends_word = true;
            }
            '>' | '<' => {
                // `2>` : the digits were taken as a word; drop it.
                if word.as_ref().is_some_and(|w| w.text.chars().all(|c| c.is_ascii_digit())) {
                    word = None;
                }
                finish(&mut word, &mut segments, i);
                // `>>`, `<<`, and `>&2` / `2>&1` (a copy of another
                // stream: no file follows).
                let mut rest = String::new();
                while let Some(&(_, next)) = chars.peek() {
                    if matches!(next, '>' | '<' | '&' | '-') || next.is_ascii_digit() {
                        rest.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                redirect_next = !(rest.contains('&') && rest.ends_with(|c: char| c.is_ascii_digit() || c == '-'));
                ends_word = true;
            }
            '\'' | '"' => {
                word.get_or_insert_with(|| new_word(i, redirect_next));
                quote = Some(ch);
            }
            '\\' => {
                let w = word.get_or_insert_with(|| new_word(i, redirect_next));
                if let Some((_, next)) = chars.next() {
                    w.text.push(next);
                }
            }
            _ => {
                let w = word.get_or_insert_with(|| new_word(i, redirect_next));
                if ch == '$' || ch == '`' {
                    w.dynamic = true;
                }
                w.text.push(ch);
            }
        }
    }
    finish(&mut word, &mut segments, line.len());
    Split {
        segments: segments.into_iter().filter(|s| !s.is_empty()).collect(),
        open: quote.is_some(),
        ends_word,
    }
}

fn new_word(start: usize, redirect: bool) -> Word {
    Word {
        text: String::new(),
        start,
        end: start,
        dynamic: false,
        redirect,
    }
}

fn is_assignment(word: &str) -> bool {
    match word.split_once('=') {
        Some((name, _)) => {
            !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !name.starts_with(|c: char| c.is_ascii_digit())
        }
        None => false,
    }
}

/// Indexes of the words of `seg` that are programs: the first word after
/// `VAR=value` prefixes, and the word after a prefix such as `sudo`.
fn program_positions(seg: &Segment) -> Vec<usize> {
    let mut out = Vec::new();
    let mut want = true;
    for (i, w) in seg.iter().enumerate() {
        if w.redirect {
            continue;
        }
        if !want {
            break;
        }
        if is_assignment(&w.text) || (w.text.starts_with('-') && !out.is_empty()) {
            continue;
        }
        out.push(i);
        want = PREFIXES.contains(&w.text.as_str());
    }
    out
}

/// The programs a line runs, in order (words whose value is only known
/// when it runs are left out).
pub fn programs(line: &str) -> Vec<Word> {
    split(line)
        .segments
        .iter()
        .flat_map(|seg| program_positions(seg).into_iter().map(move |i| seg[i].clone()))
        .filter(|w| !w.dynamic && !w.text.is_empty())
        .collect()
}

/// What the app knows about a project and the login shell, for checking
/// and completing commands. Built in the background ([`Index::build`]).
#[derive(Clone, Debug, Default)]
pub struct Index {
    /// Executables on `PATH`: name → the folder it is found in first.
    pub executables: BTreeMap<String, PathBuf>,
    pub project: PathBuf,
    pub home: Option<PathBuf>,
    /// `package.json` scripts: name → what it runs.
    pub scripts: Vec<(String, String)>,
    pub make_targets: Vec<String>,
    pub just_recipes: Vec<String>,
}

impl Index {
    pub fn build(project: &Path, path_var: Option<&str>, home: Option<&Path>) -> Self {
        let mut executables = BTreeMap::new();
        if let Some(path_var) = path_var {
            for dir in std::env::split_paths(OsStr::new(path_var)) {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !executables.contains_key(&name) && is_executable(&entry.path()) {
                        executables.insert(name, dir.clone());
                    }
                }
            }
        }
        let read = |names: &[&str]| names.iter().find_map(|n| std::fs::read_to_string(project.join(n)).ok());
        Self {
            executables,
            project: project.to_path_buf(),
            home: home.map(Path::to_path_buf),
            scripts: read(&["package.json"]).map(|t| package_scripts(&t)).unwrap_or_default(),
            make_targets: read(&["GNUmakefile", "makefile", "Makefile"]).map(|t| make_targets(&t)).unwrap_or_default(),
            just_recipes: read(&["justfile", "Justfile", ".justfile"]).map(|t| just_recipes(&t)).unwrap_or_default(),
        }
    }

    /// A path typed in a command: `~/…`, absolute, or in the project.
    fn resolve(&self, typed: &str) -> PathBuf {
        if let Some(rest) = typed.strip_prefix("~/")
            && let Some(home) = &self.home
        {
            return home.join(rest);
        }
        if typed == "~"
            && let Some(home) = &self.home
        {
            return home.clone();
        }
        // `./build.sh` → `<project>/build.sh`.
        self.project
            .join(typed)
            .components()
            .filter(|c| !matches!(c, std::path::Component::CurDir))
            .collect()
    }
}

/// `package.json`'s `scripts`, by name.
pub fn package_scripts(text: &str) -> Vec<(String, String)> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    value
        .get("scripts")
        .and_then(|s| s.as_object())
        .map(|scripts| {
            let mut all: Vec<(String, String)> = scripts
                .iter()
                .map(|(name, cmd)| (name.clone(), cmd.as_str().unwrap_or_default().to_owned()))
                .collect();
            // By name: the file's order isn't kept by every build of the
            // JSON parser.
            all.sort();
            all
        })
        .unwrap_or_default()
}

/// The targets of a Makefile (not `.PHONY`-style special targets,
/// patterns or variables).
pub fn make_targets(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t', '#']) {
            continue;
        }
        let Some((before, after)) = line.split_once(':') else {
            continue;
        };
        if after.starts_with('=') || before.contains('=') {
            continue;
        }
        for target in before.split_whitespace() {
            if !target.starts_with('.') && !target.contains(['%', '$']) && !out.iter().any(|t| t == target) {
                out.push(target.to_owned());
            }
        }
    }
    out
}

/// The recipes of a justfile.
pub fn just_recipes(text: &str) -> Vec<String> {
    const KEYWORDS: &[&str] = &["set", "alias", "export", "import", "mod"];
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t', '#', '[']) {
            continue;
        }
        let line = line.trim_start_matches('@');
        let name: String = line
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if name.is_empty() || KEYWORDS.contains(&name.as_str()) {
            continue;
        }
        let rest = &line[name.len()..];
        if !rest.starts_with([' ', ':']) {
            continue;
        }
        if let Some((_, after)) = rest.split_once(':')
            && !after.starts_with('=')
            && !rest.split_once(':').is_some_and(|(params, _)| params.contains(":="))
            && !out.contains(&name)
        {
            out.push(name);
        }
    }
    out
}

/// What a program of a command line is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// A shell builtin or keyword.
    Builtin,
    /// On `PATH`, at this file.
    OnPath(PathBuf),
    /// A file named by its path (`./build.sh`).
    File(PathBuf),
    /// Named by its path, but it is a folder or can't be run.
    NotExecutable(PathBuf),
    /// Named by its path, and nothing is there.
    NoSuchFile(PathBuf),
    /// Not a builtin and not on `PATH` (it may still be an alias or
    /// function: ask [`shell_knows`]), with the closest known name.
    Missing { suggestion: Option<String> },
}

impl Found {
    pub fn is_problem(&self) -> bool {
        matches!(self, Self::NotExecutable(_) | Self::NoSuchFile(_) | Self::Missing { .. })
    }
}

pub fn check(program: &str, index: &Index) -> Found {
    if BUILTINS.contains(&program) {
        return Found::Builtin;
    }
    if program.contains('/') || program.starts_with('~') {
        let path = index.resolve(program);
        return if is_executable(&path) {
            Found::File(path)
        } else if path.exists() {
            Found::NotExecutable(path)
        } else {
            Found::NoSuchFile(path)
        };
    }
    match index.executables.get(program) {
        Some(dir) => Found::OnPath(dir.join(program)),
        None => Found::Missing {
            suggestion: closest(program, index),
        },
    }
}

/// The known program name closest to a mistyped one: at most one edit
/// away for short names, two for longer ones.
fn closest(typed: &str, index: &Index) -> Option<String> {
    let limit = if typed.chars().count() <= 4 { 1 } else { 2 };
    BUILTINS
        .iter()
        .copied()
        .chain(index.executables.keys().map(String::as_str))
        .filter(|name| name.len().abs_diff(typed.len()) <= limit)
        .map(|name| (edit_distance(typed, name), name))
        .filter(|(d, _)| *d <= limit)
        .min_by_key(|(d, name)| (*d, name.len(), *name))
        .map(|(_, name)| name.to_owned())
}

/// Edit distance with adjacent swaps counted as one edit.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[a.len()][b.len()]
}

/// Ask the user's interactive login shell whether it knows `name` (an
/// alias, a function, or a program its startup files put on `PATH`):
/// what `command -v` prints, or `None`. `name` is passed as an argument,
/// never as part of the script.
pub fn shell_knows(shell: &Path, env: &EnvMap, cwd: &Path, name: &str, timeout: Duration) -> Option<String> {
    let mut cmd = Command::new(shell);
    cmd.args(["-l", "-i", "-c", "command -v -- \"$1\"", "anveg", name])
        .current_dir(cwd)
        .env_clear()
        .envs(env);
    for marker in INHERITED_CLAUDE_MARKERS {
        cmd.env_remove(marker);
    }
    let (code, out) = output_with_timeout(cmd, timeout).ok()?;
    let out = String::from_utf8_lossy(&out);
    let last = out.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    (code == 0).then(|| last.to_owned())
}

/// One completion: what replaces the word being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The word as it is put in (a folder ends in `/`).
    pub insert: String,
    /// What it is: a script's command, a subcommand's purpose, a
    /// program's folder.
    pub detail: Option<String>,
    /// Followed by a space when chosen (not for a folder, so its contents
    /// can be completed next).
    pub space: bool,
}

/// The completions for the word that ends `line`, which starts at byte
/// `from`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completions {
    pub from: usize,
    pub items: Vec<Item>,
}

/// How many completions are offered at most.
pub const MAX_ITEMS: usize = 10;

const CARGO: &[(&str, &str)] = &[
    ("build", "Compile the package"),
    ("check", "Check for errors without building"),
    ("clippy", "Run the Clippy lints"),
    ("run", "Build and run the binary"),
    ("test", "Run the tests"),
    ("fmt", "Format the code"),
    ("doc", "Build the documentation"),
    ("bench", "Run the benchmarks"),
    ("clean", "Remove the target folder"),
    ("update", "Update Cargo.lock"),
    ("install", "Install a binary"),
    ("add", "Add a dependency"),
    ("tree", "Show the dependency tree"),
];
const GIT: &[(&str, &str)] = &[
    ("status", "Show the working tree status"),
    ("pull", "Fetch and integrate"),
    ("push", "Send commits"),
    ("fetch", "Download from a remote"),
    ("log", "Show commits"),
    ("diff", "Show changes"),
    ("add", "Stage files"),
    ("commit", "Record changes"),
    ("switch", "Switch branches"),
    ("checkout", "Switch branches or restore files"),
    ("branch", "List or create branches"),
    ("merge", "Join branches"),
    ("rebase", "Reapply commits on top of another branch"),
    ("stash", "Put changes aside"),
    ("tag", "Create or list tags"),
];
const GO: &[(&str, &str)] = &[
    ("build", "Compile packages"),
    ("test", "Run the tests"),
    ("run", "Compile and run"),
    ("vet", "Report likely mistakes"),
    ("fmt", "Format the code"),
    ("generate", "Run go:generate"),
    ("mod", "Module maintenance"),
    ("install", "Compile and install"),
];
const SWIFT: &[(&str, &str)] = &[
    ("build", "Build the package"),
    ("test", "Run the tests"),
    ("run", "Build and run an executable"),
    ("package", "Package operations"),
];
const NPM: &[(&str, &str)] = &[
    ("run", "Run a package.json script"),
    ("install", "Install dependencies"),
    ("ci", "Clean install from the lockfile"),
    ("test", "Run the test script"),
    ("start", "Run the start script"),
    ("exec", "Run a package's command"),
    ("update", "Update dependencies"),
    ("outdated", "List outdated dependencies"),
    ("audit", "Check for vulnerabilities"),
];
const BUN: &[(&str, &str)] = &[
    ("run", "Run a package.json script or a file"),
    ("install", "Install dependencies"),
    ("test", "Run the tests"),
    ("build", "Bundle"),
    ("add", "Add a dependency"),
    ("x", "Run a package's command"),
];
const YARN_PNPM: &[(&str, &str)] = &[
    ("run", "Run a package.json script"),
    ("install", "Install dependencies"),
    ("add", "Add a dependency"),
    ("test", "Run the test script"),
    ("exec", "Run a command"),
    ("dlx", "Run a package's command"),
];

fn listed(list: &[(&str, &str)]) -> Vec<(String, Option<String>)> {
    list.iter().map(|(n, d)| ((*n).to_owned(), Some((*d).to_owned()))).collect()
}

pub fn complete(line: &str, index: &Index) -> Completions {
    let none = Completions { from: line.len(), items: Vec::new() };
    let split = split(line);
    if split.open {
        return none;
    }
    // The word being typed, and the segment it is in.
    let (seg, at, word): (Vec<Word>, usize, Word) = if split.ends_word {
        let continues = line.trim_end().ends_with(|c: char| !matches!(c, ';' | '|' | '&' | '(' | ')'));
        let mut seg = if continues { split.segments.last().cloned().unwrap_or_default() } else { Vec::new() };
        let redirect = line.trim_end().ends_with(['>', '<']);
        let word = new_word(line.len(), redirect);
        seg.push(word.clone());
        let at = seg.len() - 1;
        (seg, at, word)
    } else {
        let Some(seg) = split.segments.last() else {
            return none;
        };
        let Some(word) = seg.last() else {
            return none;
        };
        (seg.clone(), seg.len() - 1, word.clone())
    };
    if word.dynamic || word.end != line.len() || word.start != line.len() && line[word.start..].starts_with(['\'', '"']) {
        return none;
    }
    let typed = word.text.as_str();
    let pathish = typed.contains('/') || typed.starts_with(['.', '~']);
    let positions = program_positions(&seg);
    let candidates: Vec<(String, Option<String>)> = if word.redirect {
        return paths(typed, index, word.start);
    } else if positions.contains(&at) {
        if pathish {
            return paths(typed, index, word.start);
        }
        if typed.is_empty() {
            return none;
        }
        let mut found: Vec<(String, Option<String>)> = BUILTINS
            .iter()
            .filter(|b| b.starts_with(typed) && b.chars().all(|c| c.is_ascii_alphabetic()))
            .map(|b| ((*b).to_owned(), Some("shell builtin".to_owned())))
            .collect();
        found.extend(
            index
                .executables
                .range(typed.to_owned()..)
                .take_while(|(name, _)| name.starts_with(typed))
                .filter(|(name, _)| !BUILTINS.contains(&name.as_str()))
                .map(|(name, dir)| (name.clone(), Some(tilde(dir, index.home.as_deref())))),
        );
        found.sort_by(|a, b| (a.0.len(), &a.0).cmp(&(b.0.len(), &b.0)));
        found
    } else {
        // An argument: what the program before it takes.
        let program_at = positions.last().copied().unwrap_or(0);
        let program = seg.get(program_at).map(|w| w.text.rsplit('/').next().unwrap_or(&w.text).to_owned());
        let args: Vec<&str> = seg[program_at + 1..at]
            .iter()
            .filter(|w| !w.redirect && !w.text.starts_with('-'))
            .map(|w| w.text.as_str())
            .collect();
        let scripts = || -> Vec<(String, Option<String>)> {
            index.scripts.iter().map(|(n, c)| (n.clone(), Some(c.clone()))).collect()
        };
        let options = match (program.as_deref(), args.as_slice()) {
            (Some("npm" | "bun"), ["run" | "run-script"]) | (Some("yarn" | "pnpm"), ["run"]) => scripts(),
            (Some("npm"), []) => listed(NPM),
            (Some("bun"), []) => listed(BUN),
            (Some("yarn" | "pnpm"), []) => {
                let mut all = scripts();
                all.extend(listed(YARN_PNPM));
                all
            }
            (Some("cargo"), []) => listed(CARGO),
            (Some("git"), []) => listed(GIT),
            (Some("go"), []) => listed(GO),
            (Some("swift"), []) => listed(SWIFT),
            // Several targets can be given: more are offered once one is
            // being typed, without those already there.
            (Some("make" | "gmake"), done) if done.is_empty() || !typed.is_empty() => index
                .make_targets
                .iter()
                .filter(|t| !done.contains(&t.as_str()))
                .map(|t| (t.clone(), None))
                .collect(),
            (Some("just"), []) => index.just_recipes.iter().map(|t| (t.clone(), None)).collect(),
            _ => Vec::new(),
        };
        if options.is_empty() {
            return if pathish { paths(typed, index, word.start) } else { none };
        }
        options.into_iter().filter(|(n, _)| n.starts_with(typed)).collect()
    };
    Completions {
        from: word.start,
        items: candidates
            .into_iter()
            .filter(|(n, _)| n != typed)
            .take(MAX_ITEMS)
            .map(|(insert, detail)| Item { insert, detail, space: true })
            .collect(),
    }
}

/// `/Users/me/.cargo/bin` → `~/.cargo/bin`.
fn tilde(dir: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| dir.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => dir.display().to_string(),
    }
}

/// Files and folders for a typed path (in the project, `~/…` or
/// absolute). Hidden ones only when the name typed starts with a dot.
fn paths(typed: &str, index: &Index, from: usize) -> Completions {
    let (dir_part, name) = match typed.rfind('/') {
        Some(i) => (&typed[..=i], &typed[i + 1..]),
        None => ("", typed),
    };
    let dir = if dir_part.is_empty() { index.project.clone() } else { index.resolve(dir_part) };
    let mut entries: Vec<(String, bool)> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().is_dir()))
                .filter(|(n, _)| n.starts_with(name) && (!n.starts_with('.') || name.starts_with('.')))
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    Completions {
        from,
        items: entries
            .into_iter()
            .map(|(n, is_dir)| Item {
                insert: format!("{dir_part}{n}{}", if is_dir { "/" } else { "" }),
                detail: None,
                space: !is_dir,
            })
            .filter(|i| i.insert != typed)
            .take(MAX_ITEMS)
            .collect(),
    }
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(line: &str) -> Vec<String> {
        programs(line).into_iter().map(|w| w.text).collect()
    }

    fn index() -> anyhow::Result<(tempfile::TempDir, Index)> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let bin = root.join("bin");
        let project = root.join("proj");
        std::fs::create_dir_all(&bin)?;
        std::fs::create_dir_all(project.join("scripts"))?;
        std::fs::create_dir_all(project.join(".hidden"))?;
        for name in ["cargo", "cargo-clippy", "carthage", "npm", "make", "just", "ls", "git"] {
            make_exe(&bin.join(name))?;
        }
        make_exe(&project.join("scripts/build.sh"))?;
        std::fs::write(project.join("scripts/notes.txt"), "x")?;
        std::fs::write(project.join("package.json"), r#"{"scripts":{"dev":"vite","build":"vite build","lint":"eslint ."}}"#)?;
        std::fs::write(project.join("Makefile"), "CC := cc\n.PHONY: all test\nall: build\n\techo hi\nbuild test: deps\n%.o: %.c\n")?;
        std::fs::write(project.join("justfile"), "set shell := [\"bash\"]\n# comment\n@serve port='8080':\n  run\ndeploy env:\n  x\n")?;
        let path_var = bin.display().to_string();
        let index = Index::build(&project, Some(&path_var), Some(&root));
        Ok((tmp, index))
    }

    fn make_exe(path: &Path) -> anyhow::Result<()> {
        std::fs::write(path, "#!/bin/sh\n")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    }

    fn inserts(c: &Completions) -> Vec<&str> {
        c.items.iter().map(|i| i.insert.as_str()).collect()
    }

    #[test]
    fn programs_of_a_line() {
        assert_eq!(names("cargo build --release"), ["cargo"]);
        assert_eq!(names("RUST_LOG=debug cargo run"), ["cargo"]);
        assert_eq!(names("npm ci && npm run build | tee out.log; ./deploy.sh &"), ["npm", "npm", "tee", "./deploy.sh"]);
        assert_eq!(names("sudo -E make install"), ["sudo", "make"]);
        assert_eq!(names("time cargo test 2>&1 > log.txt"), ["time", "cargo"]);
        let s = split("make 2>&1 all > out.txt");
        assert_eq!(s.segments[0].iter().map(|w| (w.text.as_str(), w.redirect)).collect::<Vec<_>>(), [("make", false), ("all", false), ("out.txt", true)]);
        assert_eq!(names("echo 'a && b' \"c; d\""), ["echo"]);
        assert_eq!(names("$EDITOR file && `which x`"), Vec::<String>::new());
        assert_eq!(names("cd sub && (make)"), ["cd", "make"]);
        assert_eq!(names("FOO=1 BAR=2"), Vec::<String>::new());
    }

    #[test]
    fn checking_programs() -> anyhow::Result<()> {
        let (_t, index) = index()?;
        assert_eq!(check("cd", &index), Found::Builtin);
        assert!(matches!(check("cargo", &index), Found::OnPath(p) if p.ends_with("bin/cargo")));
        assert_eq!(check("./scripts/build.sh", &index), Found::File(index.project.join("scripts/build.sh")));
        assert!(matches!(check("scripts/notes.txt", &index), Found::NotExecutable(_)));
        assert!(matches!(check("./nope.sh", &index), Found::NoSuchFile(_)));
        assert_eq!(check("carg", &index), Found::Missing { suggestion: Some("cargo".into()) });
        assert_eq!(check("cagro", &index), Found::Missing { suggestion: Some("cargo".into()) });
        assert_eq!(check("gti", &index), Found::Missing { suggestion: Some("git".into()) });
        assert_eq!(check("frobnicate", &index), Found::Missing { suggestion: None });
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        Ok(())
    }

    #[test]
    fn project_files() {
        assert_eq!(make_targets("CC := cc\n.PHONY: all\nall: b\n\tx: y\nb c: d\n%.o: %.c\nX = a:b\n"), ["all", "b", "c"]);
        assert_eq!(just_recipes("set x := 1\nalias b := build\n@build:\n  x\ntest arg='1':\n[private]\nhidden:\nx := 'y'\n"), ["build", "test", "hidden"]);
        assert_eq!(package_scripts(r#"{"scripts":{"b":"tsc","a":"vite"}}"#)[0], ("a".to_owned(), "vite".to_owned()));
        assert!(package_scripts("not json").is_empty());
    }

    #[test]
    fn completing() -> anyhow::Result<()> {
        let (_t, index) = index()?;
        // Programs.
        let c = complete("car", &index);
        assert_eq!((c.from, inserts(&c)), (0, vec!["cargo", "carthage", "cargo-clippy"]));
        assert_eq!(complete("cd x && car", &index).from, 8);
        assert!(inserts(&complete("ca", &index)).contains(&"case"), "builtins too");
        assert!(complete("cargo", &index).items.iter().all(|i| i.insert != "cargo"));
        assert!(complete("", &index).items.is_empty());
        // Subcommands, scripts, targets, recipes.
        assert_eq!(inserts(&complete("cargo cl", &index)), ["clippy", "clean"]);
        assert_eq!(inserts(&complete("npm run ", &index)), ["build", "dev", "lint"]);
        assert_eq!(inserts(&complete("npm run b", &index)), ["build"]);
        assert_eq!(complete("npm run b", &index).items[0].detail.as_deref(), Some("vite build"));
        assert!(inserts(&complete("npm ", &index)).contains(&"install"));
        assert_eq!(inserts(&complete("make ", &index)), ["all", "build", "test"]);
        assert_eq!(inserts(&complete("make all t", &index)), ["test"]);
        assert!(complete("make test ", &index).items.is_empty(), "not again after a target");
        assert_eq!(inserts(&complete("make test b", &index)), ["build"]);
        assert!(complete("make test t", &index).items.is_empty(), "not one already given");
        assert_eq!(inserts(&complete("just ", &index)), ["serve", "deploy"]);
        assert!(complete("ls --al", &index).items.is_empty());
        // Paths, in the project.
        let c = complete("./scr", &index);
        assert_eq!(inserts(&c), ["./scripts/"]);
        assert!(!c.items[0].space);
        assert_eq!(inserts(&complete("./scripts/", &index)), ["./scripts/build.sh", "./scripts/notes.txt"]);
        assert_eq!(inserts(&complete("cat scripts/n", &index)), ["scripts/notes.txt"]);
        assert_eq!(inserts(&complete("./.h", &index)), ["./.hidden/"]);
        assert!(!inserts(&complete("./", &index)).contains(&"./.hidden/"));
        assert_eq!(inserts(&complete("make > scr", &index)), ["scripts/"]);
        // Inside quotes: nothing.
        assert!(complete("echo \"car", &index).items.is_empty());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn asking_the_shell() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let env: EnvMap = [("PATH".to_owned(), "/usr/bin:/bin".to_owned()), ("HOME".to_owned(), tmp.path().display().to_string())].into();
        let sh = Path::new("/bin/sh");
        if !sh.exists() {
            return Ok(());
        }
        let t = Duration::from_secs(10);
        assert!(shell_knows(sh, &env, tmp.path(), "sh", t).is_some());
        assert_eq!(shell_knows(sh, &env, tmp.path(), "no-such-program-xyz", t), None);
        // The name is an argument, not script.
        assert_eq!(shell_knows(sh, &env, tmp.path(), "x; touch pwned", t), None);
        assert!(!tmp.path().join("pwned").exists());
        Ok(())
    }
}
