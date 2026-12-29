//! Git through the `git` command-line tool (next phases, Phase 5).
//!
//! Every call is blocking; run it on a background thread. Reads run with
//! `GIT_OPTIONAL_LOCKS=0` so `git status` never rewrites the index (which
//! would wake the file watcher and refresh again, forever). Commands that
//! change the repository take the repository lock (`process::Cmd::locked`).
//! Every command runs with `GIT_TERMINAL_PROMPT=0`, so git never waits for
//! a password.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};

use crate::claude_env::EnvMap;
use crate::process::{self, CancelToken, Cmd, Output};

/// How network commands may run before they are stopped.
pub const NETWORK_TIMEOUT: Duration = Duration::from_secs(600);

/// How to run git.
#[derive(Clone, Debug)]
pub struct Git {
    pub program: PathBuf,
    pub env: Option<EnvMap>,
    /// Answers git's https password prompt for github.com with the
    /// signed-in GitHub token.
    pub askpass: Option<Askpass>,
    /// Where commands that change a repository or reach a remote are
    /// recorded (the Git log). Reads (status, diffs, …) are not.
    pub log: Option<crate::op_log::OpLog>,
}

/// `GIT_ASKPASS`: a small script (see `github_auth::write_askpass`) that
/// prints the token from `ANVEG_GIT_TOKEN`, only for github.com prompts.
/// The token travels in the environment, never on a command line.
#[derive(Clone, Debug)]
pub struct Askpass {
    pub script: PathBuf,
    pub token: crate::github_api::Secret,
}

impl Default for Git {
    fn default() -> Self {
        Self {
            program: PathBuf::from("git"),
            env: None,
            askpass: None,
            log: None,
        }
    }
}

impl Git {
    pub fn new(program: PathBuf, env: Option<EnvMap>) -> Self {
        Self {
            program,
            env,
            askpass: None,
            log: None,
        }
    }

    pub fn with_askpass(mut self, askpass: Option<Askpass>) -> Self {
        self.askpass = askpass;
        self
    }

    pub fn with_log(mut self, log: Option<crate::op_log::OpLog>) -> Self {
        self.log = log;
        self
    }

    /// A git command in `repo`.
    pub fn cmd(&self, repo: &Path) -> Cmd {
        let mut cmd = Cmd::new(&self.program)
            .env(self.env.as_ref())
            .cwd(repo)
            .var("GIT_TERMINAL_PROMPT", "0")
            .var("GIT_OPTIONAL_LOCKS", "0")
            .args(["-c", "core.quotepath=off", "-c", "color.ui=false"]);
        if let Some(a) = &self.askpass {
            cmd = cmd
                .var("GIT_ASKPASS", a.script.to_string_lossy().into_owned())
                .var("ANVEG_GIT_TOKEN", a.token.expose());
        }
        cmd
    }

    /// A command that changes the repository: runs under its lock and may
    /// take optional locks.
    fn write_cmd(&self, repo: &Path) -> Cmd {
        let mut cmd = self.cmd(repo).locked(repo).logged(self.log.as_ref());
        cmd.extra_env.retain(|(k, _)| k != "GIT_OPTIONAL_LOCKS");
        cmd
    }

    fn read(&self, repo: &Path, args: &[&str]) -> Result<Output> {
        process::run(&self.cmd(repo).args(args.iter().copied()))
    }

    fn read_ok(&self, repo: &Path, args: &[&str]) -> Result<String> {
        Ok(self.read(repo, args)?.check()?.stdout_str())
    }

    fn write(&self, repo: &Path, args: &[&str]) -> Result<Output> {
        process::run(&self.write_cmd(repo).args(args.iter().copied()))?.check()
    }

    // -----------------------------------------------------------------
    // Repositories (5.2)
    // -----------------------------------------------------------------

    /// The top of the repository containing `dir`, if any.
    pub fn find_repo(&self, dir: &Path) -> Option<PathBuf> {
        let out = self.read(dir, &["rev-parse", "--show-toplevel"]).ok()?;
        out.success()
            .then(|| PathBuf::from(out.stdout_str().trim()))
            .filter(|p| !p.as_os_str().is_empty())
    }

    /// The repositories for a project's roots, then the repositories
    /// inside them (a folder with its own `.git`), without duplicates.
    pub fn find_repos_with_inner(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        let mut out = self.find_repos(roots);
        let mut i = 0;
        // Breadth first, three levels deep at most.
        let mut depth = vec![0usize; out.len()];
        while i < out.len() {
            if depth[i] < 3 {
                for inner in self.inner_repos(&out[i]) {
                    if !out.contains(&inner) {
                        out.push(inner);
                        depth.push(depth[i] + 1);
                    }
                }
            }
            i += 1;
        }
        out
    }

    /// Repositories inside `repo`: untracked folders with their own `.git`,
    /// and ones already recorded as a link (submodules, embedded repos).
    pub fn inner_repos(&self, repo: &Path) -> Vec<PathBuf> {
        let mut rel: Vec<String> = self
            .status(repo)
            .map(|s| s.inner_repos().map(str::to_owned).collect())
            .unwrap_or_default();
        rel.extend(self.gitlinks(repo));
        rel.into_iter()
            .map(|r| repo.join(r))
            .filter(|p| is_repo_root(p))
            .collect()
    }

    /// Paths recorded in the index as links to other repositories.
    fn gitlinks(&self, repo: &Path) -> Vec<String> {
        let Ok(out) = self.read_ok(repo, &["ls-files", "--stage", "-z"]) else {
            return Vec::new();
        };
        out.split('\0')
            .filter(|l| l.starts_with("160000 "))
            .filter_map(|l| l.split_once('\t').map(|(_, p)| p.to_owned()))
            .collect()
    }

    /// Make the inner repository at `rel` an ordinary folder of `repo`:
    /// forget a recorded link to it, then `remove` its `.git` (the app
    /// moves it to the Trash). Its files then show as new in `repo`.
    pub fn absorb_inner_repo(
        &self,
        repo: &Path,
        rel: &str,
        remove: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        let rel = rel.trim_end_matches('/');
        if self.gitlinks(repo).iter().any(|g| g == rel) {
            // --cached: only the index entry goes; -f: even when staged.
            self.write(repo, &["rm", "--cached", "-f", "-q", "--", rel])?;
        }
        let dot_git = repo.join(rel).join(".git");
        if !dot_git.exists() {
            anyhow::bail!("{} has no .git", repo.join(rel).display());
        }
        remove(&dot_git)
    }

    /// The repositories for a project's roots, without duplicates.
    pub fn find_repos(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for root in roots {
            if let Some(repo) = self.find_repo(root)
                && !out.contains(&repo)
            {
                out.push(repo);
            }
        }
        out
    }

    /// Linked worktrees: (path, branch).
    pub fn worktrees(&self, repo: &Path) -> Result<Vec<Worktree>> {
        Ok(parse_worktrees(&self.read_ok(
            repo,
            &["worktree", "list", "--porcelain"],
        )?))
    }

    /// The git directory (for watching `index`, `HEAD`, `refs`).
    pub fn git_dir(&self, repo: &Path) -> Result<PathBuf> {
        let out = self.read_ok(repo, &["rev-parse", "--absolute-git-dir"])?;
        Ok(PathBuf::from(out.trim()))
    }

    // -----------------------------------------------------------------
    // Status (5.3)
    // -----------------------------------------------------------------

    pub fn status(&self, repo: &Path) -> Result<Status> {
        let out = self
            .read(
                repo,
                &[
                    "status",
                    "--porcelain=v2",
                    "-z",
                    "--branch",
                    "--untracked-files=all",
                    // The folders that match a rule, without their files:
                    // for telling which file events don't matter.
                    "--ignored=matching",
                ],
            )?
            .check()?;
        Ok(parse_status(&out.stdout))
    }

    // -----------------------------------------------------------------
    // Diffs (5.4)
    // -----------------------------------------------------------------

    /// The diff of one file: staged (`--cached`) or unstaged. Untracked
    /// files come back as all-new.
    pub fn file_diff(&self, repo: &Path, path: &str, kind: DiffKind) -> Result<String> {
        let out = match kind {
            DiffKind::Unstaged => self.read(
                repo,
                &["diff", "--no-ext-diff", "--no-color", "--", path],
            )?,
            DiffKind::Staged => self.read(
                repo,
                &["diff", "--cached", "--no-ext-diff", "--no-color", "--", path],
            )?,
            DiffKind::Untracked => {
                // Exit code 1 means "differences", which is the point.
                let out = self.read(
                    repo,
                    &[
                        "diff",
                        "--no-index",
                        "--no-ext-diff",
                        "--no-color",
                        "--",
                        "/dev/null",
                        path,
                    ],
                )?;
                if out.code == Some(0) || out.code == Some(1) {
                    out
                } else {
                    out.check()?
                }
            }
        };
        if kind != DiffKind::Untracked {
            out.clone().check()?;
        }
        Ok(out.stdout_str())
    }

    /// The patch a commit introduced.
    pub fn commit_diff(&self, repo: &Path, sha: &str) -> Result<String> {
        self.read_ok(
            repo,
            &[
                "show",
                "--format=",
                "--no-ext-diff",
                "--no-color",
                "-m",
                "--first-parent",
                sha,
            ],
        )
    }

    // -----------------------------------------------------------------
    // Staging and discarding (5.5)
    // -----------------------------------------------------------------

    pub fn stage(&self, repo: &Path, paths: &[&str]) -> Result<()> {
        let mut args = vec!["add", "--"];
        args.extend_from_slice(paths);
        self.write(repo, &args).map(drop)
    }

    /// Stage `paths` and return how many files git added or updated
    /// (`git add -v`); 0 means there was nothing new or changed there.
    /// Ignored files are skipped, as `git add` does.
    pub fn add_counted(&self, repo: &Path, paths: &[&str]) -> Result<usize> {
        let mut args = vec!["add", "-v", "--"];
        args.extend_from_slice(paths);
        let out = self.write(repo, &args)?;
        Ok(out.stdout_str().lines().filter(|l| l.starts_with("add ")).count())
    }

    /// Mark a conflicted file resolved with what is on disk now (a deleted
    /// file is resolved as deleted).
    pub fn resolve(&self, repo: &Path, path: &str) -> Result<()> {
        self.write(repo, &["add", "-A", "--", path]).map(drop)
    }

    /// What is in progress in `repo`, if anything.
    pub fn in_progress(&self, repo: &Path) -> Option<InProgress> {
        InProgress::read(&self.git_dir(repo).ok()?)
    }

    /// Stop the merge, rebase, cherry-pick or revert in progress and go
    /// back to how things were before it.
    pub fn abort(&self, repo: &Path, op: ConflictOp) -> Result<()> {
        let cmd = match op {
            ConflictOp::Merge => "merge",
            ConflictOp::Rebase => "rebase",
            ConflictOp::CherryPick => "cherry-pick",
            ConflictOp::Revert => "revert",
            ConflictOp::Stash => bail!("nothing to abort"),
        };
        self.write(repo, &[cmd, "--abort"]).map(drop)
    }

    /// Go on once the conflicts are resolved: commit the merge (with
    /// git's message), or continue the rebase, cherry-pick or revert. No
    /// editor opens: git's prepared messages are kept.
    pub fn continue_op(&self, repo: &Path, op: ConflictOp) -> Result<Step> {
        let args: &[&str] = match op {
            ConflictOp::Merge => &["commit", "--no-edit"],
            ConflictOp::Rebase => &["rebase", "--continue"],
            ConflictOp::CherryPick => &["cherry-pick", "--continue"],
            ConflictOp::Revert => &["revert", "--continue"],
            ConflictOp::Stash => bail!("nothing to continue"),
        };
        self.step(repo, args)
    }

    /// Rebase: leave out the commit it stopped at and go on.
    pub fn skip_rebase_step(&self, repo: &Path) -> Result<Step> {
        self.step(repo, &["rebase", "--skip"])
    }

    /// Run a command that moves an operation on. Stopping again at the
    /// next conflict is not a failure (git exits 1 for it).
    fn step(&self, repo: &Path, args: &[&str]) -> Result<Step> {
        let unmerged = |git: &Self| -> Result<usize> {
            let listed = git.read_ok(repo, &["ls-files", "-u"])?;
            let mut paths: Vec<&str> = listed.lines().filter_map(|l| l.split('\t').nth(1)).collect();
            paths.dedup();
            Ok(paths.len())
        };
        // Skipping drops the conflicted commit; anything else needs them
        // resolved first.
        let n = unmerged(self)?;
        if n > 0 && args.get(1) != Some(&"--skip") {
            bail!(
                "{n} {} still {} conflicts. Resolve {} first (Git ▸ Changes ▸ Conflicts).",
                if n == 1 { "file" } else { "files" },
                if n == 1 { "has" } else { "have" },
                if n == 1 { "it" } else { "them" },
            );
        }
        let cmd = self
            .write_cmd(repo)
            .var("GIT_EDITOR", "true")
            .args(args.iter().copied());
        let out = process::run(&cmd)?;
        let still = self.in_progress(repo);
        if out.success() {
            return Ok(if still.is_some() { Step::Stopped } else { Step::Done });
        }
        if still.is_some() && unmerged(self)? > 0 {
            return Ok(Step::Stopped);
        }
        bail!("{}", out.message())
    }

    /// What left a file conflicted: a merge, rebase, cherry-pick or revert
    /// in progress, or else changes put back from a stash (`stash pop`,
    /// or Update Project keeping your changes).
    pub fn conflict_op(&self, repo: &Path) -> ConflictOp {
        match self.git_dir(repo) {
            Ok(dir) => ConflictOp::of_git_dir(&dir),
            Err(_) => ConflictOp::Merge,
        }
    }

    /// Stage `paths` even though `.gitignore` ignores them (`git add -f`).
    pub fn stage_force(&self, repo: &Path, paths: &[&str]) -> Result<()> {
        let mut args = vec!["add", "-f", "--"];
        args.extend_from_slice(paths);
        self.write(repo, &args).map(drop)
    }

    /// The rule that makes git ignore `path`, in words (e.g. "“build/”
    /// (line 3 of .gitignore)"), or None when it isn't ignored.
    pub fn ignore_rule(&self, repo: &Path, path: &str) -> Result<Option<String>> {
        let out = self.read(repo, &["check-ignore", "-v", "--", path])?;
        // Exit 1: not ignored.
        if out.code == Some(1) {
            return Ok(None);
        }
        let text = out.check()?.stdout_str();
        // "source:line:pattern<TAB>path"
        let rule = text.lines().next().and_then(|l| l.split('\t').next()).unwrap_or("");
        let mut parts = rule.splitn(3, ':');
        Ok(match (parts.next(), parts.next(), parts.next()) {
            (Some(file), Some(line), Some(pattern)) if !pattern.is_empty() => {
                Some(format!("“{pattern}” (line {line} of {file})"))
            }
            _ if !rule.is_empty() => Some(rule.to_owned()),
            _ => None,
        })
    }

    /// Files and folders git ignores that are not tracked (folders end in
    /// `/` and stand for everything inside): at most `max`, and the total.
    pub fn ignored(&self, repo: &Path, max: usize) -> Result<(Vec<String>, usize)> {
        let out = self
            .read(
                repo,
                &[
                    "status",
                    "--porcelain=v2",
                    "-z",
                    "--ignored=traditional",
                    "--untracked-files=normal",
                ],
            )?
            .check()?;
        Ok(parse_ignored(&out.stdout, max))
    }

    /// Stage every change and new file, except inner repositories (git
    /// would refuse one without commits, or record only a link to it).
    pub fn stage_all(&self, repo: &Path) -> Result<()> {
        self.stage_all_except(repo, &[])
    }

    pub fn unstage(&self, repo: &Path, paths: &[&str]) -> Result<()> {
        let mut args = vec!["restore", "--staged", "--"];
        args.extend_from_slice(paths);
        match self.write(repo, &args) {
            Ok(_) => Ok(()),
            // No commit yet: there is nothing to restore from.
            Err(_) if !self.has_head(repo) => {
                let mut args = vec!["rm", "--cached", "-r", "-q", "--"];
                args.extend_from_slice(paths);
                self.write(repo, &args).map(drop)
            }
            Err(e) => Err(e),
        }
    }

    pub fn has_head(&self, repo: &Path) -> bool {
        self.read(repo, &["rev-parse", "--verify", "-q", "HEAD"])
            .is_ok_and(|o| o.success())
    }

    /// Apply a patch to the index (`cached`) or the working tree, forwards
    /// or in `reverse`.
    pub fn apply(&self, repo: &Path, patch: &str, cached: bool, reverse: bool) -> Result<()> {
        let mut cmd = self
            .write_cmd(repo)
            .args(["apply", "--whitespace=nowarn", "--recount"]);
        if cached {
            cmd = cmd.arg("--cached");
        }
        if reverse {
            cmd = cmd.arg("-R");
        }
        process::run(&cmd.arg("-").stdin(patch.as_bytes().to_vec()))?
            .check()
            .map(drop)
    }

    /// The content of a blob as stored: `":path"` for the staged version,
    /// `"HEAD:path"` for the last commit. `None` when it does not exist
    /// there (a new file, or no commit yet).
    pub fn blob(&self, repo: &Path, spec: &str) -> Result<Option<Vec<u8>>> {
        let out = self.read(repo, &["cat-file", "-p", spec])?;
        Ok(out.success().then_some(out.stdout))
    }

    /// Put `content` in the index as the staged version of `path` (stage or
    /// unstage part of a file). Keeps the file's mode; a file not in the
    /// index yet gets 100755 when executable on disk, else 100644.
    pub fn set_index_content(&self, repo: &Path, path: &str, content: &[u8]) -> Result<()> {
        let listed = self.read_ok(repo, &["ls-files", "-s", "--", path])?;
        let mode = match listed.split_whitespace().next() {
            Some(mode) => mode.to_owned(),
            None => {
                if is_executable(&repo.join(path)) {
                    "100755".to_owned()
                } else {
                    "100644".to_owned()
                }
            }
        };
        let hashed = process::run(
            &self
                .cmd(repo)
                .args(["hash-object", "-w", "--stdin"])
                .stdin(content.to_vec()),
        )?
        .check()?
        .stdout_str();
        let sha = hashed.trim();
        if sha.is_empty() {
            anyhow::bail!("git hash-object printed no hash");
        }
        let info = format!("{mode},{sha},{path}");
        self.write(repo, &["update-index", "--add", "--cacheinfo", &info])
            .map(drop)
    }

    /// Throw away unstaged changes to tracked files.
    pub fn restore_worktree(&self, repo: &Path, paths: &[&str]) -> Result<()> {
        let mut args = vec!["restore", "--"];
        args.extend_from_slice(paths);
        self.write(repo, &args).map(drop)
    }

    /// Rollback, as in IntelliJ: put `paths` (from
    /// [`Status::rollback_paths`]) back as they are in the last commit,
    /// staged and unstaged changes alike. Files added to git since are
    /// unstaged but kept on disk; files not in git are not touched. A copy
    /// of every file that is overwritten goes to the Trash first, in one
    /// folder named after the repository (when `backup`; tests leave the
    /// Trash alone).
    pub fn rollback(&self, repo: &Path, paths: &[String], backup: bool) -> Result<RolledBack> {
        let mut paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        paths.sort_unstable();
        paths.dedup();
        if paths.is_empty() {
            return Ok(RolledBack::default());
        }
        let head = self.has_head(repo);
        // New in the index (not in the last commit): only unstaged, since
        // restoring them from HEAD would delete them.
        let added: HashSet<String> = if head {
            let out = self.read_ok(
                repo,
                &["diff", "--cached", "--no-renames", "--name-only", "--diff-filter=A", "-z", "HEAD", "--"],
            )?;
            out.split('\0').filter(|p| !p.is_empty()).map(str::to_owned).collect()
        } else {
            paths.iter().map(|p| (*p).to_owned()).collect()
        };
        let (unstage, restore): (Vec<&str>, Vec<&str>) = paths.iter().partition(|p| added.contains(**p));

        if !restore.is_empty() {
            let name = repo
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "repository".into());
            if backup {
                copy_files_to_trash(repo, &restore, &format!("Rollback of {name}"))?;
            }
            self.with_pathspecs(repo, &["restore", "--source=HEAD", "--staged", "--worktree"], &restore)?;
        }
        if !unstage.is_empty() {
            if head {
                self.with_pathspecs(repo, &["restore", "--staged"], &unstage)?;
            } else {
                self.with_pathspecs(repo, &["rm", "--cached", "-q", "--ignore-unmatch"], &unstage)?;
            }
        }
        Ok(RolledBack {
            restored: restore.len(),
            unstaged: unstage.len(),
        })
    }

    /// Run `git <args>` on `paths`, given on stdin (no length limit) and
    /// taken literally (a `*` in a name is not a wildcard).
    fn with_pathspecs(&self, repo: &Path, args: &[&str], paths: &[&str]) -> Result<()> {
        let mut list = Vec::new();
        for p in paths {
            list.extend_from_slice(p.as_bytes());
            list.push(0);
        }
        let cmd = self
            .write_cmd(repo)
            .arg("--literal-pathspecs")
            .args(args.iter().copied())
            .args(["--pathspec-from-file=-", "--pathspec-file-nul"])
            .stdin(list);
        process::run(&cmd)?.check().map(drop)
    }

    // -----------------------------------------------------------------
    // Commit (5.6)
    // -----------------------------------------------------------------

    /// Commit the index with `message`. Hooks run as usual; when one fails
    /// its output is the error.
    pub fn commit(&self, repo: &Path, message: &str, amend: bool) -> Result<String> {
        self.commit_with_index(repo, message, amend, None)
    }

    /// `git commit`, from the index at `index` when given (`GIT_INDEX_FILE`).
    fn commit_with_index(&self, repo: &Path, message: &str, amend: bool, index: Option<&Path>) -> Result<String> {
        let mut cmd = self
            .write_cmd(repo)
            .args(["commit", "-F", "-"])
            .stdin(message.as_bytes().to_vec())
            // Hooks (tests, linters) can be slow.
            .timeout(Duration::from_secs(600));
        if amend {
            cmd = cmd.arg("--amend");
        }
        if let Some(index) = index {
            cmd = cmd.var("GIT_INDEX_FILE", index.to_string_lossy().into_owned());
        }
        Ok(process::run(&cmd)?.check()?.stdout_str())
    }

    /// Commit the files the Git tab has checked:
    ///
    /// - with `stage`, first stage every new and changed file except
    ///   `skip` (unchecked rows; inner repositories are always skipped), as
    ///   Stage All does;
    /// - then commit the index without `leave_out` (unchecked staged
    ///   files): those are committed from a copy of the index in which they
    ///   are set back to HEAD, so they stay staged for a later commit (as
    ///   `git commit --only` does).
    pub fn commit_selected(
        &self,
        repo: &Path,
        message: &str,
        amend: bool,
        stage: bool,
        skip: &[String],
        leave_out: &[String],
    ) -> Result<String> {
        if stage {
            self.stage_all_except(repo, skip)?;
        }
        if leave_out.is_empty() {
            return self.commit(repo, message, amend);
        }
        let index = self.read_ok(repo, &["rev-parse", "--git-path", "index"])?;
        let index = repo.join(index.trim());
        let temp = index.with_file_name("anveg-commit-index");
        std::fs::copy(&index, &temp)
            .with_context(|| format!("could not copy the index to {}", temp.display()))?;
        let result = (|| {
            let temp_var = temp.to_string_lossy().into_owned();
            let mut args: Vec<&str> = if self.has_head(repo) {
                vec!["reset", "-q", "HEAD", "--"]
            } else {
                vec!["rm", "--cached", "-r", "-q", "--ignore-unmatch", "--"]
            };
            args.extend(leave_out.iter().map(String::as_str));
            let cmd = self
                .write_cmd(repo)
                .var("GIT_INDEX_FILE", temp_var)
                .args(args.iter().copied());
            // `git reset` exits 1 when files are left modified: not a failure.
            let out = process::run(&cmd)?;
            if !out.success() && out.code != Some(1) {
                out.check()?;
            }
            self.commit_with_index(repo, message, amend, Some(&temp))
        })();
        let _ = std::fs::remove_file(&temp);
        result
    }

    /// `git add -A` everywhere but inner repositories and `skip`.
    pub fn stage_all_except(&self, repo: &Path, skip: &[String]) -> Result<()> {
        let mut excludes: Vec<String> = self
            .status(repo)
            .map(|s| s.inner_repos().map(|p| format!(":(exclude){p}")).collect())
            .unwrap_or_default();
        excludes.extend(skip.iter().map(|p| format!(":(exclude,literal){p}")));
        let mut args = vec!["add", "-A"];
        if !excludes.is_empty() {
            args.extend(["--", "."]);
            args.extend(excludes.iter().map(String::as_str));
        }
        self.write(repo, &args).map(drop)
    }

    pub fn last_commit_message(&self, repo: &Path) -> Result<String> {
        Ok(self
            .read_ok(repo, &["log", "-1", "--format=%B"])?
            .trim_end()
            .to_owned())
    }

    // -----------------------------------------------------------------
    // Branches and remotes (5.7)
    // -----------------------------------------------------------------

    pub fn branches(&self, repo: &Path) -> Result<Vec<Branch>> {
        let out = self.read_ok(
            repo,
            &[
                "for-each-ref",
                "--format=%(refname)%00%(refname:short)%00%(HEAD)%00%(upstream:short)%00%(objectname:short)%00%(committerdate:unix)%00%(subject)%00%(upstream:track)",
                "refs/heads",
                "refs/remotes",
            ],
        )?;
        Ok(parse_branches(&out))
    }

    /// The checked-out branch, `None` when detached.
    pub fn current_branch(&self, repo: &Path) -> Option<String> {
        self.read_lines(repo, &["symbolic-ref", "--short", "-q", "HEAD"])
            .ok()
            .and_then(|l| l.into_iter().next())
    }

    /// A remote's URL as configured (before any `url.*.insteadOf`
    /// rewriting, so a github.com remote still reads as one).
    pub fn remote_url(&self, repo: &Path, remote: &str) -> Result<String> {
        let key = format!("remote.{remote}.url");
        let url = self.read_ok(repo, &["config", "--get", &key])?.trim().to_owned();
        if url.is_empty() {
            anyhow::bail!("remote {remote} has no URL");
        }
        Ok(url)
    }

    /// The remote whose URL is github.com/`owner`/`name`.
    pub fn github_remote_name(&self, repo: &Path, owner: &str, name: &str) -> Option<String> {
        self.remotes(repo).ok()?.into_iter().find(|r| {
            self.remote_url(repo, r)
                .ok()
                .and_then(|u| crate::github_api::parse_remote(&u))
                .is_some_and(|(o, n)| o.eq_ignore_ascii_case(owner) && n.eq_ignore_ascii_case(name))
        })
    }

    /// `git fetch <remote> <refspec>` (network, with the token).
    pub fn fetch_refspec(&self, repo: &Path, remote: &str, refspec: &str) -> Result<()> {
        let cmd = self
            .write_cmd(repo)
            .args(["fetch", remote, refspec])
            .timeout(NETWORK_TIMEOUT);
        process::run(&cmd)?.check().map(drop)
    }

    /// Switch to `branch`; with `track`, create it from `<track>/<branch>`
    /// when it does not exist locally.
    pub fn switch_branch(&self, repo: &Path, branch: &str, track: Option<&str>) -> Result<()> {
        let exists = self
            .read(repo, &["rev-parse", "--verify", "-q", &format!("refs/heads/{branch}")])
            .is_ok_and(|o| o.success());
        match (exists, track) {
            (false, Some(remote)) => self
                .write(repo, &["switch", "-c", branch, "--track", &format!("{remote}/{branch}")])
                .map(drop),
            _ => self.write(repo, &["switch", branch]).map(drop),
        }
    }

    pub fn init(&self, dir: &Path) -> Result<()> {
        self.write(dir, &["init", "-q"]).map(drop)
    }

    pub fn add_remote(&self, repo: &Path, name: &str, url: &str) -> Result<()> {
        self.write(repo, &["remote", "add", name, url]).map(drop)
    }

    /// Stage everything and make the first commit.
    pub fn initial_commit(&self, repo: &Path, message: &str) -> Result<()> {
        self.stage_all(repo)?;
        self.commit(repo, message, false).map(drop)
    }

    /// `git clone <url> <dest>`: cancellable, with progress lines.
    pub fn clone_repo(
        &self,
        url: &str,
        dest: &Path,
        cancel: &CancelToken,
        progress: Option<process::Progress>,
    ) -> Result<()> {
        let parent = dest.parent().ok_or_else(|| anyhow::anyhow!("no parent folder"))?;
        let cmd = self
            .cmd(parent)
            .args(["clone", "--progress", url])
            .arg(dest.to_string_lossy().into_owned())
            .timeout(NETWORK_TIMEOUT)
            .logged(self.log.as_ref());
        let out = process::run_with(&cmd, Some(cancel), progress)?;
        if out.success() {
            Ok(())
        } else {
            bail!("{}", out.message())
        }
    }

    pub fn switch(&self, repo: &Path, branch: &Branch) -> Result<()> {
        if branch.remote {
            // "origin/feature" → a local "feature" tracking it (or the
            // existing local one).
            let local = branch
                .name
                .split_once('/')
                .map(|(_, rest)| rest)
                .unwrap_or(&branch.name);
            self.write(repo, &["switch", local]).map(drop)
        } else {
            self.write(repo, &["switch", &branch.name]).map(drop)
        }
    }

    pub fn create_branch(&self, repo: &Path, name: &str, start: Option<&str>) -> Result<()> {
        let mut args = vec!["switch", "-c", name];
        if let Some(start) = start {
            args.push(start);
        }
        self.write(repo, &args).map(drop)
    }

    pub fn rename_branch(&self, repo: &Path, from: &str, to: &str) -> Result<()> {
        self.write(repo, &["branch", "-m", from, to]).map(drop)
    }

    /// Delete a local branch. Without `force`, git refuses when the branch
    /// has unmerged commits; that error is [`DeleteError::Unmerged`].
    pub fn delete_branch(&self, repo: &Path, name: &str, force: bool) -> Result<()> {
        let flag = if force { "-D" } else { "-d" };
        match self.write(repo, &["branch", flag, name]) {
            Ok(_) => Ok(()),
            Err(e) if !force && e.to_string().contains("not fully merged") => {
                Err(DeleteError::Unmerged(e.to_string()).into())
            }
            Err(e) => Err(e),
        }
    }

    /// Merge `branch` into the current one. Uncommitted changes are saved
    /// first and put back after (`--autostash`), as Update Project does.
    pub fn merge_branch(&self, repo: &Path, branch: &str) -> Result<Integrated> {
        self.integrate(repo, &["merge", "--no-edit", "--autostash", branch])
    }

    /// Rebase the current branch onto `branch`, keeping uncommitted
    /// changes the same way.
    pub fn rebase_onto(&self, repo: &Path, branch: &str) -> Result<Integrated> {
        self.integrate(repo, &["rebase", "--autostash", branch])
    }

    fn integrate(&self, repo: &Path, args: &[&str]) -> Result<Integrated> {
        let head = || self.read_ok(repo, &["rev-parse", "HEAD"]).ok();
        let before = head();
        Ok(match self.step(repo, args)? {
            Step::Stopped => Integrated::Stopped,
            Step::Done => match self.unmerged_paths(repo)? {
                clash if !clash.is_empty() => Integrated::ChangesClash(clash),
                _ if head() == before => Integrated::UpToDate,
                _ => Integrated::Done,
            },
        })
    }

    /// Files with conflicts (each listed once).
    pub fn unmerged_paths(&self, repo: &Path) -> Result<Vec<String>> {
        let listed = self.read_ok(repo, &["ls-files", "-u", "-z"])?;
        let mut paths: Vec<String> = listed
            .split('\0')
            .filter_map(|l| l.split_once('\t').map(|(_, p)| p.to_owned()))
            .collect();
        paths.dedup();
        Ok(paths)
    }

    /// Switch to `branch`, taking uncommitted changes along. Git carries
    /// them itself unless the other branch changed the same files; then
    /// they are saved in the stash, the switch is made, and they are put
    /// back. Where they clash with the other branch the files are left
    /// conflicted (and the stash kept).
    ///
    /// For a remote branch pass its name on the remote ("feature" for
    /// "origin/feature"): git switches to a local branch tracking it.
    pub fn switch_keeping(&self, repo: &Path, target: &str) -> Result<Switched> {
        match self.write(repo, &["switch", target]) {
            Ok(_) => return Ok(Switched::Done),
            Err(e) if !switch_blocked_by_changes(&e.to_string()) => return Err(e),
            Err(_) => {}
        }
        let note = format!("Anveg: your changes while switching to {target}");
        self.write(repo, &["stash", "push", "--include-untracked", "-m", &note])?;
        if let Err(e) = self.write(repo, &["switch", target]) {
            // Put things back as they were.
            let _ = self.write(repo, &["stash", "pop"]);
            return Err(e);
        }
        match self.write(repo, &["stash", "pop"]) {
            Ok(_) => Ok(Switched::Carried),
            Err(e) => {
                let clash = self.unmerged_paths(repo)?;
                if clash.is_empty() {
                    bail!(
                        "Switched to {target}, but your changes could not be put back:\n{e:#}\n\n\
                         They are kept in Git ▸ Stash (“{note}”)."
                    );
                }
                Ok(Switched::Clashed(clash))
            }
        }
    }

    /// The remote a local branch pushes to: its upstream's remote, else
    /// `origin`, else the first remote.
    pub fn push_remote(&self, repo: &Path, branch: &str) -> Option<String> {
        let key = format!("branch.{branch}.remote");
        if let Ok(r) = self.read_ok(repo, &["config", "--get", &key]) {
            let r = r.trim();
            if !r.is_empty() && r != "." {
                return Some(r.to_owned());
            }
        }
        let remotes = self.remotes(repo).ok()?;
        remotes.iter().find(|r| *r == "origin").or(remotes.first()).cloned()
    }

    pub fn check_branch_name(&self, repo: &Path, name: &str) -> bool {
        self.read(repo, &["check-ref-format", "--branch", name])
            .is_ok_and(|o| o.success())
    }

    /// A read-only command's non-empty output lines (fails on a non-zero
    /// exit).
    pub fn read_lines(&self, repo: &Path, args: &[&str]) -> Result<Vec<String>> {
        Ok(self
            .read_ok(repo, args)?
            .lines()
            .map(str::to_owned)
            .filter(|l| !l.is_empty())
            .collect())
    }

    /// The patch between two commits (`from` → `to`).
    pub fn range_diff(&self, repo: &Path, from: &str, to: &str) -> Result<String> {
        self.read_ok(
            repo,
            &["diff", "--no-ext-diff", "--no-color", "-M", from, to],
        )
    }

    pub fn remotes(&self, repo: &Path) -> Result<Vec<String>> {
        Ok(self
            .read_ok(repo, &["remote"])?
            .lines()
            .map(str::to_owned)
            .filter(|l| !l.is_empty())
            .collect())
    }

    /// Run a network command (fetch, pull, push): cancellable, with stderr
    /// progress lines.
    pub fn network(
        &self,
        repo: &Path,
        op: &NetworkOp,
        cancel: &CancelToken,
        progress: Option<process::Progress>,
    ) -> Result<String> {
        let args = network_args(op);
        let cmd = self
            .write_cmd(repo)
            .args(args)
            .arg("--progress")
            .timeout(NETWORK_TIMEOUT);
        let out = process::run_with(&cmd, Some(cancel), progress)?;
        if out.success() {
            Ok(out.message())
        } else {
            let message = out.message();
            if is_auth_failure(&message) {
                bail!(
                    "{message}\n\nGit could not sign in. Set up a credential helper \
                     (for example `gh auth setup-git`), or run the command in the \
                     Terminal tab."
                );
            }
            bail!("{message}")
        }
    }

    // -----------------------------------------------------------------
    // History and stash (5.8–5.9)
    // -----------------------------------------------------------------

    pub fn log(&self, repo: &Path, limit: usize) -> Result<Vec<Commit>> {
        if !self.has_head(repo) {
            return Ok(Vec::new());
        }
        let n = limit.to_string();
        let out = self.read_ok(
            repo,
            &[
                "log",
                "-n",
                &n,
                "--format=%H%x00%h%x00%an%x00%at%x00%s%x1e",
            ],
        )?;
        Ok(parse_log(&out))
    }

    /// The commits that changed `rel` (a file, a folder, or "." for the
    /// whole repository), newest first, with what each changed under it.
    /// A file's history follows renames (`--follow`); a folder's lists the
    /// commits that changed anything inside it under its current name.
    /// Merges count with what they changed against their first parent.
    pub fn path_log(&self, repo: &Path, rel: &str, file: bool, limit: usize) -> Result<Vec<PathCommit>> {
        if !self.has_head(repo) {
            return Ok(Vec::new());
        }
        let n = limit.to_string();
        let mut args = vec![
            "--literal-pathspecs",
            "log",
            "-n",
            &n,
            "--format=%x1e%H%x00%h%x00%an%x00%at%x00%s",
            "--name-status",
            "-z",
            "--diff-merges=first-parent",
        ];
        if file {
            args.extend(["--follow", "-M"]);
        }
        args.extend(["--", rel]);
        Ok(parse_path_log(&self.read_ok(repo, &args)?))
    }

    /// The patch commit `sha` made to `paths` (a file's path then, and its
    /// old name when the commit renamed it; or a folder).
    pub fn commit_diff_paths(&self, repo: &Path, sha: &str, paths: &[String]) -> Result<String> {
        let mut args = vec![
            "--literal-pathspecs",
            "show",
            "--format=",
            "--no-ext-diff",
            "--no-color",
            "-m",
            "--first-parent",
            "-M",
            sha,
            "--",
        ];
        args.extend(paths.iter().map(String::as_str));
        self.read_ok(repo, &args)
    }

    /// What getting `rel` as it was in commit `sha` would change on disk.
    /// `from` is the file's path in that commit when it had another name
    /// (a file's history across a rename); then its content is compared
    /// with the file at `rel`.
    pub fn revision_plan(&self, repo: &Path, sha: &str, rel: &str, from: Option<&str>) -> Result<RevisionPlan> {
        let mut plan = RevisionPlan::default();
        if let Some(from) = from.filter(|f| *f != rel) {
            let then = self.blob_at(repo, sha, from)?;
            match std::fs::read(repo.join(rel)) {
                Ok(now) if now == then => {}
                Ok(_) => plan.overwrite.push(rel.to_owned()),
                Err(_) => plan.create.push(rel.to_owned()),
            }
            return Ok(plan);
        }
        let out = self.read_ok(
            repo,
            &["--literal-pathspecs", "diff", "--name-status", "--no-renames", "-z", sha, "--", rel],
        )?;
        let mut fields = out.split('\0').filter(|f| !f.is_empty());
        while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
            let on_disk = repo.join(path).symlink_metadata().is_ok();
            let list = match (status.chars().next(), on_disk) {
                // Not in that commit: it goes.
                (Some('A'), true) => &mut plan.remove,
                (Some('A'), false) => continue,
                // In that commit but not in the index, yet on disk (put
                // back by an earlier Get, or never added): only when it
                // differs.
                (Some('D'), true) => {
                    if std::fs::read(repo.join(path)).is_ok_and(|now| {
                        self.blob_at(repo, sha, path).is_ok_and(|then| then == now)
                    }) {
                        continue;
                    }
                    &mut plan.overwrite
                }
                (_, true) => &mut plan.overwrite,
                (_, false) => &mut plan.create,
            };
            list.push(path.to_owned());
        }
        Ok(plan)
    }

    /// Put `rel` on disk as it was in commit `sha` (see
    /// [`Self::revision_plan`]), touching nothing in git: the index, the
    /// branch and the history stay as they are, so the result shows as
    /// changes to commit or roll back. Files not in git are left alone.
    /// With `backup`, every file overwritten or removed is copied to the
    /// Trash first. Returns what was done.
    pub fn get_revision(
        &self,
        repo: &Path,
        sha: &str,
        rel: &str,
        from: Option<&str>,
        backup: bool,
    ) -> Result<RevisionPlan> {
        let plan = self.revision_plan(repo, sha, rel, from)?;
        if plan.is_empty() {
            return Ok(plan);
        }
        if backup {
            let touched: Vec<&str> = plan.overwrite.iter().chain(&plan.remove).map(String::as_str).collect();
            let short = &sha[..sha.len().min(7)];
            let name = match rel {
                "." => repo
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "repository".into()),
                rel => rel.rsplit('/').next().unwrap_or(rel).to_owned(),
            };
            copy_files_to_trash(repo, &touched, &format!("Before getting {name} from {short}"))?;
        }
        match from.filter(|f| *f != rel) {
            Some(from) => {
                let bytes = self.blob_at(repo, sha, from)?;
                let dst = repo.join(rel);
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent).with_context(|| format!("could not make {}", parent.display()))?;
                }
                std::fs::write(&dst, bytes).with_context(|| format!("could not write {}", dst.display()))?;
            }
            None => {
                let source = format!("--source={sha}");
                self.with_pathspecs(repo, &["restore", &source, "--worktree"], &[rel])?;
            }
        }
        Ok(plan)
    }

    /// Who last changed each line of `rel` as it reads in `contents` (the
    /// editor's text, saved or not, as it would be written):
    /// `git blame --porcelain --contents -`.
    /// Lines the commits don't have come back as not committed. Fails for
    /// a file git doesn't track, or a repository without commits.
    pub fn blame(&self, repo: &Path, rel: &str, contents: &[u8]) -> Result<Blame> {
        let cmd = self
            .cmd(repo)
            .args(["--literal-pathspecs", "blame", "--porcelain", "--contents", "-", "--", rel])
            .stdin(contents.to_vec());
        let out = process::run(&cmd)?.check()?.stdout_str();
        let mut blame = parse_blame(&out);
        // The commits' whole messages, for the hover card: one call.
        let shas: Vec<&str> = blame
            .commits
            .iter()
            .filter(|c| !c.uncommitted)
            .map(|c| c.sha.as_str())
            .collect();
        if !shas.is_empty() {
            let cmd = self
                .cmd(repo)
                .args(["log", "--no-walk=unsorted", "--stdin", "--format=%x1e%H%x00%B"])
                .stdin(format!("{}\n", shas.join("\n")).into_bytes());
            if let Ok(out) = process::run(&cmd).and_then(Output::check) {
                let text = out.stdout_str();
                let bodies = out_records(&text);
                for c in &mut blame.commits {
                    if let Some(body) = bodies.get(c.sha.as_str()) {
                        c.message = body.trim_end().to_owned();
                    }
                }
            }
        }
        Ok(blame)
    }

    /// The content of `path` in commit `sha`, as a checkout would write it
    /// (line endings and other filters applied).
    fn blob_at(&self, repo: &Path, sha: &str, path: &str) -> Result<Vec<u8>> {
        let spec = format!("{sha}:{path}");
        Ok(self.read(repo, &["cat-file", "--filters", &spec])?.check()?.stdout)
    }

    pub fn stashes(&self, repo: &Path) -> Result<Vec<Stash>> {
        let out = self.read_ok(repo, &["stash", "list", "--format=%gd%x00%gs%x00%ct"])?;
        Ok(parse_stashes(&out))
    }

    pub fn stash_push(&self, repo: &Path, message: Option<&str>) -> Result<()> {
        let mut args = vec!["stash", "push", "--include-untracked"];
        if let Some(m) = message.filter(|m| !m.trim().is_empty()) {
            args.extend(["-m", m]);
        }
        self.write(repo, &args).map(drop)
    }

    pub fn stash_op(&self, repo: &Path, op: StashOp, name: &str) -> Result<()> {
        let verb = match op {
            StashOp::Apply => "apply",
            StashOp::Pop => "pop",
            StashOp::Drop => "drop",
        };
        self.write(repo, &["stash", verb, name]).map(drop)
    }

    /// The commits on the current branch that are not on `base`, oldest
    /// first: (subject, body). For pre-filling a pull request.
    pub fn commits_since(&self, repo: &Path, base: &str) -> Result<Vec<(String, String)>> {
        let range = format!("{base}..HEAD");
        let out = self.read_ok(
            repo,
            &["log", "--reverse", "--format=%s%x00%b%x1e", &range],
        )?;
        Ok(out
            .split('\x1e')
            .filter_map(|r| {
                let r = r.trim_start_matches('\n');
                let (s, b) = r.split_once('\0')?;
                Some((s.to_owned(), b.trim().to_owned()))
            })
            .collect())
    }
}

/// Which diff of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    Unstaged,
    Staged,
    Untracked,
}

/// How `git pull` integrates (a setting; fast-forward only by default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullMode {
    #[default]
    FastForwardOnly,
    Merge,
    Rebase,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetworkOp {
    Fetch,
    /// `autostash`: save uncommitted changes first and put them back
    /// afterwards (`git pull --autostash`).
    Pull { mode: PullMode, autostash: bool },
    /// `set_upstream`: the remote to publish the branch to.
    Push { set_upstream: Option<String> },
    /// Push one local branch (not necessarily the current one) to `remote`;
    /// `set_upstream` makes the remote branch its upstream (publishing it).
    PushBranch { remote: String, branch: String, set_upstream: bool },
    /// Delete `branch` on `remote` (`git push <remote> --delete <branch>`).
    DeleteRemoteBranch { remote: String, branch: String },
}

/// What left files conflicted, and so which index stage is yours: git
/// keeps the common ancestor in stage 1, "ours" in 2 and "theirs" in 3,
/// but in a rebase "ours" is the branch being rebased onto, and when a
/// stash is put back "ours" is the code you just updated to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictOp {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Stash,
}

impl ConflictOp {
    pub fn of_git_dir(dir: &Path) -> Self {
        if dir.join("rebase-merge").is_dir() || dir.join("rebase-apply").is_dir() {
            Self::Rebase
        } else if dir.join("MERGE_HEAD").is_file() {
            Self::Merge
        } else if dir.join("CHERRY_PICK_HEAD").is_file() {
            Self::CherryPick
        } else if dir.join("REVERT_HEAD").is_file() {
            Self::Revert
        } else {
            Self::Stash
        }
    }

    /// The index stage that holds your version (the other one is 2 or 3).
    pub fn yours_stage(self) -> u8 {
        match self {
            Self::Merge | Self::CherryPick | Self::Revert => 2,
            Self::Rebase | Self::Stash => 3,
        }
    }

    /// Short names for your version and the other one.
    pub fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Merge => ("Yours", "Theirs (being merged in)"),
            Self::Rebase => ("Yours (your commit)", "Theirs (rebasing onto)"),
            Self::CherryPick => ("Yours", "Theirs (cherry-picked commit)"),
            Self::Revert => ("Yours", "Theirs (the revert)"),
            Self::Stash => ("Your changes", "Theirs (the update)"),
        }
    }
}

/// A merge, rebase, cherry-pick or revert that stopped part way (on
/// conflicts, or a merge waiting for its commit).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InProgress {
    /// Never [`ConflictOp::Stash`].
    pub op: ConflictOp,
    /// Merge: what is merged in ("feature", "origin/main"). Rebase: the
    /// branch being rebased. Cherry-pick and revert: the commit's summary.
    pub what: Option<String>,
    /// Rebase: the step it stopped at, of how many.
    pub step: Option<(usize, usize)>,
}

impl InProgress {
    /// Read from the git directory (files only, no git command).
    pub fn read(git_dir: &Path) -> Option<Self> {
        let op = ConflictOp::of_git_dir(git_dir);
        let text = |name: &str| {
            std::fs::read_to_string(git_dir.join(name))
                .ok()
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
        };
        let first_line = |name: &str| text(name).and_then(|t| t.lines().next().map(str::to_owned));
        match op {
            ConflictOp::Stash => None,
            ConflictOp::Rebase => {
                let dir = if git_dir.join("rebase-merge").is_dir() {
                    "rebase-merge"
                } else {
                    "rebase-apply"
                };
                let num = |names: [&str; 2]| {
                    names
                        .iter()
                        .find_map(|n| text(&format!("{dir}/{n}")))
                        .and_then(|t| t.parse::<usize>().ok())
                };
                let step = num(["msgnum", "next"]).zip(num(["end", "last"]));
                let what = text(&format!("{dir}/head-name"))
                    .map(|h| h.trim_start_matches("refs/heads/").to_owned())
                    .filter(|h| h != "detached HEAD");
                Some(Self { op, what, step })
            }
            ConflictOp::Merge => {
                let what = first_line("MERGE_MSG").map(|l| merged_name(&l));
                Some(Self { op, what, step: None })
            }
            ConflictOp::CherryPick | ConflictOp::Revert => Some(Self {
                op,
                what: first_line("MERGE_MSG"),
                step: None,
            }),
        }
    }
}

/// What Continue or Skip led to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The operation is finished.
    Done,
    /// It stopped again (the next commit of a rebase has conflicts too).
    Stopped,
}

/// How merging a branch in, or rebasing onto one, ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Integrated {
    Done,
    /// Nothing to do: the current branch already had everything.
    UpToDate,
    /// Stopped on conflicts: the merge or rebase is in progress.
    Stopped,
    /// Done, but putting the uncommitted changes back clashed with it in
    /// these files (left conflicted; the changes are also in the stash).
    ChangesClash(Vec<String>),
}

/// How a switch that keeps uncommitted changes ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Switched {
    /// Switched; any changes came along as they were.
    Done,
    /// The changes had to be saved and put back, and they were.
    Carried,
    /// Switched, but these files clash with the changes put back.
    Clashed(Vec<String>),
}

/// Git refused to switch because uncommitted changes would be lost.
pub fn switch_blocked_by_changes(message: &str) -> bool {
    let m = message.to_lowercase();
    m.contains("would be overwritten by checkout") || m.contains("please commit your changes or stash them")
}

/// "origin/feature" → ("origin", "feature"), with the longest matching
/// remote name (remote names may contain "/").
pub fn split_remote_branch(name: &str, remotes: &[String]) -> Option<(String, String)> {
    remotes
        .iter()
        .filter(|r| name.len() > r.len() + 1 && name.starts_with(r.as_str()) && name.as_bytes()[r.len()] == b'/')
        .max_by_key(|r| r.len())
        .map(|r| (r.clone(), name[r.len() + 1..].to_owned()))
}

/// "Merge branch 'feature' into main" → "feature"; anything else as is.
fn merged_name(line: &str) -> String {
    let quoted = line.split('\'').nth(1).filter(|q| !q.is_empty());
    match quoted {
        Some(q) if line.starts_with("Merge ") => q.to_owned(),
        _ => line.to_owned(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StashOp {
    Apply,
    Pop,
    Drop,
}

/// A branch could not be deleted.
#[derive(Debug, Clone)]
pub enum DeleteError {
    Unmerged(String),
}

impl std::fmt::Display for DeleteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unmerged(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for DeleteError {}

/// Whether git's message says it could not authenticate.
pub fn is_auth_failure(message: &str) -> bool {
    let m = message.to_lowercase();
    [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "invalid username or password",
    ]
    .iter()
    .any(|s| m.contains(s))
}

// ---------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------

/// Whether `dir` is the top of a repository or a linked worktree now: it
/// has a `.git` folder, or a `.git` file whose repository still exists. (A
/// worktree's `.git` is a file; removing the worktree takes away what it
/// points to, sometimes leaving the file.)
pub fn is_repo_root(dir: &Path) -> bool {
    let dot_git = dir.join(".git");
    if dot_git.is_dir() {
        return true;
    }
    std::fs::read_to_string(&dot_git).is_ok_and(|text| {
        text.trim_end()
            .strip_prefix("gitdir: ")
            // (join keeps an absolute path as it is.)
            .is_some_and(|to| dir.join(to).is_dir())
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: Option<String>,
}

pub fn parse_worktrees(text: &str) -> Vec<Worktree> {
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut path = None;
        let mut branch = None;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(PathBuf::from(p));
            } else if let Some(b) = line.strip_prefix("branch ") {
                branch = Some(b.trim_start_matches("refs/heads/").to_owned());
            }
        }
        if let Some(path) = path {
            out.push(Worktree { path, branch });
        }
    }
    out
}

/// The branch line of `git status --porcelain=v2 --branch`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchStatus {
    /// `None` when detached.
    pub head: Option<String>,
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

/// Which section of the Git panel an entry is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    Conflicts,
    Staged,
    Changes,
    Untracked,
}

/// What happened to a file, for its letter in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
    Conflicted,
}

impl Change {
    fn from_code(c: char) -> Option<Self> {
        Some(match c {
            'A' => Self::Added,
            'M' => Self::Modified,
            'D' => Self::Deleted,
            'R' => Self::Renamed,
            'C' => Self::Copied,
            'T' => Self::TypeChanged,
            _ => return None,
        })
    }

    pub fn letter(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Copied => "C",
            Self::TypeChanged => "T",
            Self::Untracked => "U",
            Self::Conflicted => "!",
        }
    }
}

/// One file in one section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusEntry {
    pub path: String,
    pub orig_path: Option<String>,
    pub section: Section,
    pub change: Change,
}

impl StatusEntry {
    /// An untracked folder with its own `.git` (with every untracked file
    /// listed, only such a folder ends in `/`).
    pub fn is_inner_repo(&self) -> bool {
        self.section == Section::Untracked && self.path.ends_with('/')
    }
}

/// What [`Git::rollback`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RolledBack {
    /// Files put back as in the last commit.
    pub restored: usize,
    /// New files taken out of git again (kept on disk).
    pub unstaged: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub branch: BranchStatus,
    pub entries: Vec<StatusEntry>,
    pub ignored: Ignored,
}

/// What git ignores in a repository, relative to it: folders with no
/// tracked file in them, and single files (at most [`Ignored::MAX_FILES`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ignored {
    folders: HashSet<PathBuf>,
    files: HashSet<PathBuf>,
}

impl Ignored {
    /// Past this, a change to an ignored file only costs a `git status`.
    pub const MAX_FILES: usize = 5_000;

    /// `path` as git prints it: a folder ends in `/`.
    fn add(&mut self, path: &str) {
        if let Some(folder) = path.strip_suffix('/') {
            self.folders.insert(folder.into());
        } else if self.files.len() < Self::MAX_FILES {
            self.files.insert(path.into());
        }
    }

    /// Whether a change at `rel` can't show in `git status`: an ignored
    /// file, an ignored folder or anything in one.
    pub fn covers(&self, rel: &Path) -> bool {
        self.files.contains(rel) || rel.ancestors().any(|p| self.folders.contains(p))
    }
}

/// What `git add` would do for a path (a file, or a folder with what is
/// under it), for the Files tab's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addable {
    /// Tracked and unchanged, or every change already staged.
    Nothing,
    /// Something not in git yet (a new file).
    New,
    /// Tracked, with changes not staged.
    Changes,
}

impl Status {
    /// The entries for `rel` and, for a folder, everything under it ("."
    /// is the repository's root).
    fn entries_under<'a>(&'a self, rel: &'a str) -> impl Iterator<Item = &'a StatusEntry> + 'a {
        let all = rel == "." || rel.is_empty();
        self.entries.iter().filter(move |e| {
            all || e.path == rel || e.path.strip_prefix(rel).is_some_and(|r| r.starts_with('/'))
        })
    }

    /// Whether Add to Git has anything to do for `rel`. Conflicts don't
    /// count: they are resolved in the Git tab.
    pub fn addable(&self, rel: &str) -> Addable {
        let mut out = Addable::Nothing;
        for e in self.entries_under(rel) {
            match e.section {
                Section::Untracked => return Addable::New,
                Section::Changes => out = Addable::Changes,
                Section::Staged | Section::Conflicts => {}
            }
        }
        out
    }

    /// The paths Rollback takes back under `rel` (a file, a folder, "."
    /// for the whole repository): every change, staged or not, and a
    /// renamed file's old name. Not files outside git, and not conflicts
    /// (those are resolved, or the merge aborted, in the Git tab).
    pub fn rollback_paths(&self, rel: &str) -> Vec<String> {
        let mut out = Vec::new();
        for e in self.entries_under(rel) {
            if matches!(e.section, Section::Untracked | Section::Conflicts) {
                continue;
            }
            out.push(e.path.clone());
            out.extend(e.orig_path.clone());
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// How many conflicted files are under `rel`.
    pub fn conflicts_under(&self, rel: &str) -> usize {
        self.entries_under(rel).filter(|e| e.section == Section::Conflicts).count()
    }

    /// The change a folder is coloured by: the most pressing one under it
    /// (conflicts, then edits, then new files, then staged additions).
    pub fn folder_change(&self, rel: &str) -> Option<Change> {
        let rank = |c: Change| match c {
            Change::Conflicted => 0,
            Change::Modified | Change::Deleted | Change::Renamed | Change::Copied | Change::TypeChanged => 1,
            Change::Untracked => 2,
            Change::Added => 3,
        };
        self.entries_under(rel).map(|e| e.change).min_by_key(|c| rank(*c))
    }

    pub fn section(&self, section: Section) -> impl Iterator<Item = &StatusEntry> {
        self.entries.iter().filter(move |e| e.section == section)
    }

    /// Untracked folders that are repositories of their own (git lists
    /// such a folder as one entry ending in `/`, never its files), without
    /// the `/`.
    pub fn inner_repos(&self) -> impl Iterator<Item = &str> {
        self.section(Section::Untracked)
            .filter(|e| e.is_inner_repo())
            .map(|e| e.path.trim_end_matches('/'))
    }

    pub fn has_staged(&self) -> bool {
        self.section(Section::Staged).next().is_some()
    }

    pub fn is_clean(&self) -> bool {
        self.entries.is_empty()
    }

    /// The change of `path` as the file tree colours it: conflicts win,
    /// then unstaged/untracked, then staged.
    pub fn file_change(&self, path: &str) -> Option<Change> {
        let mut best: Option<(Section, Change)> = None;
        for e in self.entries.iter().filter(|e| e.path == path) {
            if best.is_none_or(|(s, _)| e.section < s) {
                best = Some((e.section, e.change));
            }
        }
        best.map(|(_, c)| c)
    }
}

/// Parse `git status --porcelain=v2 -z --branch`.
/// The `! path` records of `git status --porcelain=v2 -z --ignored`: the
/// first `max` paths, and how many there are.
pub fn parse_ignored(bytes: &[u8], max: usize) -> (Vec<String>, usize) {
    let text = String::from_utf8_lossy(bytes);
    let all: Vec<&str> = text.split('\0').filter_map(|r| r.strip_prefix("! ")).collect();
    let total = all.len();
    (all.into_iter().take(max).map(str::to_owned).collect(), total)
}

pub fn parse_status(bytes: &[u8]) -> Status {
    let text = String::from_utf8_lossy(bytes);
    let mut fields = text.split('\0').peekable();
    let mut status = Status::default();
    while let Some(record) = fields.next() {
        if record.is_empty() {
            continue;
        }
        if let Some(header) = record.strip_prefix("# ") {
            let (key, value) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.oid" => status.branch.oid = Some(value.to_owned()),
                "branch.head" => {
                    status.branch.head = (value != "(detached)").then(|| value.to_owned())
                }
                "branch.upstream" => status.branch.upstream = Some(value.to_owned()),
                "branch.ab" => {
                    for part in value.split(' ') {
                        if let Some(n) = part.strip_prefix('+') {
                            status.branch.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            status.branch.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let kind = record.chars().next().unwrap_or(' ');
        match kind {
            '1' | '2' => {
                // 1 XY sub mH mI mW hH hI path
                // 2 XY sub mH mI mW hH hI Xscore path<NUL>origPath
                let n = if kind == '1' { 9 } else { 10 };
                let parts: Vec<&str> = record.splitn(n, ' ').collect();
                let Some(path) = parts.get(n - 1) else {
                    continue;
                };
                let orig = if kind == '2' {
                    fields.next().map(str::to_owned)
                } else {
                    None
                };
                let xy: Vec<char> = parts.get(1).map(|s| s.chars().collect()).unwrap_or_default();
                let (x, y) = (
                    xy.first().copied().unwrap_or('.'),
                    xy.get(1).copied().unwrap_or('.'),
                );
                if let Some(change) = Change::from_code(x) {
                    status.entries.push(StatusEntry {
                        path: (*path).to_owned(),
                        orig_path: orig.clone(),
                        section: Section::Staged,
                        change,
                    });
                }
                if let Some(change) = Change::from_code(y) {
                    status.entries.push(StatusEntry {
                        path: (*path).to_owned(),
                        orig_path: None,
                        section: Section::Changes,
                        change,
                    });
                }
            }
            'u' => {
                // u XY sub m1 m2 m3 mW h1 h2 h3 path
                let parts: Vec<&str> = record.splitn(11, ' ').collect();
                if let Some(path) = parts.get(10) {
                    status.entries.push(StatusEntry {
                        path: (*path).to_owned(),
                        orig_path: None,
                        section: Section::Conflicts,
                        change: Change::Conflicted,
                    });
                }
            }
            '!' => {
                if let Some(path) = record.get(2..) {
                    status.ignored.add(path);
                }
            }
            '?' => {
                if let Some(path) = record.get(2..) {
                    status.entries.push(StatusEntry {
                        path: path.to_owned(),
                        orig_path: None,
                        section: Section::Untracked,
                        change: Change::Untracked,
                    });
                }
            }
            _ => {}
        }
    }
    status
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// Short name: `main`, `origin/main`.
    pub name: String,
    pub remote: bool,
    pub current: bool,
    pub upstream: Option<String>,
    pub sha: String,
    pub time: i64,
    pub subject: String,
    /// Commits not on the upstream yet (to push), and commits on the
    /// upstream not here yet (to pull). Both 0 without an upstream.
    pub ahead: u32,
    pub behind: u32,
    /// The upstream was deleted on the remote (`[gone]`).
    pub upstream_gone: bool,
}

/// `%(upstream:track)`: "[ahead 2, behind 1]", "[gone]" or "".
fn parse_track(track: &str) -> (u32, u32, bool) {
    let inner = track.trim().trim_start_matches('[').trim_end_matches(']');
    let mut ahead_behind = (0, 0);
    for part in inner.split(',').map(str::trim) {
        if let Some(n) = part.strip_prefix("ahead ") {
            ahead_behind.0 = n.parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            ahead_behind.1 = n.parse().unwrap_or(0);
        }
    }
    (ahead_behind.0, ahead_behind.1, inner == "gone")
}

pub fn parse_branches(text: &str) -> Vec<Branch> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\0').collect();
            if f.len() < 7 {
                return None;
            }
            let remote = f[0].starts_with("refs/remotes/");
            // Skip "origin/HEAD" symbolic refs.
            if remote && f[0].ends_with("/HEAD") {
                return None;
            }
            let (ahead, behind, upstream_gone) = parse_track(f.get(7).copied().unwrap_or(""));
            Some(Branch {
                name: f[1].to_owned(),
                remote,
                current: f[2] == "*",
                upstream: (!f[3].is_empty()).then(|| f[3].to_owned()),
                sha: f[4].to_owned(),
                time: f[5].parse().unwrap_or(0),
                subject: f[6].to_owned(),
                ahead,
                behind,
                upstream_gone,
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub short: String,
    pub author: String,
    pub time: i64,
    pub subject: String,
}

pub fn parse_log(text: &str) -> Vec<Commit> {
    text.split('\x1e')
        .filter_map(|r| {
            let r = r.trim_start_matches('\n');
            let f: Vec<&str> = r.split('\0').collect();
            (f.len() >= 5).then(|| Commit {
                sha: f[0].to_owned(),
                short: f[1].to_owned(),
                author: f[2].to_owned(),
                time: f[3].parse().unwrap_or(0),
                subject: f[4].to_owned(),
            })
        })
        .collect()
}

/// One file a commit changed, as `git log --name-status` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathChange {
    /// `A`, `M`, `D`, `R`, `C`, `T`.
    pub status: char,
    pub path: String,
    /// The name before, for a rename or copy.
    pub old_path: Option<String>,
}

/// Who last changed each line of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blame {
    /// Each commit once, in the order first seen.
    pub commits: Vec<BlameCommit>,
    /// Each line's commit, as an index into `commits`.
    pub lines: Vec<usize>,
}

impl Blame {
    pub fn line(&self, line: usize) -> Option<&BlameCommit> {
        self.commits.get(*self.lines.get(line)?)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlameCommit {
    pub sha: String,
    pub author: String,
    /// Author time, Unix seconds.
    pub time: i64,
    pub summary: String,
    /// The whole message (the summary until it's read).
    pub message: String,
    /// Lines changed in the editor or the working tree.
    pub uncommitted: bool,
}

impl BlameCommit {
    pub fn short(&self) -> &str {
        self.sha.get(..7).unwrap_or(&self.sha)
    }
}

/// Parses `git blame --porcelain`: a header line `sha orig final [count]`
/// for each line, the commit's fields the first time it's seen, then the
/// line itself after a tab.
pub fn parse_blame(text: &str) -> Blame {
    let mut blame = Blame::default();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut current: Option<usize> = None;
    for line in text.lines() {
        if line.starts_with('\t') {
            if let Some(ix) = current {
                blame.lines.push(ix);
            }
            continue;
        }
        let Some(ix) = current else {
            current = blame_header(line, &mut blame, &mut index);
            continue;
        };
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        let header_sha = key.len() == 40 && key.bytes().all(|b| b.is_ascii_hexdigit());
        if header_sha {
            current = blame_header(line, &mut blame, &mut index);
            continue;
        }
        let Some(c) = blame.commits.get_mut(ix) else { continue };
        match key {
            "author" => c.author = value.to_owned(),
            "author-time" => c.time = value.parse().unwrap_or(0),
            "summary" => {
                c.summary = value.to_owned();
                c.message = value.to_owned();
            }
            _ => {}
        }
    }
    blame
}

fn blame_header(line: &str, blame: &mut Blame, index: &mut HashMap<String, usize>) -> Option<usize> {
    let sha = line.split(' ').next().filter(|s| s.len() == 40)?;
    if let Some(&ix) = index.get(sha) {
        return Some(ix);
    }
    blame.commits.push(BlameCommit {
        sha: sha.to_owned(),
        uncommitted: sha.bytes().all(|b| b == b'0'),
        ..BlameCommit::default()
    });
    let ix = blame.commits.len() - 1;
    index.insert(sha.to_owned(), ix);
    Some(ix)
}

/// `%x1e%H%x00%B` records, by sha.
fn out_records(text: &str) -> HashMap<&str, &str> {
    text.split('\x1e')
        .filter_map(|r| {
            let (sha, body) = r.split_once('\0')?;
            Some((sha.trim(), body))
        })
        .collect()
}

/// A commit in a file's or folder's history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathCommit {
    pub commit: Commit,
    /// What it changed under the path (for a file: that file).
    pub changes: Vec<PathChange>,
}

impl PathCommit {
    /// For a file's history: the file as this commit left it.
    pub fn file(&self) -> Option<&PathChange> {
        self.changes.last()
    }
}

pub fn parse_path_log(text: &str) -> Vec<PathCommit> {
    text.split('\x1e')
        .filter_map(|r| {
            let mut f = r.split('\0');
            let commit = Commit {
                sha: f.next()?.trim().to_owned(),
                short: f.next()?.to_owned(),
                author: f.next()?.to_owned(),
                time: f.next()?.parse().unwrap_or(0),
                subject: f.next()?.to_owned(),
            };
            if commit.sha.is_empty() {
                return None;
            }
            let mut changes = Vec::new();
            let mut rest = f.map(|t| t.trim_start_matches('\n')).filter(|t| !t.is_empty());
            while let Some(status) = rest.next() {
                let letter = status.chars().next().unwrap_or('M');
                let first = rest.next();
                let change = if matches!(letter, 'R' | 'C') {
                    let (old, new) = (first, rest.next());
                    new.map(|new| PathChange {
                        status: letter,
                        path: new.to_owned(),
                        old_path: old.map(str::to_owned),
                    })
                } else {
                    first.map(|path| PathChange { status: letter, path: path.to_owned(), old_path: None })
                };
                changes.extend(change);
            }
            Some(PathCommit { commit, changes })
        })
        .collect()
}

/// What getting a path from an older commit changes on disk (paths
/// relative to the repository).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RevisionPlan {
    /// Files on disk that get that commit's content.
    pub overwrite: Vec<String>,
    /// Files in that commit that are not on disk now.
    pub create: Vec<String>,
    /// Files in git now that were not in that commit.
    pub remove: Vec<String>,
}

impl RevisionPlan {
    pub fn is_empty(&self) -> bool {
        self.overwrite.is_empty() && self.create.is_empty() && self.remove.is_empty()
    }

    pub fn files(&self) -> usize {
        self.overwrite.len() + self.create.len() + self.remove.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stash {
    /// `stash@{0}`.
    pub name: String,
    pub message: String,
    pub time: i64,
}

pub fn parse_stashes(text: &str) -> Vec<Stash> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\0').collect();
            (f.len() >= 3).then(|| Stash {
                name: f[0].to_owned(),
                message: f[1].to_owned(),
                time: f[2].parse().unwrap_or(0),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------
// Unified diffs and hunk patches
// ---------------------------------------------------------------------

/// One hunk of a file's diff, with its raw lines (each keeps its `+`, `-`,
/// ` ` or `\` prefix and any `\r`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub header: String,
    pub old_start: u32,
    pub old_len: u32,
    pub new_start: u32,
    pub new_len: u32,
    pub lines: Vec<String>,
}

impl Hunk {
    /// The hunk's last shown line, as (new side?, 1-based line): the hunk's
    /// buttons go just below it, so they never split a change.
    pub fn anchor(&self) -> (bool, u32) {
        let mut old = self.old_start;
        let mut new = self.new_start;
        let mut last = (true, self.new_start);
        for l in &self.lines {
            match l.as_bytes().first() {
                Some(b'+') => {
                    last = (true, new);
                    new += 1;
                }
                Some(b'-') => {
                    last = (false, old);
                    old += 1;
                }
                Some(b' ') => {
                    last = (true, new);
                    old += 1;
                    new += 1;
                }
                _ => {}
            }
        }
        last
    }
}

/// One file of a unified diff.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilePatch {
    /// `diff --git …`, `index …`, `---`, `+++` and similar lines.
    pub header: Vec<String>,
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub binary: bool,
    pub hunks: Vec<Hunk>,
}

impl FilePatch {
    /// A patch with only hunk `index`, for `git apply`.
    pub fn hunk_patch(&self, index: usize) -> Option<String> {
        let hunk = self.hunks.get(index)?;
        let mut out = String::new();
        for h in &self.header {
            out.push_str(h);
            out.push('\n');
        }
        out.push_str(&hunk.header);
        out.push('\n');
        for l in &hunk.lines {
            out.push_str(l);
            out.push('\n');
        }
        Some(out)
    }

    pub fn path(&self) -> &str {
        self.new_path
            .as_deref()
            .or(self.old_path.as_deref())
            .unwrap_or("")
    }

    pub fn line_count(&self) -> usize {
        self.hunks.iter().map(|h| h.lines.len()).sum()
    }
}

fn parse_range(s: &str) -> (u32, u32) {
    let s = &s[1..];
    match s.split_once(',') {
        Some((a, b)) => (a.parse().unwrap_or(0), b.parse().unwrap_or(0)),
        None => (s.parse().unwrap_or(0), 1),
    }
}

fn header_path(line: &str, prefix: &str) -> Option<String> {
    let p = line.strip_prefix(prefix)?.trim_end_matches('\r');
    let p = p.split('\t').next().unwrap_or(p);
    if p == "/dev/null" {
        return None;
    }
    Some(
        p.strip_prefix("a/")
            .or_else(|| p.strip_prefix("b/"))
            .unwrap_or(p)
            .to_owned(),
    )
}

/// Split a unified diff into files and hunks. Lines are split on `\n`
/// only, so `\r` stays part of a CRLF line.
pub fn parse_patch(text: &str) -> Vec<FilePatch> {
    let mut files: Vec<FilePatch> = Vec::new();
    let mut in_hunk = false;
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    for line in lines {
        if line.starts_with("diff --git ") || (files.is_empty() && line.starts_with("--- ")) {
            files.push(FilePatch::default());
            in_hunk = false;
            if line.starts_with("--- ") {
                // A bare patch without a `diff --git` line.
                if let Some(f) = files.last_mut() {
                    f.old_path = header_path(line, "--- ");
                    f.header.push(line.to_owned());
                }
                continue;
            }
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        if let Some(rest) = line.strip_prefix("@@ ") {
            let mut parts = rest.split(' ');
            let old = parts.next().map(parse_range).unwrap_or((0, 0));
            let new = parts.next().map(parse_range).unwrap_or((0, 0));
            file.hunks.push(Hunk {
                header: line.to_owned(),
                old_start: old.0,
                old_len: old.1,
                new_start: new.0,
                new_len: new.1,
                lines: Vec::new(),
            });
            in_hunk = true;
            continue;
        }
        if in_hunk {
            if matches!(line.as_bytes().first(), Some(b'+' | b'-' | b' ' | b'\\')) {
                if let Some(h) = file.hunks.last_mut() {
                    h.lines.push(line.to_owned());
                }
                continue;
            }
            if line.is_empty() {
                // An empty context line some tools emit without the space.
                if let Some(h) = file.hunks.last_mut() {
                    h.lines.push(" ".to_owned());
                }
                continue;
            }
            in_hunk = false;
        }
        if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            file.binary = true;
        }
        if line.starts_with("--- ") {
            file.old_path = header_path(line, "--- ");
        } else if line.starts_with("+++ ") {
            file.new_path = header_path(line, "+++ ");
        } else if let Some(rest) = line.strip_prefix("diff --git ") {
            // Fallback paths for binary or mode-only changes.
            if let Some((a, b)) = rest.split_once(" b/") {
                file.old_path = Some(a.trim_start_matches("a/").to_owned());
                file.new_path = Some(b.to_owned());
            }
        } else if line.starts_with("new file mode") {
            file.old_path = None;
        } else if line.starts_with("deleted file mode") {
            file.new_path = None;
        }
        file.header.push(line.to_owned());
    }
    files
}

/// Copy `path` into the Trash (the original stays), so a discard can be
/// undone from Finder.
pub fn copy_to_trash(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let dir = tempfile::Builder::new()
        .prefix("anveg-discard-")
        .tempdir()
        .context("could not make a temporary folder")?;
    let name = path.file_name().context("no file name")?;
    let copy = dir.path().join(name);
    if path.is_dir() {
        bail!("{} is a folder", path.display());
    }
    std::fs::copy(path, &copy).with_context(|| format!("could not copy {}", path.display()))?;
    trash::delete(&copy).context("could not move the copy to the Trash")?;
    Ok(())
}

/// Copy the files among `rels` (relative to `repo`) into one folder named
/// `name`, keeping their folders, and move it to the Trash, so a rollback
/// can be undone from Finder. Missing files and folders are skipped; with
/// nothing to copy, nothing goes to the Trash.
pub fn copy_files_to_trash(repo: &Path, rels: &[&str], name: &str) -> Result<()> {
    let temp = tempfile::Builder::new()
        .prefix("anveg-rollback-")
        .tempdir()
        .context("could not make a temporary folder")?;
    let top = temp.path().join(name);
    let mut copied = 0;
    for rel in rels {
        let src = repo.join(rel);
        if !src.is_file() {
            continue;
        }
        let dst = top.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("could not make {}", parent.display()))?;
        }
        std::fs::copy(&src, &dst).with_context(|| format!("could not copy {}", src.display()))?;
        copied += 1;
    }
    if copied > 0 {
        trash::delete(&top).context("could not move the copies to the Trash")?;
    }
    Ok(())
}

/// After `git pull --autostash`: whether putting the saved changes back
/// clashed with the update (git still exits 0; the files are conflicted
/// and the changes stay in the stash).
pub fn autostash_clashed(message: &str) -> bool {
    message.to_lowercase().contains("applying autostash resulted in conflicts")
}

/// The arguments of a network command (`git` excluded; `--progress` is
/// added when it runs).
pub fn network_args(op: &NetworkOp) -> Vec<String> {
    match op {
        NetworkOp::Fetch => vec!["fetch".into(), "--all".into(), "--prune".into()],
        NetworkOp::Pull { mode, autostash } => {
            let mut a = vec!["pull".to_owned()];
            a.push(
                match mode {
                    PullMode::FastForwardOnly => "--ff-only",
                    PullMode::Merge => "--no-rebase",
                    PullMode::Rebase => "--rebase",
                }
                .into(),
            );
            if *autostash {
                a.push("--autostash".into());
            }
            a
        }
        NetworkOp::Push { set_upstream } => match set_upstream {
            Some(remote) => vec![
                "push".into(),
                "--set-upstream".into(),
                remote.clone(),
                "HEAD".into(),
            ],
            None => vec!["push".into()],
        },
        NetworkOp::PushBranch { remote, branch, set_upstream } => {
            let mut a = vec!["push".to_owned()];
            if *set_upstream {
                a.push("--set-upstream".into());
            }
            a.extend([remote.clone(), branch.clone()]);
            a
        }
        NetworkOp::DeleteRemoteBranch { remote, branch } => {
            vec!["push".into(), remote.clone(), "--delete".into(), branch.clone()]
        }
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, script: &str) -> Result<()> {
        let out = process::run(
            &Cmd::new("sh")
                .args(["-c", script])
                .cwd(dir)
                .var("GIT_AUTHOR_NAME", "T")
                .var("GIT_AUTHOR_EMAIL", "t@example.com")
                .var("GIT_COMMITTER_NAME", "T")
                .var("GIT_COMMITTER_EMAIL", "t@example.com"),
        )?;
        out.check().map(drop)
    }

    fn repo() -> Result<(tempfile::TempDir, PathBuf)> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().canonicalize()?;
        sh(
            &dir,
            "git init -q -b main && git config user.name T && git config user.email t@example.com \
             && git config commit.gpgsign false",
        )?;
        Ok((tmp, dir))
    }

    #[test]
    fn branch_tracking_and_remote_names() -> Result<()> {
        assert_eq!(parse_track("[ahead 2, behind 1]"), (2, 1, false));
        assert_eq!(parse_track("[behind 3]"), (0, 3, false));
        assert_eq!(parse_track("[gone]"), (0, 0, true));
        assert_eq!(parse_track(""), (0, 0, false));
        let listed = "refs/heads/main\0main\0*\0origin/main\0abc\x00100\0init\0[ahead 1]\n\
                      refs/remotes/origin/HEAD\0origin\0 \0\0abc\x00100\0init\0\n\
                      refs/remotes/origin/main\0origin/main\0 \0\0abc\x00100\0init\0\n";
        let b = parse_branches(listed);
        assert_eq!(b.len(), 2);
        assert!(b[0].current && b[0].ahead == 1 && b[0].behind == 0);
        assert!(b[1].remote && b[1].name == "origin/main");
        let remotes = vec!["origin".to_owned(), "origin/mirror".to_owned()];
        assert_eq!(
            split_remote_branch("origin/mirror/fix/a", &remotes),
            Some(("origin/mirror".into(), "fix/a".into()))
        );
        assert_eq!(split_remote_branch("origin/fix", &remotes), Some(("origin".into(), "fix".into())));
        assert_eq!(split_remote_branch("upstream/fix", &remotes), None);
        assert_eq!(
            network_args(&NetworkOp::PushBranch { remote: "origin".into(), branch: "b".into(), set_upstream: true }),
            ["push", "--set-upstream", "origin", "b"]
        );
        assert_eq!(
            network_args(&NetworkOp::DeleteRemoteBranch { remote: "origin".into(), branch: "b".into() }),
            ["push", "origin", "--delete", "b"]
        );
        Ok(())
    }

    #[test]
    fn merging_and_rebasing_branches() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "printf 'a\\n' > f.txt && git add f.txt && git commit -qm init \
             && git branch side && git switch -q side && printf 'b\\n' > g.txt && git add g.txt \
             && git commit -qm side && git switch -q main && printf 'x\\n' > h.txt && git add h.txt \
             && git commit -qm main-work && printf 'dirty\\n' >> f.txt",
        )?;
        // Uncommitted changes survive a merge.
        assert_eq!(git.merge_branch(&dir, "side")?, Integrated::Done);
        assert_eq!(git.merge_branch(&dir, "side")?, Integrated::UpToDate);
        assert!(dir.join("g.txt").exists());
        assert_eq!(std::fs::read_to_string(dir.join("f.txt"))?, "a\ndirty\n");
        // A conflicting merge stops with the files conflicted.
        sh(
            &dir,
            "git checkout -q -- f.txt && git switch -q -c other HEAD~1 && printf 'theirs\\n' > f.txt \
             && git commit -qam theirs && git switch -q main && printf 'ours\\n' > f.txt && git commit -qam ours",
        )?;
        assert_eq!(git.merge_branch(&dir, "other")?, Integrated::Stopped);
        assert_eq!(git.unmerged_paths(&dir)?, ["f.txt"]);
        sh(&dir, "git merge --abort")?;
        // Rebasing onto a branch without conflicts.
        sh(&dir, "git switch -q -c topic HEAD~1 && printf 't\\n' > t.txt && git add t.txt && git commit -qm topic")?;
        assert_eq!(git.rebase_onto(&dir, "main")?, Integrated::Done);
        let log = git.read_ok(&dir, &["log", "--format=%s", "-2"])?;
        assert_eq!(log.lines().collect::<Vec<_>>(), ["topic", "ours"]);
        Ok(())
    }

    #[test]
    fn switching_takes_changes_along() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "printf 'a\\nb\\nc\\n' > f.txt && printf 'k\\n' > k.txt && git add . && git commit -qm init \
             && git branch other && git switch -q other \
             && printf 'a\\nb\\nC\\n' > f.txt && printf 'K\\n' > k.txt && git commit -qam other && git switch -q main",
        )?;
        // Git carries changes to files the other branch didn't touch.
        sh(&dir, "printf 'new\\n' > n.txt")?;
        assert_eq!(git.switch_keeping(&dir, "other")?, Switched::Done);
        sh(&dir, "git switch -q main")?;
        // A change to a file the other branch changed elsewhere: stashed,
        // switched and put back.
        sh(&dir, "printf 'A\\nb\\nc\\n' > f.txt")?;
        assert_eq!(git.switch_keeping(&dir, "other")?, Switched::Carried);
        assert_eq!(git.current_branch(&dir).as_deref(), Some("other"));
        assert_eq!(std::fs::read_to_string(dir.join("f.txt"))?, "A\nb\nC\n");
        assert!(git.read_ok(&dir, &["stash", "list"])?.is_empty());
        // A change to the same line: the file is left conflicted.
        sh(&dir, "git checkout -q -- f.txt && git switch -q main && printf 'mine\\n' > k.txt")?;
        assert_eq!(git.switch_keeping(&dir, "other")?, Switched::Clashed(vec!["k.txt".into()]));
        Ok(())
    }

    #[test]
    fn blobs_and_partial_staging() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "printf 'a\\nb\\nc\\n' > f.txt && git add f.txt && git commit -qm init \
             && printf 'A\\nb\\nC\\n' > f.txt",
        )?;
        assert_eq!(git.blob(&dir, "HEAD:f.txt")?.as_deref(), Some(&b"a\nb\nc\n"[..]));
        assert_eq!(git.blob(&dir, ":nope.txt")?, None);
        // Stage only the first change.
        git.set_index_content(&dir, "f.txt", b"A\nb\nc\n")?;
        assert_eq!(git.blob(&dir, ":f.txt")?.as_deref(), Some(&b"A\nb\nc\n"[..]));
        let staged = git.file_diff(&dir, "f.txt", DiffKind::Staged)?;
        assert!(staged.contains("-a\n+A\n") && !staged.contains("+C"));
        let unstaged = git.file_diff(&dir, "f.txt", DiffKind::Unstaged)?;
        assert!(unstaged.contains("-c\n+C\n") && !unstaged.contains("+A"));
        // The working file is untouched.
        assert_eq!(std::fs::read(dir.join("f.txt"))?, b"A\nb\nC\n");
        // A new file staged in part keeps a regular mode.
        std::fs::write(dir.join("n.txt"), "x\ny\n")?;
        git.set_index_content(&dir, "n.txt", b"x\n")?;
        let listed = git.read_ok(&dir, &["ls-files", "-s", "--", "n.txt"])?;
        assert!(listed.starts_with("100644 "), "{listed}");
        Ok(())
    }

    #[test]
    fn committing_checked_files_only() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(&dir, "printf a > a.txt; printf b > b.txt; git add . && git commit -qm base")?;
        // a: staged and kept out; b: changed and unchecked; c: new and
        // checked; d: staged and checked.
        sh(&dir, "printf A > a.txt; git add a.txt; printf B > b.txt; printf c > c.txt; printf d > d.txt; git add d.txt")?;
        git.commit_selected(&dir, "pick", false, true, &["b.txt".into()], &["a.txt".into()])?;
        let files = git.read_ok(&dir, &["show", "--name-only", "--format=", "HEAD"])?;
        let mut files: Vec<&str> = files.lines().collect();
        files.sort_unstable();
        assert_eq!(files, ["c.txt", "d.txt"]);
        let status = git.status(&dir)?;
        // a stays staged (as it was), b stays unstaged.
        assert_eq!(status.section(Section::Staged).map(|e| e.path.as_str()).collect::<Vec<_>>(), ["a.txt"]);
        assert_eq!(status.section(Section::Changes).map(|e| e.path.as_str()).collect::<Vec<_>>(), ["b.txt"]);
        assert_eq!(git.blob(&dir, ":a.txt")?.as_deref(), Some(&b"A"[..]));
        // No temporary index left behind.
        assert!(!git.git_dir(&dir)?.join("anveg-commit-index").exists());
        // Before the first commit, too.
        let (_t2, fresh) = repo()?;
        sh(&fresh, "printf x > x.txt; printf y > y.txt; git add .")?;
        git.commit_selected(&fresh, "first", false, false, &[], &["y.txt".into()])?;
        let files = git.read_ok(&fresh, &["show", "--name-only", "--format=", "HEAD"])?;
        assert_eq!(files.trim(), "x.txt");
        assert_eq!(git.blob(&fresh, ":y.txt")?.as_deref(), Some(&b"y"[..]));
        Ok(())
    }

    #[test]
    fn what_add_would_do() {
        let e = |path: &str, section, change| StatusEntry {
            path: path.into(),
            orig_path: None,
            section,
            change,
        };
        let status = Status {
            entries: vec![
                e("src/a.rs", Section::Changes, Change::Modified),
                e("src/new.rs", Section::Untracked, Change::Untracked),
                e("docs/x.md", Section::Staged, Change::Added),
                e("lib/m.rs", Section::Staged, Change::Modified),
                e("lib/m.rs", Section::Changes, Change::Modified),
                e("Inner/", Section::Untracked, Change::Untracked),
                e("c.txt", Section::Conflicts, Change::Conflicted),
            ],
            ..Status::default()
        };
        assert_eq!(status.addable("src/a.rs"), Addable::Changes);
        assert_eq!(status.addable("src/new.rs"), Addable::New);
        assert_eq!(status.addable("src"), Addable::New);
        assert_eq!(status.addable("docs/x.md"), Addable::Nothing);
        assert_eq!(status.addable("docs"), Addable::Nothing);
        assert_eq!(status.addable("lib"), Addable::Changes);
        assert_eq!(status.addable("README.md"), Addable::Nothing);
        assert_eq!(status.addable("Inner"), Addable::New);
        assert_eq!(status.addable("c.txt"), Addable::Nothing);
        // "sr" is not a folder of "src/…".
        assert_eq!(status.addable("sr"), Addable::Nothing);
        assert_eq!(status.addable("."), Addable::New);
        assert_eq!(status.folder_change("src"), Some(Change::Modified));
        assert_eq!(status.folder_change("docs"), Some(Change::Added));
        assert_eq!(status.folder_change("Inner"), Some(Change::Untracked));
        assert_eq!(status.folder_change("."), Some(Change::Conflicted));
        assert_eq!(status.folder_change("none"), None);
    }

    #[test]
    fn adding_new_and_ignored_files() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "printf 'build/\\n*.log\\n' > .gitignore && git add .gitignore && git commit -qm init \
             && mkdir -p build src && echo x > build/out.bin && echo y > debug.log \
             && echo z > src/new.rs && echo w > src/other.rs",
        )?;
        // New files are untracked; ignored ones aren't listed there.
        let status = git.status(&dir)?;
        let untracked: Vec<&str> = status.section(Section::Untracked).map(|e| e.path.as_str()).collect();
        assert_eq!(untracked, ["src/new.rs", "src/other.rs"]);
        // The ignored ones, folders collapsed.
        let (ignored, total) = git.ignored(&dir, 10)?;
        assert_eq!((ignored.clone(), total), (vec!["build/".to_owned(), "debug.log".to_owned()], 2));
        assert_eq!(git.ignored(&dir, 1)?, (vec!["build/".to_owned()], 2));
        // Which rule ignores a path.
        assert_eq!(git.ignore_rule(&dir, "debug.log")?.as_deref(), Some("“*.log” (line 2 of .gitignore)"));
        assert_eq!(git.ignore_rule(&dir, "src/new.rs")?, None);
        // Adding a folder stages its new files; again, nothing is left.
        assert_eq!(git.add_counted(&dir, &["src"])?, 2);
        assert_eq!(git.add_counted(&dir, &["src"])?, 0);
        // An ignored file is added only by force.
        // (git add refuses an ignored path outright.)
        assert!(git.add_counted(&dir, &["build"]).is_err());
        git.stage_force(&dir, &["debug.log"])?;
        let staged: Vec<String> = git.status(&dir)?.section(Section::Staged).map(|e| e.path.clone()).collect();
        assert_eq!(staged, ["debug.log", "src/new.rs", "src/other.rs"]);
        Ok(())
    }

    #[test]
    fn inner_repositories() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "echo a > a.txt && git add a.txt && git commit -qm init \
             && mkdir -p Plain Inner Done && echo x > Plain/f.swift \
             && (cd Inner && git init -q && echo y > f.swift) \
             && (cd Done && git init -q && echo z > g.swift && git add g.swift && git commit -qm d)",
        )?;
        let status = git.status(&dir)?;
        assert_eq!(status.inner_repos().collect::<Vec<_>>(), ["Done", "Inner"]);
        let found = git.find_repos_with_inner(std::slice::from_ref(&dir));
        assert_eq!(found, [dir.clone(), dir.join("Done"), dir.join("Inner")]);
        // Stage All leaves inner repositories out (no error, no link).
        git.stage_all(&dir)?;
        let staged: Vec<String> = git.status(&dir)?.section(Section::Staged).map(|e| e.path.clone()).collect();
        assert_eq!(staged, ["Plain/f.swift"]);
        // A link recorded anyway (plain git add) is still found...
        sh(&dir, "git add Done 2>/dev/null")?;
        assert_eq!(git.gitlinks(&dir), ["Done"]);
        assert!(git.inner_repos(&dir).contains(&dir.join("Done")));
        // ...and absorbing turns both into ordinary folders.
        let rm = |p: &Path| std::fs::remove_dir_all(p).map_err(anyhow::Error::from);
        git.absorb_inner_repo(&dir, "Done/", rm)?;
        git.absorb_inner_repo(&dir, "Inner", rm)?;
        assert!(git.gitlinks(&dir).is_empty() && git.inner_repos(&dir).is_empty());
        let untracked: Vec<String> = git.status(&dir)?.section(Section::Untracked).map(|e| e.path.clone()).collect();
        assert_eq!(untracked, ["Done/g.swift", "Inner/f.swift"]);
        assert!(git.absorb_inner_repo(&dir, "Plain", rm).is_err());
        Ok(())
    }

    #[test]
    fn clones_and_cancels() -> Result<()> {
        let (_t, src) = repo()?;
        sh(&src, "echo x > a && git add a && git commit -qm one")?;
        let tmp = tempfile::tempdir()?;
        let dest = tmp.path().join("copy");
        let git = Git::default();
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let l2 = lines.clone();
        let progress: process::Progress = std::sync::Arc::new(move |line: &str| {
            if let Ok(mut v) = l2.lock() {
                v.push(line.to_owned());
            }
        });
        git.clone_repo(&src.to_string_lossy(), &dest, &CancelToken::new(), Some(progress))?;
        assert!(dest.join("a").is_file());
        assert_eq!(git.current_branch(&dest).as_deref(), Some("main"));
        // A cancelled clone stops with a cancellation error.
        let cancel = CancelToken::new();
        cancel.cancel();
        let e = git.clone_repo(&src.to_string_lossy(), &tmp.path().join("c2"), &cancel, None);
        assert!(e.is_err_and(|e| process::is_cancelled(&e)));
        // The askpass settings reach git's environment, not its arguments.
        let with = git.clone().with_askpass(Some(Askpass {
            script: PathBuf::from("/x/askpass"),
            token: crate::github_api::Secret::new("sekret"),
        }));
        let cmd = with.cmd(&src);
        assert!(!cmd.display().contains("sekret"));
        assert!(cmd.extra_env.iter().any(|(k, v)| k == "ANVEG_GIT_TOKEN" && v == "sekret"));
        assert!(format!("{with:?}").contains("Secret(…)") && !format!("{with:?}").contains("sekret"));
        Ok(())
    }

    #[test]
    fn status_knows_what_is_ignored() -> Result<()> {
        let raw = b"# branch.head main\0? src/new.rs\0! target/\0! pkg/node_modules/\0! debug.log\0";
        let s = parse_status(raw);
        assert_eq!(s.entries.len(), 1);
        for path in ["target", "target/debug/a.o", "pkg/node_modules/x/i.js", "debug.log"] {
            assert!(s.ignored.covers(Path::new(path)), "{path}");
        }
        for path in ["", "src/new.rs", "targets/a", "node_modules/x", "pkg", "src/debug.log"] {
            assert!(!s.ignored.covers(Path::new(path)), "{path}");
        }
        Ok(())
    }

    #[test]
    fn status_sections() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "printf 'a\\n' > a.txt && printf 'b\\n' > b.txt && git add . && git commit -qm init \
             && printf 'a2\\n' > a.txt && git add a.txt && printf 'a3\\n' > a.txt \
             && rm b.txt && printf 'n\\n' > 'new file.txt' && git mv a.txt c.txt 2>/dev/null; true",
        )?;
        let s = git.status(&dir)?;
        assert_eq!(s.branch.head.as_deref(), Some("main"));
        assert!(s.has_staged());
        assert!(
            s.section(Section::Untracked)
                .any(|e| e.path == "new file.txt")
        );
        assert!(
            s.section(Section::Changes)
                .any(|e| e.path == "b.txt" && e.change == Change::Deleted)
        );
        let renamed = s.section(Section::Staged).find(|e| e.change == Change::Renamed);
        if let Some(r) = renamed {
            assert_eq!(r.path, "c.txt");
            assert_eq!(r.orig_path.as_deref(), Some("a.txt"));
        }
        Ok(())
    }

    #[test]
    fn parse_v2_records() {
        let raw = b"# branch.oid abc\0# branch.head feat\0# branch.upstream origin/feat\0# branch.ab +2 -1\0\
1 .M N... 100644 100644 100644 h1 h2 src/a b.rs\0\
2 R. N... 100644 100644 100644 h1 h2 R100 new.rs\0old.rs\0\
u UU N... 100644 100644 100644 100644 h1 h2 h3 conflict.rs\0\
? untracked.txt\0";
        let s = parse_status(raw);
        assert_eq!(s.branch.ahead, 2);
        assert_eq!(s.branch.behind, 1);
        assert_eq!(s.branch.upstream.as_deref(), Some("origin/feat"));
        assert_eq!(s.entries.len(), 4);
        assert_eq!(s.entries[0].path, "src/a b.rs");
        assert_eq!(s.entries[0].section, Section::Changes);
        assert_eq!(s.entries[1].orig_path.as_deref(), Some("old.rs"));
        assert_eq!(s.entries[2].section, Section::Conflicts);
        assert_eq!(s.entries[3].change, Change::Untracked);
        assert_eq!(s.file_change("conflict.rs"), Some(Change::Conflicted));
    }

    #[test]
    fn a_files_history_follows_renames() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "mkdir d && echo a > d/a.txt && echo o > other.txt && git add . && git commit -qm first \
             && echo b >> d/a.txt && git commit -qam second && echo o2 >> other.txt && git commit -qam unrelated \
             && git mv d/a.txt d/b.txt && git commit -qm rename \
             && echo c >> d/b.txt && echo x > d/new.txt && git add . && git commit -qm fourth",
        )?;
        let log = git.path_log(&dir, "d/b.txt", true, 100)?;
        let subjects: Vec<&str> = log.iter().map(|c| c.commit.subject.as_str()).collect();
        assert_eq!(subjects, ["fourth", "rename", "second", "first"]);
        let renamed = log[1].file().context("the rename commit lists the file")?;
        assert_eq!((renamed.status, renamed.path.as_str()), ('R', "d/b.txt"));
        assert_eq!(renamed.old_path.as_deref(), Some("d/a.txt"));
        assert_eq!(log[3].file().map(|c| c.path.as_str()), Some("d/a.txt"));
        // A folder: every commit under it, with what each changed there.
        let log = git.path_log(&dir, "d", false, 100)?;
        let subjects: Vec<&str> = log.iter().map(|c| c.commit.subject.as_str()).collect();
        assert_eq!(subjects, ["fourth", "rename", "second", "first"]);
        assert_eq!(log[0].changes.len(), 2);
        assert_eq!(git.path_log(&dir, ".", false, 100)?.len(), 5);
        // One commit's diff, limited to the file under both its names.
        let diff = git.commit_diff_paths(&dir, &log[0].commit.sha, &["d/b.txt".into()])?;
        assert!(diff.contains("+c") && !diff.contains("new.txt"));
        Ok(())
    }

    #[test]
    fn blame_reads_the_editors_text() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "printf 'one\\ntwo\\n' > a.txt && git add . && git commit -qm first \
             && printf 'one\\ntwo\\nthree\\n' > a.txt && git commit -qam 'second' -m 'More words.'",
        )?;
        let blame = git.blame(&dir, "a.txt", b"one\nchanged\nthree\nnew\n")?;
        assert_eq!(blame.lines.len(), 4);
        let summaries: Vec<&str> = (0..4)
            .map(|l| blame.line(l).map_or("", |c| if c.uncommitted { "-" } else { c.summary.as_str() }))
            .collect();
        assert_eq!(summaries, ["first", "-", "second", "-"]);
        let second = blame.line(2).context("line 3")?;
        assert_eq!(second.author, "T");
        assert!(second.time > 0);
        assert_eq!(second.message, "second\n\nMore words.");
        assert_eq!(second.short().len(), 7);
        // A file git doesn't track has no blame.
        std::fs::write(dir.join("new.txt"), "x\n")?;
        assert!(git.blame(&dir, "new.txt", b"x\n").is_err());
        Ok(())
    }

    #[test]
    fn getting_a_revision_changes_files_but_not_git() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "mkdir d && echo a > d/a.txt && echo k > d/keep.txt && git add . && git commit -qm first \
             && echo b >> d/a.txt && git mv d/keep.txt d/moved.txt && echo n > d/new.txt && git add . && git commit -qm second \
             && echo staged >> d/a.txt && git add d/a.txt && echo u > d/untracked.txt",
        )?;
        let first = git.read_ok(&dir, &["rev-list", "--max-parents=0", "HEAD"])?.trim().to_owned();
        let index_before = git.read_ok(&dir, &["diff", "--cached", "--name-status"])?;
        let plan = git.revision_plan(&dir, &first, "d", None)?;
        assert_eq!(plan.overwrite, ["d/a.txt"]);
        assert_eq!(plan.create, ["d/keep.txt"]);
        assert_eq!(plan.remove, ["d/moved.txt", "d/new.txt"]);
        let done = git.get_revision(&dir, &first, "d", None, false)?;
        assert_eq!(done, plan);
        assert_eq!(std::fs::read_to_string(dir.join("d/a.txt"))?, "a\n");
        assert!(dir.join("d/keep.txt").exists());
        assert!(!dir.join("d/new.txt").exists() && !dir.join("d/moved.txt").exists());
        // Files not in git stay; the index is as it was.
        assert!(dir.join("d/untracked.txt").exists());
        assert_eq!(git.read_ok(&dir, &["diff", "--cached", "--name-status"])?, index_before);
        assert_eq!(git.read_ok(&dir, &["log", "--format=%s", "-1"])?.trim(), "second");
        // Getting it again changes nothing.
        assert!(git.revision_plan(&dir, &first, "d", None)?.is_empty());
        Ok(())
    }

    #[test]
    fn getting_a_file_from_before_a_rename_writes_the_current_name() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "echo old > a.txt && git add . && git commit -qm first \
             && git mv a.txt b.txt && echo new > b.txt && git commit -qam second",
        )?;
        let first = git.read_ok(&dir, &["rev-list", "--max-parents=0", "HEAD"])?.trim().to_owned();
        let plan = git.get_revision(&dir, &first, "b.txt", Some("a.txt"), false)?;
        assert_eq!(plan.overwrite, ["b.txt"]);
        assert_eq!(std::fs::read_to_string(dir.join("b.txt"))?, "old\n");
        assert!(!dir.join("a.txt").exists());
        assert!(git.revision_plan(&dir, &first, "b.txt", Some("a.txt"))?.is_empty());
        Ok(())
    }

    #[test]
    fn rollback_puts_back_the_last_commit_and_keeps_new_files() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(
            &dir,
            "echo a > a.txt && mkdir d && echo b > d/b.txt && echo w > 'w*.txt' && echo k > keep.txt && \
             git add . && git commit -qm init && \
             echo staged >> a.txt && git add a.txt && echo unstaged >> a.txt && \
             git mv d/b.txt d/c.txt && rm 'w*.txt' && \
             echo n > new.txt && git add new.txt && echo u > untracked.txt && \
             echo k2 >> keep.txt",
        )?;
        let status = git.status(&dir)?;
        // A folder: only what is under it, with the rename's old name.
        assert_eq!(status.rollback_paths("d"), vec!["d/b.txt".to_owned(), "d/c.txt".to_owned()]);
        let one = git.rollback(&dir, &["keep.txt".to_owned()], false)?;
        assert_eq!(one, RolledBack { restored: 1, unstaged: 0 });
        assert_eq!(std::fs::read_to_string(dir.join("keep.txt"))?, "k\n");

        let status = git.status(&dir)?;
        let all = status.rollback_paths(".");
        assert!(!all.iter().any(|p| p == "untracked.txt"));
        let done = git.rollback(&dir, &all, false)?;
        // a.txt, d/b.txt, w*.txt back; d/c.txt and new.txt unstaged.
        assert_eq!(done, RolledBack { restored: 3, unstaged: 2 });
        assert_eq!(std::fs::read_to_string(dir.join("a.txt"))?, "a\n");
        assert_eq!(std::fs::read_to_string(dir.join("w*.txt"))?, "w\n");
        assert!(dir.join("d/b.txt").is_file());
        // New files stay on disk, outside git; untracked ones are untouched.
        let after = git.status(&dir)?;
        let mut left: Vec<(&str, Section)> = after.entries.iter().map(|e| (e.path.as_str(), e.section)).collect();
        left.sort_by(|a, b| a.0.cmp(b.0));
        assert_eq!(
            left,
            vec![
                ("d/c.txt", Section::Untracked),
                ("new.txt", Section::Untracked),
                ("untracked.txt", Section::Untracked),
            ]
        );
        Ok(())
    }

    #[test]
    fn rollback_before_the_first_commit_unstages() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(&dir, "echo a > 'a b.txt' && git add .")?;
        let all = git.status(&dir)?.rollback_paths(".");
        assert_eq!(git.rollback(&dir, &all, false)?, RolledBack { restored: 0, unstaged: 1 });
        assert!(dir.join("a b.txt").is_file());
        assert!(git.status(&dir)?.entries.iter().all(|e| e.section == Section::Untracked));
        Ok(())
    }

    #[test]
    fn hunk_staging_with_crlf_and_no_trailing_newline() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        // CRLF file and a file without a final newline, 30 lines each so the
        // edits land in separate hunks.
        sh(
            &dir,
            "git config core.autocrlf false && \
             for i in $(seq 1 30); do printf 'line %s\\r\\n' $i; done > crlf.txt && \
             for i in $(seq 1 29); do printf 'n %s\\n' $i; done > nonl.txt && printf 'n 30' >> nonl.txt && \
             git add . && git commit -qm init && \
             sed -i 's/^line 2\\r$/line TWO\\r/; s/^line 28\\r$/line 28b\\r/' crlf.txt && \
             sed -i 's/^n 3$/n three/' nonl.txt && printf '\\nn 31' >> nonl.txt",
        )?;
        for path in ["crlf.txt", "nonl.txt"] {
            let diff = git.file_diff(&dir, path, DiffKind::Unstaged)?;
            let files = parse_patch(&diff);
            assert_eq!(files.len(), 1, "{path}");
            assert_eq!(files[0].hunks.len(), 2, "{path}: {diff}");
            // Stage only the second hunk.
            let patch = files[0].hunk_patch(1).unwrap_or_default();
            git.apply(&dir, &patch, true, false)?;
            let staged = parse_patch(&git.file_diff(&dir, path, DiffKind::Staged)?);
            assert_eq!(staged[0].hunks.len(), 1, "{path}");
            let unstaged = parse_patch(&git.file_diff(&dir, path, DiffKind::Unstaged)?);
            assert_eq!(unstaged[0].hunks.len(), 1, "{path}");
            // Unstage it again.
            let patch = staged[0].hunk_patch(0).unwrap_or_default();
            git.apply(&dir, &patch, true, true)?;
            assert!(git.file_diff(&dir, path, DiffKind::Staged)?.is_empty());
        }
        // CR bytes survive in the parsed lines.
        let diff = git.file_diff(&dir, "crlf.txt", DiffKind::Unstaged)?;
        assert!(parse_patch(&diff)[0].hunks[0].lines.iter().any(|l| l.ends_with('\r')));
        // Discarding a hunk in the working tree.
        let files = parse_patch(&diff);
        let patch = files[0].hunk_patch(0).unwrap_or_default();
        git.apply(&dir, &patch, false, true)?;
        let left = std::fs::read_to_string(dir.join("crlf.txt"))?;
        assert!(left.contains("line 2\r\n"));
        assert!(left.contains("line 28b\r\n"));
        Ok(())
    }

    #[test]
    fn untracked_diff_commit_branches_log_stash() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        std::fs::write(dir.join("n.txt"), "hello\n")?;
        let d = git.file_diff(&dir, "n.txt", DiffKind::Untracked)?;
        assert!(d.contains("+hello"));
        let f = parse_patch(&d);
        assert_eq!(f[0].new_path.as_deref(), Some("n.txt"));
        assert_eq!(f[0].old_path, None);

        assert!(git.log(&dir, 10)?.is_empty());
        git.stage_all(&dir)?;
        git.unstage(&dir, &["n.txt"])?; // no HEAD yet
        assert!(!git.status(&dir)?.has_staged());
        git.stage(&dir, &["n.txt"])?;
        git.commit(&dir, "first\n\nbody", false)?;
        assert_eq!(git.last_commit_message(&dir)?, "first\n\nbody");
        git.commit(&dir, "first (amended)", true)?;
        let log = git.log(&dir, 10)?;
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].subject, "first (amended)");
        assert!(git.commit_diff(&dir, &log[0].sha)?.contains("+hello"));

        git.create_branch(&dir, "feature", None)?;
        std::fs::write(dir.join("f.txt"), "f\n")?;
        git.stage_all(&dir)?;
        git.commit(&dir, "on feature", false)?;
        let branches = git.branches(&dir)?;
        assert!(branches.iter().any(|b| b.name == "feature" && b.current));
        let main = branches
            .iter()
            .find(|b| b.name == "main")
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("no main"))?;
        git.switch(&dir, &main)?;
        let err = git.delete_branch(&dir, "feature", false).err();
        assert!(err.is_some_and(|e| e.downcast_ref::<DeleteError>().is_some()));
        git.rename_branch(&dir, "feature", "feature2")?;
        git.delete_branch(&dir, "feature2", true)?;
        assert!(!git.branches(&dir)?.iter().any(|b| b.name.starts_with("feature")));
        assert!(git.check_branch_name(&dir, "ok-name"));
        assert!(!git.check_branch_name(&dir, "bad..name"));

        std::fs::write(dir.join("n.txt"), "changed\n")?;
        git.stash_push(&dir, Some("wip"))?;
        let stashes = git.stashes(&dir)?;
        assert_eq!(stashes.len(), 1);
        assert!(stashes[0].message.contains("wip"));
        git.stash_op(&dir, StashOp::Pop, &stashes[0].name)?;
        assert_eq!(std::fs::read_to_string(dir.join("n.txt"))?, "changed\n");
        git.restore_worktree(&dir, &["n.txt"])?;
        assert_eq!(std::fs::read_to_string(dir.join("n.txt"))?, "hello\n");
        Ok(())
    }

    #[test]
    fn find_repos_and_worktrees() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(&dir, "mkdir sub && touch x && git add . && git commit -qm i --allow-empty")?;
        assert_eq!(git.find_repo(&dir.join("sub")), Some(dir.clone()));
        assert_eq!(git.find_repos(&[dir.clone(), dir.join("sub")]), vec![dir.clone()]);
        let outside = tempfile::tempdir()?;
        assert_eq!(git.find_repo(outside.path()), None);
        assert!(git.git_dir(&dir)?.ends_with(".git"));
        let wt = git.worktrees(&dir)?;
        assert_eq!(wt[0].branch.as_deref(), Some("main"));
        Ok(())
    }

    #[test]
    fn a_removed_worktree_is_no_repository() -> Result<()> {
        let (_t, dir) = repo()?;
        let git = Git::default();
        sh(&dir, "git commit -qm i --allow-empty")?;
        sh(&dir, "for n in a b c; do git worktree add -q -b $n .claude/worktrees/$n; done")?;
        let at = |n: &str| dir.join(".claude/worktrees").join(n);
        let all = vec![dir.clone(), at("a"), at("b"), at("c")];
        assert_eq!(git.find_repos_with_inner(std::slice::from_ref(&dir)), all);
        assert!(all.iter().all(|r| is_repo_root(r)));

        // Removed; its folder left behind without a repository; and the
        // `.git` file gone, where git would answer for the outer one.
        sh(&dir, "git worktree remove .claude/worktrees/a")?;
        sh(&dir, "rm -r .git/worktrees/b && touch .claude/worktrees/b/left")?;
        sh(&dir, "rm .claude/worktrees/c/.git && touch .claude/worktrees/c/left")?;
        assert!(is_repo_root(&dir));
        assert!(!is_repo_root(&at("a")));
        assert!(!is_repo_root(&at("b")));
        assert!(!is_repo_root(&at("c")));
        assert_eq!(git.find_repos_with_inner(std::slice::from_ref(&dir)), vec![dir.clone()]);

        // A relative link, as submodules have.
        sh(&dir, "mkdir -p sub .git/modules/sub && echo 'gitdir: ../.git/modules/sub' > sub/.git")?;
        assert!(is_repo_root(&dir.join("sub")));
        Ok(())
    }

    #[test]
    fn pull_arguments_and_autostash_clash() {
        let pull = |mode, autostash| network_args(&NetworkOp::Pull { mode, autostash });
        assert_eq!(pull(PullMode::FastForwardOnly, false), ["pull", "--ff-only"]);
        assert_eq!(pull(PullMode::Rebase, true), ["pull", "--rebase", "--autostash"]);
        assert!(autostash_clashed(
            "Fast-forward\nApplying autostash resulted in conflicts.\nYour changes are safe in the stash."
        ));
        assert!(!autostash_clashed("Created autostash: 3fdc294\nApplied autostash."));
    }

    #[test]
    fn operations_in_progress() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = dir.path();
        let git = Git::new(PathBuf::from("git"), None);
        // Plain git, for the setup (a merge that stops returns an error).
        let run = |args: &[&str]| -> anyhow::Result<()> {
            std::process::Command::new("git")
                .args(args)
                .current_dir(repo)
                .output()?;
            Ok(())
        };
        run(&["init", "-q", "-b", "main"])?;
        run(&["config", "user.email", "t@t"])?;
        run(&["config", "user.name", "T"])?;
        std::fs::write(repo.join("f"), "a\n")?;
        run(&["add", "f"])?;
        run(&["commit", "-qm", "one"])?;
        run(&["checkout", "-qb", "feature"])?;
        std::fs::write(repo.join("f"), "feature\n")?;
        run(&["commit", "-qam", "feature"])?;
        run(&["checkout", "-q", "main"])?;
        std::fs::write(repo.join("f"), "main\n")?;
        run(&["commit", "-qam", "main"])?;
        assert_eq!(git.in_progress(repo), None);
        // A merge that stops on a conflict.
        run(&["merge", "feature"])?;
        let p = git.in_progress(repo).ok_or_else(|| anyhow::anyhow!("no merge"))?;
        assert_eq!((p.op, p.what.as_deref()), (ConflictOp::Merge, Some("feature")));
        assert!(git.continue_op(repo, ConflictOp::Merge).is_err());
        git.abort(repo, ConflictOp::Merge)?;
        assert_eq!(git.in_progress(repo), None);
        assert_eq!(std::fs::read_to_string(repo.join("f"))?, "main\n");
        // The same merge, resolved and continued: a merge commit.
        run(&["merge", "feature"])?;
        std::fs::write(repo.join("f"), "both\n")?;
        git.resolve(repo, "f")?;
        assert_eq!(git.continue_op(repo, ConflictOp::Merge)?, Step::Done);
        assert_eq!(git.in_progress(repo), None);
        let parents = git.read_lines(repo, &["rev-list", "--parents", "-n1", "HEAD"])?;
        assert_eq!(parents.first().map(|l| l.split(' ').count()), Some(3));
        // A rebase that stops at its first step.
        run(&["checkout", "-qb", "topic", "HEAD~1"])?;
        std::fs::write(repo.join("f"), "topic\n")?;
        run(&["commit", "-qam", "topic"])?;
        run(&["rebase", "feature"])?;
        let p = git.in_progress(repo).ok_or_else(|| anyhow::anyhow!("no rebase"))?;
        assert_eq!(p.op, ConflictOp::Rebase);
        assert_eq!(p.what.as_deref(), Some("topic"));
        // Two commits to replay: "main" and "topic".
        assert_eq!(p.step, Some((1, 2)));
        // Skip moves on (it may stop again at the next one); abort ends it.
        // Skip: the next commit conflicts too, so it stops at step 2.
        assert_eq!(git.skip_rebase_step(repo)?, Step::Stopped);
        let p = git.in_progress(repo).ok_or_else(|| anyhow::anyhow!("no rebase"))?;
        assert_eq!(p.step, Some((2, 2)));
        git.abort(repo, ConflictOp::Rebase)?;
        assert_eq!(git.in_progress(repo), None);
        assert_eq!(git.current_branch(repo).as_deref(), Some("topic"));
        Ok(())
    }

    #[test]
    fn merged_names() {
        assert_eq!(merged_name("Merge branch 'feature'"), "feature");
        assert_eq!(merged_name("Merge remote-tracking branch 'origin/main' into dev"), "origin/main");
        assert_eq!(merged_name("Merge commit 'abc123'"), "abc123");
        assert_eq!(merged_name("Squashed stuff"), "Squashed stuff");
    }

    #[test]
    fn which_conflict_operation() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let d = dir.path();
        assert_eq!(ConflictOp::of_git_dir(d), ConflictOp::Stash);
        assert_eq!(ConflictOp::Stash.yours_stage(), 3);
        std::fs::write(d.join("MERGE_HEAD"), "x")?;
        assert_eq!(ConflictOp::of_git_dir(d), ConflictOp::Merge);
        assert_eq!(ConflictOp::Merge.yours_stage(), 2);
        std::fs::create_dir(d.join("rebase-merge"))?;
        assert_eq!(ConflictOp::of_git_dir(d), ConflictOp::Rebase);
        assert_eq!(ConflictOp::Rebase.yours_stage(), 3);
        Ok(())
    }

    #[test]
    fn auth_messages() {
        assert!(is_auth_failure(
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
        ));
        assert!(!is_auth_failure("fatal: not a git repository"));
    }

    #[test]
    fn hunk_anchor() {
        let h = Hunk {
            header: "@@ -10,4 +10,4 @@".into(),
            old_start: 10,
            old_len: 4,
            new_start: 10,
            new_len: 4,
            lines: vec![" a".into(), " b".into(), "-c".into(), "+C".into()],
        };
        assert_eq!(h.anchor(), (true, 12));
        let deletion_at_end = Hunk {
            lines: vec![" a".into(), "-b".into()],
            ..h
        };
        assert_eq!(deletion_at_end.anchor(), (false, 11));
    }
}
