//! Find in Files (⇧⌘F) and Find File Name (⇧⌘O): one popup over the
//! project with two tabs. "In Files" searches the text inside files and
//! lists each matching line under its file; "File Names" lists the files
//! whose name matches. Both respect `.gitignore` unless ignored files are
//! asked for, and take a file mask ("*.rs, !*.lock").
//!
//! The popup is kept while the project is open: closing it (Esc, or opening
//! a result) keeps the query, options and results for the next time, when
//! the search runs again so the list is current.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anveg_core::search::{self, FileMatch, Mask, Mode, Options, Summary};
use futures::StreamExt as _;
use gpui_cn::prelude::*;
use gpui_cn::{Input, InputEvent, InputState};
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    HighlightStyle, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render,
    ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _, StyledText, Subscription, Task,
    UniformListScrollHandle, Window, div, hsla, px, uniform_list,
};

use crate::file_icons::file_icon;
use crate::ui::Colors;

/// What the popup asks the project window to do.
pub enum FindEvent {
    /// Open a file, at a line and column (1-based) for a text match.
    Open {
        path: PathBuf,
        line: Option<u32>,
        column: Option<u32>,
    },
    Dismiss,
}

enum Status {
    Idle,
    Searching,
    Done(Summary),
    Error(String),
}

/// A row of the list: a file, or one of its matching lines.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    File(usize),
    Line(usize, usize),
}

const ROW_HEIGHT: f32 = 24.;

pub struct FindView {
    roots: Vec<PathBuf>,
    mode: Mode,
    options: Options,
    query: Entity<InputState>,
    mask: Entity<InputState>,
    /// Sorted by folder, then path.
    results: Vec<FileMatch>,
    rows: Vec<Row>,
    selected: usize,
    /// The user moved the selection: new results don't move it back.
    moved: bool,
    /// File Names with a `/` in the query: the matches are in the path.
    names_by_path: bool,
    status: Status,
    cancel: Option<Arc<AtomicBool>>,
    debounce: Option<Task<()>>,
    search_task: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<FindEvent> for FindView {}

impl Focusable for FindView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.read(cx).focus_handle(cx)
    }
}

impl FindView {
    pub fn new(roots: Vec<PathBuf>, mode: Mode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder(mode)));
        let mask = cx.new(|cx| {
            InputState::new(window, cx).placeholder("File mask, e.g. *.rs, src/**/*.ts, !*.lock")
        });
        let mut subs = Vec::new();
        for state in [&query, &mask] {
            subs.push(cx.subscribe_in(state, window, |this, _, event, _, cx| match event {
                InputEvent::Change => this.schedule(cx),
                InputEvent::PressEnter { .. } => this.open_selected(cx),
                _ => {}
            }));
        }
        Self {
            roots,
            mode,
            options: Options::default(),
            query,
            mask,
            results: Vec::new(),
            rows: Vec::new(),
            selected: 0,
            moved: false,
            names_by_path: false,
            status: Status::Idle,
            cancel: None,
            debounce: None,
            search_task: None,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        }
    }

    /// Shown again (⇧⌘F, ⇧⌘O): on that tab, searching again so the list
    /// matches the files as they are now.
    pub fn reopen(&mut self, roots: Vec<PathBuf>, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.roots = roots;
        // Typing replaces the last query.
        self.query.update(cx, |q, cx| q.select_all(window, cx));
        self.set_mode(mode, window, cx);
    }

    fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode;
        self.query
            .update(cx, |q, cx| q.set_placeholder(placeholder(mode), window, cx));
        self.moved = false;
        self.start_search(cx);
    }

    fn toggle(&mut self, f: impl FnOnce(&mut Options), cx: &mut Context<Self>) {
        f(&mut self.options);
        self.moved = false;
        self.start_search(cx);
    }

    /// Search a moment after typing stops.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let _ = this.update(cx, |this, cx| {
                this.moved = false;
                this.start_search(cx);
            });
        }));
    }

    fn stop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.search_task = None;
        self.debounce = None;
    }

    fn start_search(&mut self, cx: &mut Context<Self>) {
        self.stop();
        self.results.clear();
        self.rows.clear();
        self.selected = 0;
        let text = self.query.read(cx).value().to_string();
        if text.is_empty() {
            self.status = Status::Idle;
            cx.notify();
            return;
        }
        let regex = match search::matcher(&text, self.options) {
            Ok(r) => r,
            Err(e) => {
                self.status = Status::Error(e);
                cx.notify();
                return;
            }
        };
        let mask = match Mask::parse(&self.mask.read(cx).value()) {
            Ok(m) => m,
            Err(e) => {
                self.status = Status::Error(e);
                cx.notify();
                return;
            }
        };
        self.status = Status::Searching;
        self.names_by_path = text.contains('/');
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<FileMatch>();
        let request = search::Request {
            roots: self.roots.clone(),
            mode: self.mode,
            query: text,
            regex,
            mask,
            options: self.options,
        };
        let walk = cx.background_spawn(async move {
            let tx = tx;
            search::search(&request, &cancel, &|m| tx.unbounded_send(m).is_ok())
        });
        self.search_task = Some(cx.spawn(async move |this, cx| {
            // Take what has arrived in batches, so a fast search doesn't
            // redraw the list for every file.
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                cx.background_executor().timer(Duration::from_millis(40)).await;
                while let Ok(m) = rx.try_recv() {
                    batch.push(m);
                }
                if this.update(cx, |this, cx| this.add(batch, cx)).is_err() {
                    return;
                }
            }
            let summary = walk.await;
            let _ = this.update(cx, |this, cx| {
                if !summary.cancelled {
                    this.status = Status::Done(summary);
                    this.cancel = None;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn add(&mut self, batch: Vec<FileMatch>, cx: &mut Context<Self>) {
        for m in batch {
            let at = self
                .results
                .binary_search_by(|r| (r.root, &r.rel).cmp(&(m.root, &m.rel)))
                .unwrap_or_else(|i| i);
            self.results.insert(at, m);
        }
        let keep = self.moved.then(|| self.rows.get(self.selected).copied()).flatten();
        self.rebuild_rows();
        self.selected = keep
            .and_then(|row| self.rows.iter().position(|r| *r == row))
            .unwrap_or(if self.moved { self.selected.min(self.rows.len().saturating_sub(1)) } else { 0 });
        cx.notify();
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        for (i, f) in self.results.iter().enumerate() {
            self.rows.push(Row::File(i));
            if self.mode == Mode::Contents {
                self.rows.extend((0..f.lines.len()).map(|j| Row::Line(i, j)));
            }
        }
    }

    fn path_of(&self, i: usize) -> Option<PathBuf> {
        let f = self.results.get(i)?;
        Some(self.roots.get(f.root)?.join(&f.rel))
    }

    fn open_row(&mut self, row: Row, cx: &mut Context<Self>) {
        let (i, line) = match row {
            // A file's row: its first match.
            Row::File(i) => (i, self.results.get(i).and_then(|f| f.lines.first())),
            Row::Line(i, j) => (i, self.results.get(i).and_then(|f| f.lines.get(j))),
        };
        if let Some(path) = self.path_of(i) {
            cx.emit(FindEvent::Open {
                path,
                line: line.map(|l| l.line),
                column: line.map(|l| l.column),
            });
        }
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(self.selected).copied() {
            self.open_row(row, cx);
        }
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix;
        self.moved = true;
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let n = self.rows.len();
        let page = 12;
        match event.keystroke.key.as_str() {
            "down" if n > 0 => self.select((self.selected + 1).min(n - 1), cx),
            "up" => self.select(self.selected.saturating_sub(1), cx),
            "pagedown" if n > 0 => self.select((self.selected + page).min(n - 1), cx),
            "pageup" => self.select(self.selected.saturating_sub(page), cx),
            "escape" => cx.emit(FindEvent::Dismiss),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// "12 matches in 4 files", "Searching…", or what's wrong.
    fn status_text(&self) -> (String, bool) {
        let files = self.results.len();
        let matches: usize = self.results.iter().map(FileMatch::count).sum();
        match &self.status {
            Status::Idle => (String::new(), false),
            Status::Error(e) => (e.clone(), true),
            Status::Searching => (
                if files == 0 {
                    "Searching…".to_owned()
                } else {
                    format!("Searching… {}", count_text(self.mode, matches, files))
                },
                false,
            ),
            Status::Done(s) if files == 0 => (
                format!("Nothing found in {} {}.", s.files_searched, plural(s.files_searched, "file", "files")),
                false,
            ),
            Status::Done(s) => {
                let mut text = count_text(self.mode, matches, files);
                if s.truncated {
                    text.push_str(&format!(" (stopped at {}; narrow the search)", search::MAX_MATCHES));
                }
                (text, false)
            }
        }
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = Colors::of(cx);
        let dark = cx.theme().is_dark();
        let hit = HighlightStyle {
            background_color: Some(if dark {
                hsla(45. / 360., 0.9, 0.45, 0.45)
            } else {
                hsla(50. / 360., 1.0, 0.55, 0.55)
            }),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        let multi = self.roots.len() > 1;
        range
            .filter_map(|ix| {
                let row = *self.rows.get(ix)?;
                let selected = ix == self.selected;
                let base = div()
                    .id(SharedString::from(format!("find-row-{ix}")))
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .when(selected, |el| el.bg(c.selected_row))
                    .when(!selected, |el| el.hover(|s| s.bg(c.accent.opacity(0.5))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = ix;
                        this.open_row(row, cx);
                    }));
                let el = match row {
                    Row::File(i) => {
                        let f = self.results.get(i)?;
                        let name = f
                            .rel
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let mut dir = f
                            .rel
                            .parent()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default();
                        if multi {
                            let root = self
                                .roots
                                .get(f.root)
                                .and_then(|r| r.file_name())
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            dir = if dir.is_empty() { root } else { format!("{root}/{dir}") };
                        }
                        // File Names: the matches in the name, or in the
                        // path for a query with `/` (then shown whole).
                        let shows_path = self.mode == Mode::Names && self.names_by_path;
                        let label = if shows_path {
                            f.rel.to_string_lossy().replace('\\', "/")
                        } else {
                            name.clone()
                        };
                        let ranges = if self.mode == Mode::Names { f.name_ranges.clone() } else { Vec::new() };
                        let count = match self.mode {
                            Mode::Contents => Some(if f.more_lines {
                                format!("{}+", f.lines.len())
                            } else {
                                f.lines.len().to_string()
                            }),
                            Mode::Names => None,
                        };
                        base.child(Icon::from(file_icon(&name)).size_4().text_color(c.muted_foreground))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .max_w(px(420.))
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(StyledText::new(label).with_highlights(ranges.into_iter().map(|r| (r, hit)))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .child(if shows_path { String::new() } else { dir }),
                            )
                            .children(count.map(|n| {
                                div()
                                    .flex_shrink_0()
                                    .px_1p5()
                                    .rounded_full()
                                    .bg(c.foreground.opacity(0.1))
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .child(n)
                            }))
                    }
                    Row::Line(i, j) => {
                        let l = self.results.get(i)?.lines.get(j)?;
                        let highlights: Vec<(Range<usize>, HighlightStyle)> =
                            l.ranges.iter().cloned().map(|r| (r, hit)).collect();
                        base.pl(px(30.))
                            .child(
                                div()
                                    .w(px(44.))
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .text_right()
                                    .child(l.line.to_string()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_family("Menlo")
                                    .child(StyledText::new(l.text.clone()).with_highlights(highlights)),
                            )
                    }
                };
                Some(el.into_any_element())
            })
            .collect()
    }

    fn option_button(
        &self,
        id: &'static str,
        icon: IconName,
        tip: &'static str,
        on: bool,
        f: fn(&mut Options),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = Colors::of(cx);
        div()
            .rounded(px(4.))
            .when(on, |el| el.bg(c.selected_row))
            .child(
                Button::new(id)
                    .ghost()
                    .size(ButtonSize::Xs)
                    .icon(Icon::from(icon))
                    .toggled(on)
                    .tooltip(tip)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(f, cx))),
            )
            .into_any_element()
    }

    fn tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let mut group = div()
            .flex()
            .items_center()
            .gap_0p5()
            .p_0p5()
            .rounded_md()
            .border_1()
            .border_color(c.border)
            .bg(c.foreground.opacity(0.04));
        for (mode, label, icon, tip) in [
            (Mode::Contents, "In Files", IconName::TextSearch, "Find text inside files (⇧⌘F, or ⌘1 here)"),
            (Mode::Names, "File Names", IconName::FileSearch, "Find files by name (⇧⌘O, or ⌘2 here)"),
        ] {
            let on = self.mode == mode;
            group = group.child(
                div().rounded(px(4.)).when(on, |el| el.bg(c.selected_row)).child(
                    Button::new(SharedString::from(format!("find-tab-{label}")))
                        .ghost()
                        .size(ButtonSize::Sm)
                        .icon(Icon::from(icon))
                        .label(label)
                        .toggled(on)
                        .tooltip(tip)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.mode != mode {
                                this.set_mode(mode, window, cx);
                            }
                        })),
                ),
            );
        }
        group.into_any_element()
    }
}

fn placeholder(mode: Mode) -> &'static str {
    match mode {
        Mode::Contents => "Find in files…",
        Mode::Names => "Find file name… (a / matches the path)",
    }
}

fn plural<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 { one } else { many }
}

fn count_text(mode: Mode, matches: usize, files: usize) -> String {
    match mode {
        Mode::Contents => format!(
            "{matches} {} in {files} {}",
            plural(matches, "match", "matches"),
            plural(files, "file", "files")
        ),
        Mode::Names => format!("{files} {}", plural(files, "file", "files")),
    }
}

impl Drop for FindView {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Render for FindView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let o = self.options;
        let (status, is_error) = self.status_text();
        let options = div()
            .flex()
            .items_center()
            .gap_0p5()
            .child(self.option_button("find-case", IconName::CaseSensitive, "Match Case", o.match_case, |o| o.match_case = !o.match_case, cx))
            .child(self.option_button("find-word", IconName::WholeWord, "Whole Words", o.whole_word, |o| o.whole_word = !o.whole_word, cx))
            .child(self.option_button("find-regex", IconName::Regex, "Regular Expression", o.regex, |o| o.regex = !o.regex, cx))
            .child(self.option_button(
                "find-ignored",
                if o.include_ignored { IconName::Eye } else { IconName::EyeOff },
                "Include files .gitignore leaves out (.env, build output…)",
                o.include_ignored,
                |o| o.include_ignored = !o.include_ignored,
                cx,
            ));
        let count = self.rows.len();
        let empty_hint = match (&self.status, self.mode) {
            (Status::Idle, Mode::Contents) => Some("Type to search the text of every file in the project."),
            (Status::Idle, Mode::Names) => Some("Type part of a file name. The eye button includes ignored files such as .env."),
            _ => None,
        };
        div()
            .id("find-view")
            .w(px(820.))
            .h(px(580.))
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(c.border)
            .bg(c.background)
            .shadow_lg()
            // ⌘1 and ⌘2 open sessions 1 and 2 elsewhere; here they pick
            // the tabs (the popup has focus, so it is asked first).
            .on_action(cx.listener(|this, _: &crate::actions::OpenSession1, window, cx| {
                this.set_mode(Mode::Contents, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::actions::OpenSession2, window, cx| {
                this.set_mode(Mode::Names, window, cx)
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.on_key(event, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .pt_2()
                    .child(self.tabs(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_right()
                            .text_color(if is_error { c.destructive } else { c.muted_foreground })
                            .child(status),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .p_2()
                    .border_b_1()
                    .border_color(c.border)
                    .child(
                        Input::new(&self.query)
                            .prefix(Icon::from(IconName::Search).size_4().text_color(c.muted_foreground))
                            .suffix(options),
                    )
                    .child(
                        Input::new(&self.mask)
                            .prefix(Icon::from(IconName::Funnel).size_4().text_color(c.muted_foreground)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .when_some(empty_hint, |el, hint| {
                        el.child(div().p_4().text_sm().text_color(c.muted_foreground).child(hint))
                    })
                    .when(empty_hint.is_none(), |el| {
                        el.child(
                            uniform_list(
                                "find-rows",
                                count,
                                cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
                            )
                            .track_scroll(&self.scroll)
                            .py_1()
                            .size_full(),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(c.border)
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child("↑↓ move")
                    .child("Enter open")
                    .child("⌘1 / ⌘2 tabs")
                    .child("Esc close")
                    .child(div().flex_1())
                    .child("Respects .gitignore unless the eye is on"),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Mode, count_text};

    #[test]
    fn counts_read_well() {
        assert_eq!(count_text(Mode::Contents, 1, 1), "1 match in 1 file");
        assert_eq!(count_text(Mode::Contents, 12, 4), "12 matches in 4 files");
        assert_eq!(count_text(Mode::Names, 3, 3), "3 files");
    }
}
