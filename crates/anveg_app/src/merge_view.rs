//! The three-pane merge of one conflicted file: your version on the left,
//! the result in the middle (editable), their version on the right, as in
//! IntelliJ IDEA's merge window.
//!
//! The result starts as the common ancestor with every change that only
//! one side made already applied (as `git merge` does); the places where
//! both sides changed the same lines are conflicts, shown in red, holding
//! the ancestor's lines until you choose. Per change, the strips between
//! the panes hold **»** / **«** (take this side's lines into the result;
//! on a conflict already taken from the other side, add them below) and
//! **×** (leave this side's change out). The middle is an ordinary editor
//! for anything else.
//!
//! **Apply** writes the result to the file and marks it resolved
//! (`git add`); after changes put back from a stash it is left as an
//! ordinary unstaged change instead. **Use Yours** / **Use Theirs** take
//! one whole version. Which version is "yours" follows what is in
//! progress: in a rebase, git's "theirs" is your commit
//! ([`ConflictOp`]).
//!
//! Binary files, and files deleted on one side, get a choice between the
//! two versions instead.

use std::cell::Cell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use anveg_core::config::DocKey;
use anveg_core::git::ConflictOp;
use anveg_core::merge3::{self, Chunk, Kind};
use anveg_core::side_diff::{self, Hunk};
use gpui_cn::prelude::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::Rope;
use gpui_kit::component::input::{Editor, EditorState, InputEvent as EditorEvent, RopeExt as _};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, PathBuilder, Pixels, Render,
    SharedString, Styled as _, Subscription, Window, canvas, div, hsla, point, px,
};

use crate::model::model;
use crate::rope_change::{self, same_text};
use crate::task_list::TaskList;
use crate::ui::Colors;
use crate::workspace::{ButtonStyle, Prompt, WorkspaceEvent};

/// Files bigger than this get the two-version choice only.
const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Each strip between two panes.
const GUTTER: f32 = 52.0;

/// A band across a strip: lines on its left pane, lines on its right
/// pane, colour.
type Link = (Range<usize>, Range<usize>, Hsla);

/// Where a pane's lines are on screen, from the last frame.
#[derive(Clone, Copy, Default, PartialEq)]
struct Geometry {
    y: f32,
    row: usize,
    line_height: f32,
    ready: bool,
}

impl Geometry {
    fn line_y(&self, line: usize) -> f32 {
        self.y + (line as f32 - self.row as f32) * self.line_height
    }
}

/// What has been done with one change, per side (0 yours, 1 theirs).
#[derive(Clone, Copy, Default)]
struct Choice {
    applied: [bool; 2],
    ignored: [bool; 2],
}

impl Choice {
    fn resolved(self) -> bool {
        self.applied[0] || self.applied[1] || (self.ignored[0] && self.ignored[1])
    }

    /// Whether side `s` still offers its buttons.
    fn open(self, s: usize) -> bool {
        !self.applied[s] && !self.ignored[s]
    }
}

/// A file the three panes can't show: binary, too large, or deleted on one
/// side. Each side's bytes (`None`: deleted there).
struct Whole {
    why: String,
    yours: Option<Vec<u8>>,
    theirs: Option<Vec<u8>>,
}

enum Loaded {
    Text {
        yours: String,
        theirs: String,
        /// The file has CRLF line endings.
        crlf: bool,
        chunks: Vec<Chunk>,
        /// The first result, and each chunk's lines in it.
        result: String,
        ranges: Vec<Range<usize>>,
    },
    Whole(Whole),
}

/// Text from bytes, with CRLF turned into LF (and whether it had CRLF);
/// `None` for binary, non-UTF-8 or very large files.
fn decode(bytes: &[u8]) -> Option<(String, bool)> {
    if bytes.len() > MAX_BYTES || bytes.iter().take(8000).any(|&b| b == 0) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    Some(if text.contains("\r\n") {
        (text.replace("\r\n", "\n"), true)
    } else {
        (text.to_owned(), false)
    })
}

pub struct MergeView {
    pub repo: PathBuf,
    pub path: String,
    op: ConflictOp,
    /// The three texts (LF line endings). They share their memory with the
    /// editors'.
    yours: Rope,
    theirs: Rope,
    result: Rope,
    /// The result is saved with CRLF line endings.
    crlf: bool,
    chunks: Rc<Vec<Chunk>>,
    /// Each chunk's lines in the result (follows edits).
    ranges: Rc<Vec<Range<usize>>>,
    choices: Vec<Choice>,
    whole: Option<Whole>,
    states: Option<[Entity<EditorState>; 3]>,
    geoms: [Rc<Cell<Geometry>>; 3],
    gutters: [Rc<Cell<Option<Bounds<Pixels>>>>; 2],
    last_scroll: Cell<[f32; 3]>,
    /// The result was changed here (by a button or by typing).
    touched: bool,
    current: usize,
    error: Option<SharedString>,
    loading: bool,
    busy: bool,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
    _tasks: TaskList,
}

impl EventEmitter<WorkspaceEvent> for MergeView {}

impl Focusable for MergeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MergeView {
    /// Find in the pane that has focus, or else the result in the middle.
    pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(states) = self.states.clone() else {
            return false;
        };
        crate::editor_view::open_find_in(&states, 1, replace, window, cx)
    }

    pub fn new(repo: PathBuf, path: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            repo,
            path,
            op: ConflictOp::Merge,
            yours: Rope::new(),
            theirs: Rope::new(),
            result: Rope::new(),
            crlf: false,
            chunks: Rc::default(),
            ranges: Rc::default(),
            choices: Vec::new(),
            whole: None,
            states: None,
            geoms: Default::default(),
            gutters: Default::default(),
            last_scroll: Cell::new([0.0; 3]),
            touched: false,
            current: 0,
            error: None,
            loading: true,
            busy: false,
            focus: cx.focus_handle(),
            _subs: Vec::new(),
            _tasks: TaskList::default(),
        };
        this.load(window, cx);
        this
    }

    pub fn key(&self) -> DocKey {
        DocKey::Merge {
            repo: self.repo.clone(),
            path: self.path.clone(),
        }
    }

    pub fn title(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        format!("{name} (merge)")
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let git = model(cx).read(cx).git();
        let (repo, path) = (self.repo.clone(), self.path.clone());
        let task = cx.background_spawn(async move {
            let unmerged = git
                .read_lines(&repo, &["ls-files", "-u", "--", &path])
                .map_err(|e| format!("{e:#}"))?;
            if unmerged.is_empty() {
                return Err("This file has no conflicts any more.".to_owned());
            }
            let op = git.conflict_op(&repo);
            let stage = |n: u8| -> Result<Option<Vec<u8>>, String> {
                git.blob(&repo, &format!(":{n}:{path}"))
                    .map_err(|e| format!("{e:#}"))
            };
            let yours_stage = op.yours_stage();
            let theirs_stage = 5 - yours_stage;
            let (base, yours, theirs) = (stage(1)?, stage(yours_stage)?, stage(theirs_stage)?);
            let whole = |why: &str, yours, theirs| {
                Ok((
                    op,
                    Loaded::Whole(Whole {
                        why: why.to_owned(),
                        yours,
                        theirs,
                    }),
                ))
            };
            let (Some(y), Some(t)) = (&yours, &theirs) else {
                let why = if yours.is_none() {
                    "You deleted this file; the other side changed it."
                } else {
                    "The other side deleted this file; you changed it."
                };
                return whole(why, yours, theirs);
            };
            let (Some((yt, crlf)), Some((tt, _))) = (decode(y), decode(t)) else {
                return whole(
                    "This file is binary or too large to merge line by line.",
                    yours,
                    theirs,
                );
            };
            let base = base
                .as_deref()
                .and_then(decode)
                .map(|(t, _)| t)
                .unwrap_or_default();
            // Here, not on the UI thread: comparing large files takes a while.
            let chunks = merge3::chunks(&base, &yt, &tt);
            let (result, ranges) = merge3::initial_result(&base, &yt, &tt, &chunks);
            Ok((
                op,
                Loaded::Text {
                    yours: yt,
                    theirs: tt,
                    crlf,
                    chunks,
                    result,
                    ranges,
                },
            ))
        });
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.loading = false;
                match result {
                    Ok((op, loaded)) => {
                        this.op = op;
                        this.apply_loaded(loaded, window, cx);
                    }
                    Err(e) => this.error = Some(e.into()),
                }
                cx.notify();
            });
        }));
    }

    fn apply_loaded(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        let (yours, theirs, crlf, chunks, result, ranges) = match loaded {
            Loaded::Whole(w) => {
                self.whole = Some(w);
                return;
            }
            Loaded::Text {
                yours,
                theirs,
                crlf,
                chunks,
                result,
                ranges,
            } => (yours, theirs, crlf, chunks, result, ranges),
        };
        self.choices = chunks
            .iter()
            .map(|c| match c.kind {
                Kind::Ours => Choice {
                    applied: [true, false],
                    ignored: [false, true],
                },
                Kind::Theirs => Choice {
                    applied: [false, true],
                    ignored: [true, false],
                },
                Kind::Both => Choice {
                    applied: [true, true],
                    ignored: [false, false],
                },
                Kind::Conflict => Choice::default(),
            })
            .collect();
        self.crlf = crlf;
        self.chunks = Rc::new(chunks);
        self.ranges = Rc::new(ranges);
        let lang = {
            let extra = model(cx).read(cx).settings.editor.file_types.clone();
            crate::languages::language_for(std::path::Path::new(&self.path), &extra)
        };
        let make = |text: String, readonly: bool, window: &mut Window, cx: &mut Context<Self>| {
            let state = cx.new(|cx| {
                EditorState::new(window, cx)
                    .language(lang)
                    .line_number(true)
                    .searchable(true)
                    .soft_wrap(false)
                    .default_value(text)
            });
            state.update(cx, |s, cx| s.set_readonly(readonly, cx));
            state
        };
        let left = make(yours.clone(), true, window, cx);
        let middle = make(result.clone(), false, window, cx);
        let right = make(theirs.clone(), true, window, cx);
        self.yours = rope_change::shared(left.read(cx).text(), &yours);
        self.result = rope_change::shared(middle.read(cx).text(), &result);
        self.theirs = rope_change::shared(right.read(cx).text(), &theirs);
        for s in [&left, &middle, &right] {
            self._subs.push(cx.observe(s, |_, _, cx| cx.notify()));
        }
        self._subs.push(
            cx.subscribe_in(&middle, window, |this, state, event, _, cx| {
                if matches!(event, EditorEvent::Change) {
                    let text = state.read(cx).text().clone();
                    this.result_edited(text, cx);
                }
            }),
        );
        self.states = Some([left, middle, right]);
        self.current = self.first_open(0).unwrap_or(0);
        cx.emit(WorkspaceEvent::TitleChanged);
    }

    /// Typing in the result: move the changes' ranges along. Runs for every
    /// key, and looks only at the lines that changed.
    fn result_edited(&mut self, text: Rope, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.result, text);
        if same_text(&old, &self.result) {
            return;
        }
        let edit = rope_change::line_edit(&old, &self.result);
        merge3::follow_edit(
            edit,
            &rope_change::lines(&old, edit.start..edit.old_end),
            &rope_change::lines(&self.result, edit.start..edit.new_end),
            Rc::make_mut(&mut self.ranges).as_mut_slice(),
        );
        self.touched = true;
        cx.notify();
    }

    fn conflicts_left(&self) -> usize {
        self.chunks
            .iter()
            .zip(&self.choices)
            .filter(|(c, ch)| c.is_conflict() && !ch.resolved())
            .count()
    }

    /// The first unresolved conflict at or after `from` (wrapping).
    fn first_open(&self, from: usize) -> Option<usize> {
        let n = self.chunks.len();
        (0..n)
            .map(|k| (from + k) % n)
            .find(|&i| self.chunks[i].is_conflict() && !self.choices[i].resolved())
    }

    // -----------------------------------------------------------------
    // Choices
    // -----------------------------------------------------------------

    /// Take side `s`'s lines of change `i` into the result: in place of
    /// what is there, or below the other side's lines when those were
    /// taken already.
    fn accept(&mut self, i: usize, s: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(chunk), Some(states)) = (self.chunks.get(i).cloned(), self.states.clone()) else {
            return;
        };
        let Some(range) = self.ranges.get(i).cloned() else {
            return;
        };
        let (side, lines) = if s == 0 {
            (&self.yours, chunk.ours.clone())
        } else {
            (&self.theirs, chunk.theirs.clone())
        };
        let with = rope_change::lines(side, lines);
        let append = self.choices[i].applied[1 - s];
        let target = if append {
            range.end..range.end
        } else {
            range.clone()
        };
        let splice = merge3::splice_lines(&self.result.to_string(), target.clone(), &with);
        let new_range = if append {
            range.start..range.end + splice.lines
        } else {
            range.start..range.start + splice.lines
        };
        let grow = splice.lines as isize - target.len() as isize;
        let mut ranges = (*self.ranges).clone();
        ranges[i] = new_range;
        for r in ranges.iter_mut().skip(i + 1) {
            let shift = |x: usize| (x as isize + grow).max(0) as usize;
            *r = shift(r.start)..shift(r.end);
        }
        self.ranges = Rc::new(ranges);
        self.result.remove(splice.bytes.clone());
        self.result.insert(splice.bytes.start, &splice.text);
        self.choices[i].applied[s] = true;
        self.touched = true;
        // The editor follows (undoable); its change event then matches.
        states[1].update(cx, |e, cx| {
            e.set_selected_range(splice.bytes.clone(), cx);
            e.replace(splice.text.clone(), window, cx);
        });
        self.after_choice(i, cx);
    }

    /// Leave side `s`'s change out.
    fn ignore(&mut self, i: usize, s: usize, cx: &mut Context<Self>) {
        if let Some(ch) = self.choices.get_mut(i) {
            ch.ignored[s] = true;
            self.touched = true;
        }
        self.after_choice(i, cx);
    }

    fn after_choice(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.choices[i].resolved()
            && let Some(next) = self.first_open(i + 1)
        {
            self.current = next;
        }
        cx.notify();
    }

    /// Scroll to change `i` (the result leads; the sides follow).
    fn go_to(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some(range), Some(states)) = (self.ranges.get(i).cloned(), self.states.clone()) else {
            return;
        };
        self.current = i;
        let lh = states[1].read(cx).line_height().map_or(18.0, f32::from);
        let line = range.start.saturating_sub(3) as f32;
        let x = states[1].read(cx).scroll_offset().x;
        states[1].update(cx, |s, cx| {
            s.set_scroll_offset(point(x, px(-line * lh)), cx)
        });
        let mut last = self.last_scroll.get();
        last[1] = -line * lh + 1000.0; // count it as moved: the sides follow
        self.last_scroll.set(last);
        cx.notify();
    }

    // -----------------------------------------------------------------
    // Finishing
    // -----------------------------------------------------------------

    fn apply_clicked(&mut self, cx: &mut Context<Self>) {
        let left = self.conflicts_left();
        let markers = merge3::has_markers(&self.result.to_string());
        if left == 0 && !markers {
            let bytes = self.encoded();
            self.finish(Some(bytes), cx);
            return;
        }
        let body = if left > 0 {
            format!(
                "{left} {} not resolved yet: there the result keeps the lines from before either change. Save it anyway?",
                if left == 1 {
                    "conflict is"
                } else {
                    "conflicts are"
                }
            )
        } else {
            "The result still contains conflict markers (<<<<<<< … >>>>>>>). Save it anyway?"
                .to_owned()
        };
        let weak = cx.entity().downgrade();
        let prompt = Prompt::new("Save the merge?", body).cancel().button(
            "Save and Mark Resolved",
            ButtonStyle::Primary,
            move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    let bytes = this.encoded();
                    this.finish(Some(bytes), cx)
                });
                Ok(())
            },
        );
        cx.emit(WorkspaceEvent::Prompt(prompt));
    }

    fn encoded(&self) -> Vec<u8> {
        let text = self.result.to_string();
        if self.crlf {
            text.replace('\n', "\r\n").into_bytes()
        } else {
            text.into_bytes()
        }
    }

    /// One whole version (side `s`), as git has it.
    fn use_side(&mut self, s: usize, cx: &mut Context<Self>) {
        let git = model(cx).read(cx).git();
        let stage = if s == 0 {
            self.op.yours_stage()
        } else {
            5 - self.op.yours_stage()
        };
        let (repo, path) = (self.repo.clone(), self.path.clone());
        if let Some(w) = &self.whole {
            let bytes = if s == 0 {
                w.yours.clone()
            } else {
                w.theirs.clone()
            };
            self.finish(bytes, cx);
            return;
        }
        self.busy = true;
        let task = cx.background_spawn(async move { git.blob(&repo, &format!(":{stage}:{path}")) });
        self._tasks.push(cx.spawn(async move |this, cx| {
            let bytes = task.await;
            let _ = this.update(cx, |this, cx| match bytes {
                Ok(bytes) => this.finish(bytes, cx),
                Err(e) => {
                    this.busy = false;
                    cx.emit(WorkspaceEvent::Toast(format!("{e:#}").into()));
                    cx.notify();
                }
            });
        }));
    }

    /// Write the file (`None`: delete it), mark it resolved and close.
    fn finish(&mut self, bytes: Option<Vec<u8>>, cx: &mut Context<Self>) {
        let git = model(cx).read(cx).git();
        let (repo, path, op) = (self.repo.clone(), self.path.clone(), self.op);
        let file = repo.join(&path);
        self.busy = true;
        cx.notify();
        let task = cx.background_spawn(async move {
            match &bytes {
                Some(b) => anveg_core::atomic::write_bytes(&file, b)?,
                None => match std::fs::remove_file(&file) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                },
            }
            git.resolve(&repo, &path)?;
            // Changes put back from a stash stay ordinary, unstaged
            // changes (as before the update).
            if op == ConflictOp::Stash && bytes.is_some() {
                git.unstage(&repo, &[path.as_str()])?;
            }
            let status = git.status(&repo)?;
            let left = status.section(anveg_core::git::Section::Conflicts).count();
            let autostash = if left == 0 && op == ConflictOp::Stash {
                git.stashes(&repo)
                    .ok()
                    .and_then(|s| s.into_iter().find(|s| s.message == "autostash"))
            } else {
                None
            };
            anyhow::Ok((left, autostash))
        });
        self._tasks.push(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                cx.emit(WorkspaceEvent::GitChanged);
                match result {
                    Ok((left, autostash)) => {
                        let name = this
                            .path
                            .rsplit('/')
                            .next()
                            .unwrap_or(&this.path)
                            .to_owned();
                        this.all_done(name, left, autostash, cx);
                        cx.emit(WorkspaceEvent::CloseDoc(this.key()));
                    }
                    Err(e) => cx.emit(WorkspaceEvent::Prompt(Prompt::message(
                        "Could not save the merge",
                        format!("{e:#}"),
                    ))),
                }
                cx.notify();
            });
        }));
    }

    /// What to do next, once a file is resolved.
    fn all_done(
        &self,
        name: String,
        left: usize,
        autostash: Option<anveg_core::git::Stash>,
        cx: &mut Context<Self>,
    ) {
        if left > 0 {
            cx.emit(WorkspaceEvent::Toast(
                format!(
                    "{name} resolved. {left} more {} with conflicts in Git ▸ Changes.",
                    if left == 1 { "file" } else { "files" }
                )
                .into(),
            ));
            return;
        }
        let next = match self.op {
            ConflictOp::Merge => "Commit Merge at the top of the Git tab finishes it.",
            ConflictOp::Rebase | ConflictOp::CherryPick | ConflictOp::Revert => {
                "Continue at the top of the Git tab goes on."
            }
            ConflictOp::Stash => "",
        };
        if !next.is_empty() {
            cx.emit(WorkspaceEvent::Toast(
                format!("{name} resolved: no conflicts left. {next}").into(),
            ));
            return;
        }
        let Some(stash) = autostash else {
            cx.emit(WorkspaceEvent::Toast(
                format!("{name} resolved: no conflicts left.").into(),
            ));
            return;
        };
        // Update Project kept a copy of your changes: offer to drop it.
        let git = model(cx).read(cx).git();
        let repo = self.repo.clone();
        let prompt = Prompt::new(
            "All conflicts resolved",
            "Your changes are back on top of the update. Git kept a copy of them in Git ▸ Stash (“autostash”) in case something went wrong; you can drop it now or later.",
        )
        .button("Keep the Copy", ButtonStyle::Outline, |_, _, _| Ok(()))
        .button("Drop the Copy", ButtonStyle::Primary, move |_, _, _| {
            git.stash_op(&repo, anveg_core::git::StashOp::Drop, &stash.name)
                .map_err(|e| format!("{e:#}"))
        });
        cx.emit(WorkspaceEvent::Prompt(prompt));
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.touched {
            cx.emit(WorkspaceEvent::CloseDoc(self.key()));
            return;
        }
        let weak = cx.entity().downgrade();
        let prompt = Prompt::new(
            "Stop merging this file?",
            "The choices made here are lost; the file stays conflicted.",
        )
        .cancel()
        .button("Stop Merging", ButtonStyle::Destructive, move |_, _, cx| {
            let _ = weak.update(cx, |this, cx| cx.emit(WorkspaceEvent::CloseDoc(this.key())));
            Ok(())
        });
        cx.emit(WorkspaceEvent::Prompt(prompt));
    }

    // -----------------------------------------------------------------
    // Scrolling together
    // -----------------------------------------------------------------

    /// Hunks pairing yours with the result (`left`) or the result with
    /// theirs, for lining the panes up.
    fn pairs(&self, left: bool) -> Vec<Hunk> {
        self.chunks
            .iter()
            .zip(self.ranges.iter())
            .map(|(c, r)| {
                let (a, b) = if left {
                    (c.ours.clone(), r.clone())
                } else {
                    (r.clone(), c.theirs.clone())
                };
                Hunk {
                    left: a,
                    right: b,
                    left_inline: Vec::new(),
                    right_inline: Vec::new(),
                }
            })
            .collect()
    }

    /// Whichever pane the user scrolled leads; the others follow.
    fn sync_scroll(&self, cx: &mut Context<Self>) {
        let Some(states) = &self.states else {
            return;
        };
        let Some(lh) = states[1].read(cx).line_height().map(f32::from) else {
            return;
        };
        let now = [0, 1, 2].map(|i| f32::from(states[i].read(cx).scroll_offset().y));
        let last = self.last_scroll.get();
        let moved = [0, 1, 2].map(|i| (now[i] - last[i]).abs() > 0.5);
        if moved == [false; 3] {
            self.last_scroll.set(now);
            return;
        }
        let (lp, rp) = (self.pairs(true), self.pairs(false));
        let set = |i: usize, line: f64, cx: &mut Context<Self>| -> f32 {
            let y = -(line as f32) * lh;
            let x = states[i].read(cx).scroll_offset().x;
            states[i].update(cx, |s, cx| s.set_scroll_offset(point(x, px(y)), cx));
            y
        };
        let mut out = now;
        if moved[1] {
            let mid = f64::from(-now[1] / lh);
            out[0] = set(0, side_diff::map_line(&lp, mid, false), cx);
            out[2] = set(2, side_diff::map_line(&rp, mid, true), cx);
        } else if moved[0] {
            let mid = side_diff::map_line(&lp, f64::from(-now[0] / lh), true);
            out[1] = set(1, mid, cx);
            out[2] = set(2, side_diff::map_line(&rp, mid, true), cx);
        } else if moved[2] {
            let mid = side_diff::map_line(&rp, f64::from(-now[2] / lh), false);
            out[1] = set(1, mid, cx);
            out[0] = set(0, side_diff::map_line(&lp, mid, false), cx);
        }
        self.last_scroll.set(out);
    }

    // -----------------------------------------------------------------
    // Drawing
    // -----------------------------------------------------------------

    /// Each change's colour on pane `pane` (0 yours, 1 result, 2 theirs),
    /// or `None` where that pane has nothing to show for it.
    fn bands(&self, pane: usize, dark: bool) -> Vec<(Range<usize>, Hsla)> {
        self.chunks
            .iter()
            .zip(self.ranges.iter())
            .zip(&self.choices)
            .filter_map(|((c, r), ch)| {
                let changed_here = match pane {
                    0 => matches!(c.kind, Kind::Ours | Kind::Both | Kind::Conflict),
                    2 => matches!(c.kind, Kind::Theirs | Kind::Both | Kind::Conflict),
                    _ => true,
                };
                if !changed_here {
                    return None;
                }
                let lines = match pane {
                    0 => c.ours.clone(),
                    2 => c.theirs.clone(),
                    _ => r.clone(),
                };
                let mut color = chunk_color(c, dark);
                // A conflict settled: faint (one-sided changes keep their
                // colour, to show what was merged).
                let settled = c.is_conflict()
                    && match pane {
                        0 => !ch.open(0),
                        2 => !ch.open(1),
                        _ => ch.resolved(),
                    };
                if settled {
                    color = color.opacity(0.4);
                }
                Some((lines, color))
            })
            .collect()
    }

    fn render_pane(&self, pane: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let Some(states) = &self.states else {
            return div().into_any_element();
        };
        let state = states[pane].clone();
        let bands = self.bands(pane, dark);
        let geom = self.geoms[pane].clone();
        let overlay = state.clone();
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .child(
                Editor::new(&state)
                    .bordered(false)
                    .readonly(pane != 1)
                    .h_full(),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        let state = overlay.read(cx);
                        let (Some(rows), Some(lh)) =
                            (state.visible_row_range(), state.line_height())
                        else {
                            return;
                        };
                        let at = |line: usize| state.text().line_start_offset(line);
                        let Some(reference) =
                            state.range_to_bounds(&(at(rows.start)..at(rows.start)))
                        else {
                            return;
                        };
                        let g = Geometry {
                            y: f32::from(reference.top()),
                            row: rows.start,
                            line_height: f32::from(lh),
                            ready: true,
                        };
                        // The buttons between the panes were laid out with
                        // the old positions: draw them again.
                        if geom.replace(g) != g {
                            window.request_animation_frame();
                        }
                        let alpha = if dark { 0.20 } else { 0.13 };
                        window.with_content_mask(
                            Some(gpui_kit::ContentMask { bounds }),
                            |window| {
                                for (lines, color) in &bands {
                                    if lines.end + 1 < rows.start || lines.start > rows.end + 1 {
                                        continue;
                                    }
                                    let (y0, y1) = (g.line_y(lines.start), g.line_y(lines.end));
                                    let (y, h, a) = if lines.is_empty() {
                                        (y0 - 1.0, 2.0, color.a * 0.8)
                                    } else {
                                        (y0, y1 - y0, color.a * alpha)
                                    };
                                    window.paint_quad(gpui_kit::fill(
                                        Bounds::new(
                                            point(bounds.left(), px(y)),
                                            gpui_kit::size(bounds.size.width, px(h)),
                                        ),
                                        color.opacity(a),
                                    ));
                                }
                            },
                        );
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    /// The strip between yours and the result (`left`), or the result and
    /// theirs, with each open change's buttons.
    fn render_gutter(&self, left: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let k = if left { 0 } else { 1 };
        let bounds_cell = self.gutters[k].clone();
        let mut strip = div()
            .w(px(GUTTER))
            .flex_shrink_0()
            .h_full()
            .relative()
            .overflow_hidden()
            .border_l_1()
            .border_r_1()
            .border_color(c.border)
            .child(
                canvas(move |b, _, _| bounds_cell.set(Some(b)), |_, (), _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            );
        let (side_geom, mid) = (
            self.geoms[if left { 0 } else { 2 }].get(),
            self.geoms[1].get(),
        );
        if !(side_geom.ready && mid.ready) || self.busy {
            return strip;
        }
        let Some(b) = self.gutters[k].get() else {
            return strip;
        };
        let (top, height) = (f32::from(b.top()), f32::from(b.size.height));
        let s = if left { 0 } else { 1 };
        for (i, (chunk, range)) in self.chunks.iter().zip(self.ranges.iter()).enumerate() {
            let has_change = if left {
                matches!(chunk.kind, Kind::Ours | Kind::Conflict)
            } else {
                matches!(chunk.kind, Kind::Theirs | Kind::Conflict)
            };
            let choice = self.choices[i];
            if !has_change || !choice.open(s) {
                continue;
            }
            let side_line = if left {
                chunk.ours.start
            } else {
                chunk.theirs.start
            };
            let y = side_geom.line_y(side_line).max(mid.line_y(range.start)) - top;
            if y < -20.0 || y > height {
                continue;
            }
            let append = choice.applied[1 - s];
            let (who, other) = if left {
                ("yours", "theirs")
            } else {
                ("theirs", "yours")
            };
            let take = Button::new(SharedString::from(format!("take-{s}-{i}")))
                .ghost()
                .size(ButtonSize::Xs)
                .icon(Icon::from(if left {
                    IconName::ChevronsRight
                } else {
                    IconName::ChevronsLeft
                }))
                .tooltip(if append {
                    format!("Add {who} too, below {other}")
                } else {
                    format!("Take {who}")
                })
                .on_click(cx.listener(move |this, _, window, cx| this.accept(i, s, window, cx)));
            let skip = Button::new(SharedString::from(format!("skip-{s}-{i}")))
                .ghost()
                .size(ButtonSize::Xs)
                .icon(Icon::from(IconName::Close))
                .tooltip(format!("Leave {who} out"))
                .on_click(cx.listener(move |this, _, _, cx| this.ignore(i, s, cx)));
            let row = div()
                .absolute()
                .top(px(y))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .gap_0p5();
            // The take button sits next to the result.
            strip = strip.child(if left {
                row.child(skip).child(take)
            } else {
                row.child(take).child(skip)
            });
        }
        strip
    }

    /// The bands linking each change across both strips, painted after
    /// the editors laid out this frame.
    fn render_links(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let mut links: [Vec<Link>; 2] = [Vec::new(), Vec::new()];
        let (yours, mid, theirs) = (
            self.bands(0, dark),
            self.bands(1, dark),
            self.bands(2, dark),
        );
        // `bands` skips changes a side doesn't show: pair them by chunk.
        let mut yi = yours.into_iter();
        let mut ti = theirs.into_iter();
        for (c, (mid_lines, mid_color)) in self.chunks.iter().zip(mid) {
            if matches!(c.kind, Kind::Ours | Kind::Both | Kind::Conflict)
                && let Some((l, col)) = yi.next()
            {
                links[0].push((l, mid_lines.clone(), col.opacity(col.a.min(mid_color.a))));
            }
            if matches!(c.kind, Kind::Theirs | Kind::Both | Kind::Conflict)
                && let Some((r, col)) = ti.next()
            {
                links[1].push((mid_lines.clone(), r, col.opacity(col.a.min(mid_color.a))));
            }
        }
        let geoms = [
            self.geoms[0].clone(),
            self.geoms[1].clone(),
            self.geoms[2].clone(),
        ];
        let gutters = self.gutters.clone();
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let g = [geoms[0].get(), geoms[1].get(), geoms[2].get()];
                if !g.iter().all(|g| g.ready) {
                    return;
                }
                for (k, list) in links.iter().enumerate() {
                    let Some(b) = gutters[k].get() else {
                        continue;
                    };
                    let (a, z) = (g[k], g[k + 1]);
                    let (x0, x1) = (f32::from(b.left()), f32::from(b.right()));
                    let alpha = if dark { 0.30 } else { 0.20 };
                    window.with_content_mask(Some(gpui_kit::ContentMask { bounds: b }), |window| {
                        for (l, r, color) in list {
                            let (ly0, ly1) = (
                                a.line_y(l.start),
                                a.line_y(l.end).max(a.line_y(l.start) + 2.0),
                            );
                            let (ry0, ry1) = (
                                z.line_y(r.start),
                                z.line_y(r.end).max(z.line_y(r.start) + 2.0),
                            );
                            if ly1.max(ry1) < f32::from(b.top()) || ly0.min(ry0) > f32::from(b.bottom()) {
                                continue;
                            }
                            let mid = (x0 + x1) / 2.0;
                            let mut path = PathBuilder::fill();
                            path.move_to(point(px(x0), px(ly0)));
                            path.cubic_bezier_to(
                                point(px(x1), px(ry0)),
                                point(px(mid), px(ly0)),
                                point(px(mid), px(ry0)),
                            );
                            path.line_to(point(px(x1), px(ry1)));
                            path.cubic_bezier_to(
                                point(px(x0), px(ly1)),
                                point(px(mid), px(ry1)),
                                point(px(mid), px(ly1)),
                            );
                            path.close();
                            if let Ok(path) = path.build() {
                                window.paint_path(path, color.opacity(color.a * alpha));
                            }
                        }
                    });
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn render_whole(&self, w: &Whole, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let describe = |b: &Option<Vec<u8>>| match b {
            None => "deleted".to_owned(),
            Some(b) => format!("{} bytes", b.len()),
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .child(
                Icon::from(IconName::GitMergeConflict)
                    .size_8()
                    .text_color(c.muted_foreground),
            )
            .child(div().text_sm().child(w.why.clone()))
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child("Choose which version to keep. The file is then marked resolved."),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("whole-yours")
                            .outline()
                            .label(format!("Use Yours ({})", describe(&w.yours)))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.use_side(0, cx))),
                    )
                    .child(
                        Button::new("whole-theirs")
                            .outline()
                            .label(format!("Use Theirs ({})", describe(&w.theirs)))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.use_side(1, cx))),
                    ),
            )
    }
}

/// Conflicts red; one-sided changes blue (green where lines were only
/// added, grey where they were only removed); the same change on both
/// sides teal.
fn chunk_color(c: &Chunk, dark: bool) -> Hsla {
    let l = if dark { 0.58 } else { 0.47 };
    match c.kind {
        Kind::Conflict => hsla(0., 0.72, l + 0.02, 1.0),
        Kind::Both => hsla(175. / 360., 0.55, l, 1.0),
        Kind::Ours | Kind::Theirs => {
            let side = if c.kind == Kind::Ours {
                &c.ours
            } else {
                &c.theirs
            };
            if c.base.is_empty() {
                hsla(135. / 360., 0.55, l, 1.0)
            } else if side.is_empty() {
                hsla(0., 0.0, l, 1.0)
            } else {
                hsla(212. / 360., 0.75, l + 0.04, 1.0)
            }
        }
    }
}

impl Render for MergeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        self.sync_scroll(cx);
        let (yours_label, theirs_label) = self.op.labels();
        let conflicts = self.chunks.iter().filter(|c| c.is_conflict()).count();
        let left = self.conflicts_left();
        let auto = self.chunks.len() - conflicts;
        let current = self.current;
        let status = if self.states.is_none() {
            String::new()
        } else if conflicts == 0 {
            "No conflicting lines: every change merged by itself".to_owned()
        } else if left == 0 {
            format!(
                "All {conflicts} {} resolved",
                if conflicts == 1 {
                    "conflict"
                } else {
                    "conflicts"
                }
            )
        } else {
            format!(
                "{left} of {conflicts} {} left",
                if conflicts == 1 {
                    "conflict"
                } else {
                    "conflicts"
                }
            )
        };
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(c.border)
            .text_sm()
            .child(Icon::from(IconName::GitMergeConflict).text_color(c.muted_foreground))
            .child(
                div()
                    .text_color(c.muted_foreground)
                    .child(self.path.clone()),
            )
            .child(div().flex_1())
            .when(auto > 0, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(format!(
                            "{auto} {} merged automatically ·",
                            if auto == 1 { "change" } else { "changes" }
                        )),
                )
            })
            .child(
                div()
                    .text_xs()
                    .text_color(if left > 0 {
                        c.destructive
                    } else {
                        c.muted_foreground
                    })
                    .child(status),
            )
            .when(self.states.is_some(), |el| {
                el.child(
                    Button::new("prev-conflict")
                        .ghost()
                        .size(ButtonSize::Sm)
                        .icon(Icon::from(IconName::ChevronUp))
                        .tooltip("Previous change")
                        .disabled(self.chunks.is_empty())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let n = this.chunks.len();
                            if n > 0 {
                                this.go_to((current + n - 1) % n, cx);
                            }
                        })),
                )
                .child(
                    Button::new("next-conflict")
                        .ghost()
                        .size(ButtonSize::Sm)
                        .icon(Icon::from(IconName::ChevronDown))
                        .tooltip("Next change")
                        .disabled(self.chunks.is_empty())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let n = this.chunks.len();
                            if n > 0 {
                                this.go_to((current + 1) % n, cx);
                            }
                        })),
                )
            });
        let pane_labels = div()
            .flex()
            .flex_shrink_0()
            .text_xs()
            .text_color(c.muted_foreground)
            .border_b_1()
            .border_color(c.border)
            .child(
                div()
                    .flex_1()
                    .px_3()
                    .py_0p5()
                    .child(format!("{yours_label} (read-only)")),
            )
            .child(div().w(px(GUTTER)))
            .child(
                div()
                    .flex_1()
                    .px_3()
                    .py_0p5()
                    .text_color(c.foreground)
                    .child("Result (editable)"),
            )
            .child(div().w(px(GUTTER)))
            .child(
                div()
                    .flex_1()
                    .px_3()
                    .py_0p5()
                    .child(format!("{theirs_label} (read-only)")),
            );
        let footer = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(c.border)
            .child(
                Button::new("use-yours")
                    .outline()
                    .size(ButtonSize::Sm)
                    .label("Use Yours")
                    .tooltip("Keep your whole version and mark the file resolved")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.use_side(0, cx))),
            )
            .child(
                Button::new("use-theirs")
                    .outline()
                    .size(ButtonSize::Sm)
                    .label("Use Theirs")
                    .tooltip("Keep their whole version and mark the file resolved")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.use_side(1, cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("merge-cancel")
                    .ghost()
                    .size(ButtonSize::Sm)
                    .label("Cancel")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            )
            .child(
                Button::new("merge-apply")
                    .primary()
                    .size(ButtonSize::Sm)
                    .label("Apply")
                    .tooltip("Save the result and mark the file resolved")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.apply_clicked(cx))),
            );
        let message = |text: String| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(c.muted_foreground)
                .child(text)
                .into_any_element()
        };
        let body = if let Some(e) = &self.error {
            message(e.to_string())
        } else if let Some(w) = &self.whole {
            self.render_whole(w, cx).into_any_element()
        } else if self.states.is_some() {
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .flex()
                .child(self.render_pane(0, cx))
                .child(self.render_gutter(true, cx))
                .child(self.render_pane(1, cx))
                .child(self.render_gutter(false, cx))
                .child(self.render_pane(2, cx))
                .child(self.render_links(cx))
                .into_any_element()
        } else {
            message(if self.loading {
                "Loading…".into()
            } else {
                String::new()
            })
        };
        let text_view = self.states.is_some() && self.error.is_none();
        div()
            .id("merge-view")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .when(text_view, |el| el.child(pane_labels))
            .child(body)
            .when(text_view, |el| el.child(footer))
    }
}
