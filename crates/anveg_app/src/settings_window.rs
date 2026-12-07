//! Settings (⌘,), build plan section 6.8 plus the Phase 2 settings.
//! Changes are saved at once; text fields apply on Enter or when they lose
//! focus.
//!
//! A sidebar of sections on the left and the chosen section on the right.
//! Typing in the search field above the sections shows every matching
//! setting instead, under its section's name.

use anveg_core::config::Settings;
use gpui_cn::prelude::*;
use gpui_cn::{Input, InputEvent, InputState, TitleBar};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, WindowBounds, WindowOptions, div, px, size,
};

use gpui_kit::assets::IconName;

use crate::actions::CloseWindow;
use crate::model::{AppModel, model};
use crate::ui::Colors;

/// A text field bound to a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    ClaudePath,
    DefaultFlags,
    FontFamily,
    FontSize,
    Scrollback,
    IdleMinutes,
    /// Phase 4: a language server command.
    Lsp(&'static str),
    /// Phase 4: extra file types ("tpl=html, jsonl=json").
    FileTypes,
    /// The GitHub OAuth App's client ID (Sign in with GitHub).
    GitHubClientId,
}

/// The languages with a server command in Settings ▸ Editor.
const LSP_LANGUAGES: [(&str, &str); 5] = [
    ("rust", "Rust"),
    ("typescript", "TypeScript / TSX"),
    ("javascript", "JavaScript"),
    ("python", "Python"),
    ("go", "Go"),
];

/// A section of Settings, listed in the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    General,
    Appearance,
    Claude,
    Sessions,
    Terminal,
    Editor,
    Git,
    GitHub,
}

impl Page {
    const ALL: [Page; 8] = [
        Page::General,
        Page::Appearance,
        Page::Claude,
        Page::Sessions,
        Page::Terminal,
        Page::Editor,
        Page::Git,
        Page::GitHub,
    ];

    fn title(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Appearance => "Appearance",
            Page::Claude => "Claude",
            Page::Sessions => "Sessions",
            Page::Terminal => "Terminal",
            Page::Editor => "Editor",
            Page::Git => "Git",
            Page::GitHub => "GitHub",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Page::General => IconName::Settings,
            Page::Appearance => IconName::Palette,
            Page::Claude => IconName::Bot,
            Page::Sessions => IconName::Bell,
            Page::Terminal => IconName::SquareTerminal,
            Page::Editor => IconName::FileCode,
            Page::Git => IconName::GitBranch,
            Page::GitHub => IconName::Github,
        }
    }
}

/// One thing on a page: a setting, a sub-heading, a note, or a custom
/// block (GitHub's sign-in panel). Only settings match a search.
enum Entry {
    Row {
        page: Page,
        label: String,
        help: Option<String>,
        control: AnyElement,
    },
    Heading(Page, &'static str),
    Note(Page, String),
    Block(Page, AnyElement),
}

impl Entry {
    fn page(&self) -> Page {
        match self {
            Entry::Row { page, .. } | Entry::Heading(page, _) | Entry::Note(page, _) | Entry::Block(page, _) => *page,
        }
    }
}

/// Whether every word of `query` is in the label, the help or the page's
/// name, ignoring case.
fn matches_query(query: &str, page: Page, label: &str, help: Option<&str>) -> bool {
    let text = format!("{} {} {}", page.title(), label, help.unwrap_or_default()).to_lowercase();
    query
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

pub struct SettingsWindow {
    model: Entity<AppModel>,
    page: Page,
    search: Entity<InputState>,
    fields: Vec<(Field, Entity<InputState>)>,
    /// A personal access token being pasted (never saved to a file).
    token: Entity<InputState>,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

pub fn open(cx: &mut App) {
    let model = model(cx);
    if let Some(handle) = model.read(cx).settings_window
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(780.), px(620.)),
            cx,
        ))),
        ..TitleBar::window_options(cx)
    };
    match gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title("Settings");
        cx.new(|cx| SettingsWindow::new(window, cx))
    }) {
        Ok((handle, view)) => {
            model.update(cx, |m, _| m.settings_window = Some(handle));
            let model2 = model.clone();
            view.update(cx, |_, cx| {
                cx.on_release(move |_, cx| model2.update(cx, |m, _| m.settings_window = None))
                    .detach();
            });
        }
        Err(error) => tracing::error!(%error, "could not open Settings"),
    }
}

fn field_value(field: Field, s: &Settings) -> String {
    match field {
        Field::ClaudePath => s
            .claude_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        Field::DefaultFlags => s.default_flags.clone(),
        Field::FontFamily => s.terminal.font_family.clone(),
        Field::FontSize => format!("{}", s.terminal.font_size),
        Field::Scrollback => s.terminal.scrollback_lines.to_string(),
        Field::IdleMinutes => s.idle_stop_minutes.to_string(),
        Field::Lsp(lang) => s.lsp_servers.get(lang).cloned().unwrap_or_default(),
        Field::FileTypes => s
            .editor
            .file_types
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", "),
        Field::GitHubClientId => s.github_client_id.clone().unwrap_or_default(),
    }
}

impl SettingsWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = model(cx);
        let settings = model.read(cx).settings.clone();
        let mut fields = Vec::new();
        let mut subscriptions = vec![cx.observe(&model, |_, _, cx| cx.notify())];
        let all = [
            Field::ClaudePath,
            Field::DefaultFlags,
            Field::FontFamily,
            Field::FontSize,
            Field::Scrollback,
            Field::IdleMinutes,
            Field::FileTypes,
            Field::GitHubClientId,
        ]
        .into_iter()
        .chain(LSP_LANGUAGES.iter().map(|(l, _)| Field::Lsp(l)));
        for field in all {
            let value = field_value(field, &settings);
            let placeholder = match field {
                Field::ClaudePath => "Auto-detect on PATH",
                Field::DefaultFlags => "e.g. --permission-mode plan",
                Field::Lsp(_) => "Empty turns it off",
                Field::FileTypes => "e.g. tpl=html, jsonl=json",
                Field::GitHubClientId => "e.g. Ov23li…",
                _ => "",
            };
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            });
            subscriptions.push(
                cx.subscribe_in(&input, window, move |this, _, event, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.apply(field, cx);
                    }
                }),
            );
            fields.push((field, input));
        }
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("ghp_… or github_pat_…")
        });
        subscriptions.push(cx.subscribe_in(&token, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save_token(window, cx);
            }
        }));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        subscriptions.push(cx.subscribe_in(&search, window, |_, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        Self {
            model,
            page: Page::General,
            search,
            fields,
            token,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn input(&self, field: Field) -> Option<&Entity<InputState>> {
        self.fields
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, i)| i)
    }

    fn save_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.token.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        self.model.update(cx, |m, cx| m.sign_in_with_token(&text, cx));
        // The field does not keep the token.
        self.token.update(cx, |s, cx| s.set_value("", window, cx));
    }

    fn github_entries(&mut self, cx: &mut Context<Self>) -> Vec<Entry> {
        let auth = self.model.read(cx).github_auth.clone();
        let mut out = Vec::new();
        match auth {
            crate::model::AuthState::SignedIn { login } => {
                out.push(Entry::Row {
                    page: Page::GitHub,
                    label: "Signed in".into(),
                    help: Some("The token is kept in the macOS Keychain. git uses it for https remotes on github.com.".into()),
                    control: div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().child(if login.is_empty() {
                            "(GitHub unreachable)".to_owned()
                        } else {
                            format!("as {login}")
                        }))
                        .child(
                            Button::new("gh-sign-out")
                                .outline()
                                .size(ButtonSize::Sm)
                                .label("Sign Out")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.model.update(cx, |m, cx| m.sign_out(cx))
                                })),
                        )
                        .into_any_element(),
                });
            }
            _ => {
                out.push(Entry::Block(
                    Page::GitHub,
                    crate::github::sign_in_panel("settings", cx).into_any_element(),
                ));
                out.push(Entry::Row {
                    page: Page::GitHub,
                    label: "Personal access token".into(),
                    help: Some("Classic token with the repo, read:org and workflow scopes, or a fine-grained one. Saved in the Keychain.".into()),
                    control: div()
                        .w(px(260.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().flex_1().min_w_0().child(Input::new(&self.token)))
                        .child(
                            Button::new("gh-save-token")
                                .outline()
                                .size(ButtonSize::Sm)
                                .label("Save")
                                .on_click(cx.listener(|this, _, window, cx| this.save_token(window, cx))),
                        )
                        .into_any_element(),
                });
            }
        }
        out.push(Entry::Row {
            page: Page::GitHub,
            label: "OAuth App client ID".into(),
            help: Some("For Sign in with GitHub: an OAuth App with Device Flow enabled. Not a secret.".into()),
            control: self.text(Field::GitHubClientId),
        });
        out
    }

    /// A few choices side by side, the current one selected.
    fn choice<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        current: T,
        options: &[(T, &'static str)],
        set: fn(&mut Settings, T),
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let mut row = div().flex().items_center().gap_0p5();
        for (value, label) in options.iter().copied() {
            row = row.child(
                Button::new(SharedString::from(format!("{id}-{label}")))
                    .ghost()
                    .size(ButtonSize::Sm)
                    .label(label)
                    .toggled(current == value)
                    .selected(current == value)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.model.update(cx, |m, cx| m.update_settings(cx, |s| set(s, value)))
                    })),
            );
        }
        row
    }

    fn apply(&mut self, field: Field, cx: &mut Context<Self>) {
        let Some(input) = self.input(field) else {
            return;
        };
        let text = input.read(cx).value().trim().to_owned();
        let current = self.model.read(cx).settings.clone();
        if text == field_value(field, &current) {
            return;
        }
        let mut next = current;
        let result: Result<(), String> = match field {
            Field::ClaudePath => {
                next.claude_path = (!text.is_empty()).then(|| text.clone().into());
                Ok(())
            }
            Field::DefaultFlags => shell_words::split(&text)
                .map(|_| next.default_flags = text.clone())
                .map_err(|e| format!("Default flags: {e}")),
            Field::FontFamily => {
                if text.is_empty() {
                    Err("The font family can't be empty.".into())
                } else {
                    next.terminal.font_family = text.clone();
                    Ok(())
                }
            }
            Field::FontSize => match text.parse::<f32>() {
                Ok(v) if (6.0..=72.0).contains(&v) => {
                    next.terminal.font_size = v;
                    Ok(())
                }
                _ => Err("Font size must be a number from 6 to 72.".into()),
            },
            Field::Scrollback => match text.parse::<usize>() {
                Ok(v) if (100..=1_000_000).contains(&v) => {
                    next.terminal.scrollback_lines = v;
                    Ok(())
                }
                _ => Err("Scrollback must be a whole number from 100 to 1,000,000.".into()),
            },
            Field::IdleMinutes => match text.parse::<u32>() {
                Ok(v) if v <= 24 * 60 => {
                    next.idle_stop_minutes = v;
                    Ok(())
                }
                _ => Err("Minutes must be a whole number (0 turns it off).".into()),
            },
            Field::Lsp(lang) => shell_words::split(&text)
                .map(|_| {
                    next.lsp_servers.insert(lang.to_owned(), text.clone());
                })
                .map_err(|e| format!("Language server command: {e}")),
            Field::GitHubClientId => {
                next.github_client_id = (!text.is_empty()).then(|| text.clone());
                Ok(())
            }
            Field::FileTypes => {
                let mut map = std::collections::BTreeMap::new();
                let mut bad = None;
                for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    match part.split_once('=') {
                        Some((k, v)) if !k.trim().is_empty() && !v.trim().is_empty() => {
                            map.insert(
                                k.trim().trim_start_matches('.').to_lowercase(),
                                v.trim().to_lowercase(),
                            );
                        }
                        _ => bad = Some(part.to_owned()),
                    }
                }
                match bad {
                    Some(part) => Err(format!("File types: “{part}” should look like ext=language.")),
                    None => {
                        next.editor.file_types = map;
                        Ok(())
                    }
                }
            }
        };
        match result {
            Ok(()) => {
                self.error = None;
                self.model
                    .update(cx, |m, cx| m.update_settings(cx, |s| *s = next));
            }
            Err(message) => self.error = Some(message.into()),
        }
        cx.notify();
    }

    fn toggle(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings, bool), value: bool) {
        self.model
            .update(cx, |m, cx| m.update_settings(cx, |s| f(s, value)));
    }

    fn switch(
        &self,
        id: &'static str,
        checked: bool,
        f: fn(&mut Settings, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Switch::new(id)
            .checked(checked)
            .on_change(cx.listener(move |this, value: &bool, _, cx| this.toggle(cx, f, *value)))
            .into_any_element()
    }

    fn text(&self, field: Field) -> AnyElement {
        match self.input(field) {
            Some(input) => div().w(px(260.)).child(Input::new(input)).into_any_element(),
            None => div().into_any_element(),
        }
    }
}

impl SettingsWindow {
    /// Every setting, in page order.
    fn entries(&mut self, cx: &mut Context<Self>) -> Vec<Entry> {
        let (s, claude) = {
            let m = self.model.read(cx);
            (m.settings.clone(), m.claude.clone())
        };
        let detected_path = claude
            .as_ref()
            .and_then(|c| c.path.as_ref())
            .map(|p| crate::ui::tilde(p))
            .unwrap_or_else(|| {
                if claude.is_some() {
                    "not found".into()
                } else {
                    "detecting…".into()
                }
            });
        let version = claude
            .as_ref()
            .and_then(|c| c.version.clone())
            .unwrap_or_else(|| "—".into());
        let config_dir = claude
            .as_ref()
            .map(|c| crate::ui::tilde(&c.config_dir))
            .unwrap_or_else(|| "detecting…".into());
        let hooks_on = self.model.read(cx).hooks.is_some();
        let readonly = |text: String| div().max_w(px(260.)).text_sm().truncate().child(text).into_any_element();
        let row = |page: Page, label: &str, help: Option<&str>, control: AnyElement| Entry::Row {
            page,
            label: label.to_owned(),
            help: help.map(str::to_owned),
            control,
        };

        let mut out = vec![
            // General
            row(
                Page::General,
                "Confirm before stopping running sessions",
                Some("On close or quit."),
                self.switch("s-confirm", s.confirm_on_close, |s, v| s.confirm_on_close = v, cx),
            ),
            row(
                Page::General,
                "Resume sessions that were running when I quit",
                None,
                self.switch("s-resume", s.resume_on_launch, |s, v| s.resume_on_launch = v, cx),
            ),
            // Appearance
            row(
                Page::Appearance,
                "Appearance",
                Some("System follows macOS as it switches between light and dark. Terminals, the editor and diffs follow too."),
                {
                    use anveg_core::config::Appearance;
                    self.choice(
                        "appearance",
                        s.appearance,
                        &[
                            (Appearance::System, "System"),
                            (Appearance::Light, "Light"),
                            (Appearance::Dark, "Dark"),
                        ],
                        |s, v| s.appearance = v,
                        cx,
                    )
                    .into_any_element()
                },
            ),
            // Claude
            row(Page::Claude, "Path to claude", Some(&format!("Detected: {detected_path}")), self.text(Field::ClaudePath)),
            row(Page::Claude, "Version", None, readonly(version)),
            row(Page::Claude, "Config directory", None, readonly(config_dir)),
            row(
                Page::Claude,
                "Default extra flags",
                Some("Added to every claude launch. Applies to sessions started afterwards."),
                self.text(Field::DefaultFlags),
            ),
            row(
                Page::Claude,
                "Show non-interactive sessions",
                Some("Sessions from `claude -p` and the Agent SDK."),
                self.switch("s-nonint", s.show_noninteractive, |s, v| s.show_noninteractive = v, cx),
            ),
            row(
                Page::Claude,
                "Context, plan usage, model and effort above sessions",
                Some("Read from Claude Code's status line (your own status line still runs). For sessions started after the change; when off, context use is estimated (≈) from the transcript and plan usage isn't shown."),
                self.switch("s-status-line", s.session_status_line, |s, v| s.session_status_line = v, cx),
            ),
        ];
        if !hooks_on {
            out.push(Entry::Note(
                Page::Claude,
                "Live status is off: anveg-hook was not found next to the app (run `cargo build`, or use the bundled app).".into(),
            ));
        }
        out.extend([
            // Sessions
            row(
                Page::Sessions,
                "Notifications",
                Some("When a session you're not looking at needs input or finishes."),
                self.switch("s-notify", s.notifications, |s, v| s.notifications = v, cx),
            ),
            row(Page::Sessions, "Sound when Claude finishes", Some("A soft low chime at the end of each turn."), {
                use anveg_core::config::FinishSound;
                self.choice(
                    "sound",
                    s.finish_sound,
                    &[
                        (FinishSound::Off, "Off"),
                        (FinishSound::WhenNotLooking, "When away"),
                        (FinishSound::Always, "Always"),
                    ],
                    |s, v| s.finish_sound = v,
                    cx,
                )
                .child(
                    Button::new("sound-preview")
                        .ghost()
                        .size(ButtonSize::Sm)
                        .icon(Icon::from(IconName::Play))
                        .tooltip("Play it")
                        .on_click(|_, _, cx| crate::sound::play_chime(cx)),
                )
                .into_any_element()
            }),
            row(
                Page::Sessions,
                "Stop idle sessions after (minutes)",
                Some("Only hidden, idle sessions. 0 turns it off."),
                self.text(Field::IdleMinutes),
            ),
            row(
                Page::Sessions,
                "Show memory use",
                Some("In each running session's tooltip; sampled every 10 s."),
                self.switch("s-memory", s.show_memory, |s, v| s.show_memory = v, cx),
            ),
            // Terminal
            row(Page::Terminal, "Font family", None, self.text(Field::FontFamily)),
            row(Page::Terminal, "Font size", None, self.text(Field::FontSize)),
            row(
                Page::Terminal,
                "Scrollback lines",
                Some("Applies to terminals started afterwards."),
                self.text(Field::Scrollback),
            ),
            row(
                Page::Terminal,
                "Cursor blink",
                Some("Off saves idle CPU."),
                self.switch("s-blink", s.terminal.cursor_blink, |s, v| s.terminal.cursor_blink = v, cx),
            ),
            row(
                Page::Terminal,
                "Option key acts as Meta",
                None,
                self.switch("s-meta", s.terminal.option_as_meta, |s, v| s.terminal.option_as_meta = v, cx),
            ),
            // Editor
            row(
                Page::Editor,
                "Soft wrap",
                Some("For files opened afterwards; each editor also has a Wrap toggle."),
                self.switch("s-wrap", s.editor.soft_wrap, |s, v| s.editor.soft_wrap = v, cx),
            ),
            row(
                Page::Editor,
                "Save automatically",
                Some("A second after you stop typing, and when you switch tabs, windows or apps, close a file or quit."),
                self.switch("s-autosave", s.editor.autosave, |s, v| s.editor.autosave = v, cx),
            ),
            row(
                Page::Editor,
                "Format on save",
                Some("Uses the file's language server. Runs on ⌘S, not on automatic saves."),
                self.switch("s-fmt", s.editor.format_on_save, |s, v| s.editor.format_on_save = v, cx),
            ),
            row(
                Page::Editor,
                "Extra file types",
                Some("Highlight these extensions as another language."),
                self.text(Field::FileTypes),
            ),
            Entry::Heading(Page::Editor, "Language servers"),
            Entry::Note(
                Page::Editor,
                "Found on your login shell's PATH. A server starts when you open a file in its language and stops 10 minutes after the last one closes.".into(),
            ),
        ]);
        for (lang, label) in LSP_LANGUAGES {
            out.push(row(Page::Editor, label, None, self.text(Field::Lsp(lang))));
        }
        out.extend([
            // Git
            row(
                Page::Git,
                "Update Project",
                Some("How Update Project (git pull) combines remote changes with yours."),
                {
                    use anveg_core::git::PullMode;
                    self.choice(
                        "pull",
                        s.pull_mode,
                        &[
                            (PullMode::FastForwardOnly, "Fast-forward only"),
                            (PullMode::Merge, "Merge"),
                            (PullMode::Rebase, "Rebase"),
                        ],
                        |s, v| s.pull_mode = v,
                        cx,
                    )
                    .into_any_element()
                },
            ),
            row(
                Page::Git,
                "Keep my changes when updating",
                Some("Update Project saves your uncommitted changes, pulls, then puts them back. If they clash with the update, the files show under Conflicts, ready to merge, and a copy stays in Stash. Off: Git refuses to pull over changed files."),
                self.switch("s-autostash", s.pull_autostash, |s, v| s.pull_autostash = v, cx),
            ),
            row(
                Page::Git,
                "Tip for long first lines",
                Some("A grey note under the commit message when its first line is over 72 characters, which GitHub shortens with “…”. It never stops a commit."),
                self.switch("s-subject-hint", s.commit_subject_hint, |s, v| s.commit_subject_hint = v, cx),
            ),
        ]);
        out.extend(self.github_entries(cx));
        out
    }

    fn render_sidebar(&self, searching: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let mut col = div()
            .w(px(200.))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .pt_1()
            .bg(c.sidebar)
            .border_r_1()
            .border_color(c.border)
            .child(div().pb_2().child(Input::new(&self.search).prefix(Icon::from(IconName::Search))));
        for page in Page::ALL {
            let current = !searching && page == self.page;
            col = col.child(
                div()
                    .id(SharedString::from(format!("settings-page-{}", page.title())))
                    .h(px(30.))
                    .px_2()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .cursor_pointer()
                    .when(current, |el| el.bg(c.selected_row).font_weight(gpui_kit::FontWeight::MEDIUM))
                    .when(!current, |el| el.hover(|el| el.bg(c.accent.opacity(0.5))))
                    .child(
                        Icon::from(page.icon())
                            .size_4()
                            .text_color(if current { c.foreground } else { c.muted_foreground }),
                    )
                    .child(page.title())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.page = page;
                        this.search.update(cx, |s, cx| s.set_value("", window, cx));
                        cx.notify();
                    })),
            );
        }
        col.into_any_element()
    }
}

/// A setting's row: label and help on the left, its control on the right.
fn setting_row(label: String, help: Option<String>, control: AnyElement, first: bool, c: &Colors) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_4()
        .px_4()
        .py_2p5()
        .when(!first, |el| el.border_t_1().border_color(c.border))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().text_sm().child(label))
                .when_some(help, |el, h| {
                    el.child(div().text_xs().text_color(c.muted_foreground).child(h))
                }),
        )
        .child(div().flex_shrink_0().max_w(px(300.)).flex().justify_end().child(control))
        .into_any_element()
}

/// Entries laid out: runs of settings grouped in a bordered card, with
/// headings, notes and blocks between them.
fn layout(entries: Vec<Entry>, c: &Colors) -> Vec<AnyElement> {
    let card = |rows: Vec<AnyElement>| {
        div()
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(c.border)
            .bg(c.foreground.opacity(0.025))
            .children(rows)
            .into_any_element()
    };
    let mut out = Vec::new();
    let mut rows: Vec<AnyElement> = Vec::new();
    for entry in entries {
        match entry {
            Entry::Row { label, help, control, .. } => {
                let first = rows.is_empty();
                rows.push(setting_row(label, help, control, first, c));
            }
            other => {
                if !rows.is_empty() {
                    out.push(card(std::mem::take(&mut rows)));
                }
                out.push(match other {
                    Entry::Heading(_, title) => div()
                        .pt_3()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(title)
                        .into_any_element(),
                    Entry::Note(_, text) => div()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(text)
                        .into_any_element(),
                    Entry::Block(_, el) => el,
                    Entry::Row { .. } => div().into_any_element(),
                });
            }
        }
    }
    if !rows.is_empty() {
        out.push(card(rows));
    }
    out
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = Colors::of(cx);
        let query = self.search.read(cx).value().trim().to_owned();
        let searching = !query.is_empty();
        let entries = self.entries(cx);
        let mut body: Vec<AnyElement> = Vec::new();
        if searching {
            // Every matching setting, under its section's name.
            let mut found = false;
            let mut by_page: Vec<(Page, Vec<Entry>)> = Page::ALL.iter().map(|p| (*p, Vec::new())).collect();
            for entry in entries {
                let page = entry.page();
                let hit = match &entry {
                    Entry::Row { label, help, .. } => matches_query(&query, page, label, help.as_deref()),
                    _ => false,
                };
                if hit && let Some((_, list)) = by_page.iter_mut().find(|(p, _)| *p == page) {
                    list.push(entry);
                }
            }
            for (page, list) in by_page {
                if list.is_empty() {
                    continue;
                }
                found = true;
                body.push(
                    div()
                        .pt_2()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(page.title().to_uppercase())
                        .into_any_element(),
                );
                body.extend(layout(list, &c));
            }
            if !found {
                body.push(
                    div()
                        .pt_8()
                        .text_sm()
                        .text_color(c.muted_foreground)
                        .child(format!("No settings match “{query}”."))
                        .into_any_element(),
                );
            }
        } else {
            let page = self.page;
            body.push(div().pb_1().text_xl().child(page.title()).into_any_element());
            body.extend(layout(
                entries.into_iter().filter(|e| e.page() == page).collect(),
                &c,
            ));
        }

        div()
            .id("settings")
            .size_full()
            .flex()
            .flex_col()
            .bg(c.background)
            .text_color(c.foreground)
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .child(TitleBar::new().child(div().text_sm().child("Settings")))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.render_sidebar(searching, cx))
                    .child(
                        div()
                            .id("settings-body")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .px_6()
                            .pt_3()
                            .pb_6()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .when_some(self.error.clone(), |el, e| {
                                el.child(div().text_sm().text_color(c.destructive).child(e))
                            })
                            .children(body),
                    ),
            )
    }
}
