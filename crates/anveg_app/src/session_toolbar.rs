//! The bar above a Claude session, in three groups:
//! - the session: model · effort, how full the context is (with Compact
//!   beside it once it is filling up), and Stop;
//! - the user's own buttons, then a ⋯ menu with Compact, Rewind, Clear,
//!   less used commands, the buttons that don't fit, and Edit Session
//!   Buttons…;
//! - the plan's usage (5-hour and weekly limits, from Claude Code's status
//!   line), which opens a panel with both.
//!
//! Every button types a slash command (or the button's text) into the
//! session and presses Enter, as if typed.
//!
//! What is usable follows the session's status: everything while Claude
//! waits for the next prompt; only Stop, /btw and buttons marked “Usable
//! while Claude is working” during a turn; only Stop while a permission or
//! question dialog is open (typing would answer it).

use std::time::Duration;

use anveg_core::config::{DocKey, PlanMeter, SessionButton};
use anveg_core::status::{self, ContextUse, LimitWindow, SessionStatus};
use anveg_core::time::{local_reset_label, now_millis, relative, until_label};
use gpui_cn::prelude::*;
use gpui_cn::{DropdownMenu, MenuEntry, MenuItem as CnMenuItem};
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, Context, Focusable as _, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    hsla, px,
};

use crate::model::model;
use crate::project_window::ProjectWindow;
use crate::ui::{Colors, LinesTooltip};
use crate::workspace::{ButtonStyle, Prompt};

/// What the session can take right now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ready {
    /// Waiting for the next prompt: everything works.
    Idle,
    /// Working on a turn: Stop, /btw and “while working” buttons.
    Working,
    /// A dialog is open: only Stop.
    Dialog,
    /// Not running.
    Off,
}

/// The less used commands in the “⋯” menu: (command, label).
const MORE: &[(&str, &str, IconName)] = &[
    ("/context", "Context Usage", IconName::Gauge),
    ("/usage", "Plan Usage", IconName::ChartColumn),
    ("/status", "Status", IconName::Info),
    ("/memory", "Memory (CLAUDE.md)", IconName::Brain),
    ("/init", "Create CLAUDE.md", IconName::FilePen),
    ("/recap", "Recap", IconName::ScrollText),
    ("/export", "Export Conversation", IconName::FileOutput),
    ("/plan", "Plan Mode", IconName::ListChecks),
];

/// The context meter turns amber, then red.
const CONTEXT_WARN: u8 = 70;
const CONTEXT_HIGH: u8 = 85;

/// The plan usage meter turns amber, then red.
const PLAN_WARN: u8 = 80;
const PLAN_HIGH: u8 = 95;

/// What the plan usage panel shows, read when the bar is drawn.
#[derive(Clone)]
struct PlanView {
    five_hour: Option<LimitWindow>,
    seven_day: Option<LimitWindow>,
    /// Some limit was ever reported (a Pro, Max or Ultra plan).
    known: bool,
    updated_ms: i64,
    /// Claude Code is being asked for the numbers right now.
    reading: bool,
    /// This session's estimated cost, in cents.
    cost_cents: Option<u64>,
    /// "Limit reached · resets 3:45pm" while this session is held up.
    limit: Option<String>,
    status_line_on: bool,
    idle: bool,
    now: i64,
    /// Which limit the bar shows.
    meter: PlanMeter,
}

impl PlanView {
    /// What the bar shows: its label and the percent used, if known.
    fn shown(&self) -> (&'static str, Option<u8>) {
        shown_limit(
            self.meter,
            self.five_hour.map(|w| w.used_percentage),
            self.seven_day.map(|w| w.used_percentage),
        )
    }
}

/// The bar's label and percent: the chosen limit, or the fuller of the two.
fn shown_limit(meter: PlanMeter, five: Option<u8>, week: Option<u8>) -> (&'static str, Option<u8>) {
    match meter {
        PlanMeter::FiveHour => ("5h", five),
        PlanMeter::Weekly => ("Week", week),
        PlanMeter::Fuller => match (five, week) {
            (Some(f), Some(w)) if w > f => ("Week", Some(w)),
            (Some(f), _) => ("5h", Some(f)),
            (None, Some(w)) => ("Week", Some(w)),
            (None, None) => ("Usage", None),
        },
    }
}

impl ProjectWindow {
    fn ready(&self, id: &str) -> Ready {
        match self.running.get(id) {
            Some(r) if r.is_live() => match r.status {
                SessionStatus::Idle => Ready::Idle,
                SessionStatus::Working => Ready::Working,
                SessionStatus::NeedsInput => Ready::Dialog,
                SessionStatus::Stopped => Ready::Off,
            },
            _ => Ready::Off,
        }
    }

    /// Type `text` into session `id` and press Enter: typed when it is one
    /// line, pasted when it has several (so its newlines do not send it
    /// early).
    pub fn send_to_session(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        let Some(running) = self.running.get(id).filter(|r| r.is_live()) else {
            return;
        };
        let view = running.view.clone();
        let text = text.to_owned();
        view.update(cx, |v, cx| {
            if text.contains('\n') {
                v.paste_text(text, cx)
            } else {
                v.send_text(text, cx)
            }
        });
        // Claude Code reads a quick Enter right after the text as part of a
        // paste; wait a moment, as for /rename.
        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            view.update(cx, |v, cx| v.send_text("\r", cx));
        })
        .detach();
    }

    /// Send, then put the keyboard in the session (for pickers such as
    /// /model).
    fn send_and_focus(&mut self, id: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.send_to_session(id, text, cx);
        if let Some(r) = self.running.get(id) {
            let handle = r.view.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    /// Esc: interrupts a turn, or dismisses a dialog.
    fn interrupt_session(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = self.running.get(id).filter(|r| r.is_live()) {
            let view = r.view.clone();
            view.update(cx, |v, cx| v.send_text("\u{1b}", cx));
            let handle = view.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    fn ask_clear(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let id = id.to_owned();
        let prompt = Prompt::new(
            "Clear this conversation?",
            "Claude starts over with an empty context (/clear). The conversation so far stays in \
             its transcript and in the session list, so it can still be resumed.",
        )
        .cancel()
        .button("Clear", ButtonStyle::Destructive, move |_, _, cx| {
            let _ = weak.update(cx, |this, cx| this.send_to_session(&id, "/clear", cx));
            Ok(())
        });
        self.show_prompt(prompt, window, cx);
    }

    fn ask_btw(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let id = id.to_owned();
        let prompt = Prompt::new(
            "Ask a side question",
            "Claude answers without adding it to the conversation (/btw). It works while Claude \
             is busy, too.",
        )
        .input("Your question", "")
        .cancel()
        .button("Ask", ButtonStyle::Primary, move |value, _, cx| {
            let question = value.unwrap_or_default().trim().replace('\n', " ");
            if question.is_empty() {
                return Err("Type a question.".into());
            }
            let _ = weak.update(cx, |this, cx| {
                this.send_to_session(&id, &format!("/btw {question}"), cx)
            });
            Ok(())
        });
        self.show_prompt(prompt, window, cx);
    }

    /// The user's buttons with text, in order.
    fn toolbar_buttons(cx: &App) -> Vec<SessionButton> {
        model(cx)
            .read(cx)
            .settings
            .session_buttons
            .iter()
            .filter(|b| !b.text.trim().is_empty())
            .cloned()
            .collect()
    }

    /// Whether Compact sits on the bar: once the context is filling up.
    fn compact_shown(&self, id: &str) -> bool {
        self.session_context(id).is_some_and(|u| u.percent >= CONTEXT_WARN)
    }

    /// How many of the user's buttons fit on the bar of pane `split`, by
    /// its width at the last paint; the rest go in the ⋯ menu. All of
    /// them before the first paint.
    fn buttons_shown(&self, id: &str, split: bool, buttons: &[SessionButton]) -> usize {
        let width = self.toolbar_widths[usize::from(split)].get();
        if width <= 0. {
            return buttons.len();
        }
        let text = |s: &str| s.chars().count() as f32 * 7.2;
        let model = self.session_model(id).unwrap_or_default();
        // Everything else on the bar: model and effort, the context meter,
        // Compact, Stop, ⋯, the separators, the usage meter and padding.
        let fixed = text(&model).max(text("Model")) + 24.
            + 70.
            + 92.
            + if self.compact_shown(id) { 92. } else { 0. }
            + 28.
            + 28.
            + 3. * 12.
            + 112.
            + 16.;
        let mut left = width - fixed;
        let mut shown = 0;
        for b in buttons {
            let need = text(&button_label(b)) + 44.;
            if need > left {
                break;
            }
            left -= need;
            shown += 1;
        }
        shown
    }

    /// The “⋯” menu's rows, built as it opens so their state is current.
    fn more_menu(&self, id: &str, split: bool, this: &gpui_kit::Entity<ProjectWindow>, cx: &App) -> Vec<MenuEntry> {
        let ready = self.ready(id);
        let idle = ready == Ready::Idle;
        let send = |key: &str, label: String, icon: Option<IconName>, command: String, enabled: bool| {
            let this = this.downgrade();
            let id = id.to_owned();
            let mut row = CnMenuItem::new(key.to_owned(), label);
            if let Some(icon) = icon {
                row = row.icon(icon);
            }
            MenuEntry::Item(row.disabled(!enabled).on_select(
                move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.send_and_focus(&id, &command, window, cx));
                },
            ))
        };
        let mut entries = vec![
            send("compact", "Compact   /compact".into(), Some(IconName::FoldVertical), "/compact".into(), idle),
            send("rewind", "Rewind   /rewind".into(), Some(IconName::Rewind), "/rewind".into(), idle),
        ];
        let (weak, id_clear) = (this.downgrade(), id.to_owned());
        entries.push(MenuEntry::Item(
            CnMenuItem::new("clear", "Clear Conversation…   /clear")
                .icon(IconName::BrushCleaning)
                .disabled(!idle)
                .on_select(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.ask_clear(&id_clear, window, cx));
                }),
        ));
        // The user's buttons that don't fit on the bar.
        let buttons = Self::toolbar_buttons(cx);
        let shown = self.buttons_shown(id, split, &buttons);
        if shown < buttons.len() {
            entries.push(MenuEntry::Separator);
            for b in &buttons[shown..] {
                let usable = idle || (ready == Ready::Working && b.while_working);
                entries.push(send(&format!("btn-{}", b.id), button_label(b), None, b.text.clone(), usable));
            }
        }
        entries.push(MenuEntry::Separator);
        entries.extend(MORE.iter().map(|&(command, label, icon)| {
            send(command, format!("{label}   {command}"), Some(icon), command.to_owned(), idle)
        }));
        let (weak, id2) = (this.downgrade(), id.to_owned());
        entries.push(MenuEntry::Item(
            CnMenuItem::new("btw", "Side Question…   /btw")
                .icon(IconName::MessageCircleQuestionMark)
                .disabled(!matches!(ready, Ready::Idle | Ready::Working))
                .on_select(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.ask_btw(&id2, window, cx));
                }),
        ));
        entries.push(MenuEntry::Separator);
        let weak = this.downgrade();
        entries.push(MenuEntry::Item(
            CnMenuItem::new("edit-buttons", "Edit Session Buttons…").icon(IconName::Settings2).on_select(move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.open_doc(DocKey::SessionButtons, window, cx));
            }),
        ));
        entries
    }

    /// The model, as the status line names it, else from the transcript.
    fn session_model(&self, id: &str) -> Option<String> {
        let line = self.running.get(id).and_then(|r| r.line.as_ref());
        line.and_then(|l| l.model_name.clone())
            .or_else(|| {
                self.session(id)
                    .and_then(|s| s.model.as_deref())
                    .map(|m| m.strip_prefix("claude-").unwrap_or(m).to_owned())
            })
    }

    fn session_context(&self, id: &str) -> Option<ContextUse> {
        let line = self.running.get(id).and_then(|r| r.line.as_ref());
        status::context_use(line, self.session(id).and_then(|s| s.context_tokens))
    }

    /// The bar above session `id`'s terminal (`split` for the right pane).
    pub fn render_session_toolbar(&self, id: &str, split: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let ready = self.ready(id);
        let idle = ready == Ready::Idle;
        let line = self.running.get(id).and_then(|r| r.line.clone());
        let pane = if split { "s" } else { "m" };
        let key = |name: &str| SharedString::from(format!("st-{pane}-{name}"));
        let small = |name: &str| Button::new(key(name)).ghost().size(ButtonSize::Sm);

        let model_label = self.session_model(id).unwrap_or_else(|| "Model".into());
        let effort = line.as_ref().and_then(|l| l.effort.clone());
        let effort_tip = match &effort {
            Some(e) => format!("Effort: {e}. Choose how hard Claude thinks (/effort)"),
            None => "Choose how hard Claude thinks (/effort)".to_owned(),
        };

        // The session: model · effort, context, Stop.
        let mut row = div()
            .id(key("bar"))
            .relative()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_0p5()
            .h(px(32.))
            .px_1p5()
            .border_b_1()
            .border_color(c.border)
            .overflow_x_hidden()
            .child(
                small("model")
                    .label(model_label)
                    .tooltip("Choose the model (/model)")
                    .disabled(!idle)
                    .on_click(send_listener(id, "/model", cx)),
            )
            .child(div().text_xs().text_color(c.muted_foreground).child("·"))
            .child(
                small("effort")
                    .label(effort.unwrap_or_else(|| "Effort".into()))
                    .tooltip(effort_tip)
                    .disabled(!idle)
                    .on_click(send_listener(id, "/effort", cx)),
            )
            .child(separator(c.border))
            .child(self.context_meter(id, pane, ready, cx));
        if self.compact_shown(id) {
            row = row.child(
                small("compact")
                    .icon(Icon::from(IconName::FoldVertical))
                    .label("Compact")
                    .tooltip("Summarise the conversation to free context (/compact)")
                    .disabled(!idle)
                    .on_click(send_listener(id, "/compact", cx)),
            );
        }
        let id_stop = id.to_owned();
        row = row.child(
            small("stop")
                .icon(Icon::from(IconName::CircleStop))
                .tooltip(if ready == Ready::Dialog {
                    "Dismiss the dialog (Esc)"
                } else {
                    "Stop Claude (Esc)"
                })
                .disabled(!matches!(ready, Ready::Working | Ready::Dialog))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.interrupt_session(&id_stop, window, cx)
                })),
        );

        // The user's buttons that fit, then ⋯.
        let buttons = Self::toolbar_buttons(cx);
        let shown = self.buttons_shown(id, split, &buttons);
        row = row.child(separator(c.border));
        for b in buttons.iter().take(shown) {
            let usable = idle || (ready == Ready::Working && b.while_working);
            let (id, text) = (id.to_owned(), b.text.clone());
            row = row.child(
                Button::new(SharedString::from(format!("st-{pane}-btn-{}", b.id)))
                    .ghost()
                    .size(ButtonSize::Sm)
                    .icon(Icon::from(IconName::Play))
                    .label(button_label(b))
                    .tooltip(b.text.clone())
                    .disabled(!usable)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.send_and_focus(&id, &text, window, cx)
                    })),
            );
        }
        let folded = buttons.len() - shown;
        let weak = cx.entity().downgrade();
        let id_menu = id.to_owned();
        let menu = &self.session_menus[usize::from(split)];
        row = row.child(
            DropdownMenu::new(key("more"), menu)
                .trigger(
                    Button::new(key("more-trigger"))
                        .ghost()
                        .size(ButtonSize::Sm)
                        .icon(Icon::from(IconName::Ellipsis))
                        .tooltip(if folded > 0 {
                            format!("Compact, Rewind, Clear, {folded} more of your buttons, and other commands")
                        } else {
                            "Compact, Rewind, Clear and other commands".to_owned()
                        }),
                )
                .items(move |_, cx| {
                    let Some(this) = weak.upgrade() else {
                        return Vec::new();
                    };
                    this.read(cx).more_menu(&id_menu, split, &this, cx)
                }),
        );

        // Usage, at the end. The bar's width is measured as it paints, so
        // the buttons can fold when it narrows.
        let width = self.toolbar_widths[usize::from(split)].clone();
        row.child(div().flex_1())
            .child(self.plan_meter(id, pane, ready, cx))
            .child(
                gpui_kit::canvas(
                    move |bounds, window, _| {
                        let w = f32::from(bounds.size.width);
                        if (width.get() - w).abs() > 1. {
                            width.set(w);
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    fn plan_view(&self, id: &str, ready: Ready, cx: &App) -> PlanView {
        let m = model(cx).read(cx);
        let now = now_millis() / 1000;
        let (five_hour, seven_day) = m.plan_usage.current(now);
        PlanView {
            five_hour,
            seven_day,
            known: m.plan_usage.is_known(),
            updated_ms: m.plan_usage.updated_ms,
            reading: m.plan_reading,
            cost_cents: self.running.get(id).and_then(|r| r.line.as_ref()).and_then(|l| l.cost_cents),
            limit: self.limit_label(id, cx),
            status_line_on: m.settings.session_status_line,
            idle: ready == Ready::Idle,
            now,
            meter: m.settings.plan_meter,
        }
    }

    /// “⏲ 5h ▮▮▯ 42%”: the plan limit chosen in the panel (the fuller of
    /// the two by default); a press opens the panel with both, when they
    /// reset, and this session's cost.
    fn plan_meter(&self, id: &str, pane: &'static str, ready: Ready, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let view = self.plan_view(id, ready, cx);
        let (label, shown) = view.shown();
        let hold = self.limit_hold(id, cx);
        let percent = shown.unwrap_or(0);
        let fill = plan_color(percent, &c);
        let width = 36.;
        let mut trigger = Button::new(SharedString::from(format!("st-{pane}-plan")))
            .ghost()
            .size(ButtonSize::Sm)
            .tooltip("Plan usage: 5-hour and weekly limits");
        trigger = if let Some(reset) = hold {
            let amber = plan_color(PLAN_WARN, &c);
            let text = match reset {
                Some(at) => format!("Limit until {}", local_reset_label(at, view.now)),
                None => "Limit reached".to_owned(),
            };
            trigger
                .icon(Icon::from(IconName::Hourglass).text_color(amber))
                .child(div().text_xs().text_color(amber).child(text))
        } else {
            trigger
                .icon(Icon::from(IconName::Gauge))
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(label),
                )
                .children(shown.map(|_| bar(width, percent, fill, c.border)))
                .child(
                    div()
                        .text_xs()
                        .min_w(px(26.))
                        .child(shown.map_or_else(|| "–".to_owned(), |p| format!("{p}%"))),
                )
        };
        let weak = cx.entity().downgrade();
        let weak_content = weak.clone();
        let id = id.to_owned();
        Popover::new(SharedString::from(format!("st-{pane}-plan-panel")))
            .align(gpui_kit::base::Align::End)
            .open(self.usage_panel == Some(pane))
            .on_open_change(move |open, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.usage_panel = open.then_some(pane);
                    if open {
                        model(cx).update(cx, |m, cx| m.read_plan_usage(cx));
                    }
                    cx.notify();
                });
            })
            .trigger(trigger)
            .content(move |_, cx| plan_panel(&view, &id, weak_content, cx))
            .into_any_element()
    }

    /// “▮▮▯ 42%”, with the token counts in its tooltip.
    fn context_meter(&self, id: &str, pane: &str, ready: Ready, cx: &mut Context<Self>) -> AnyElement {
        let c = Colors::of(cx);
        let usage = self.session_context(id);
        let percent = usage.as_ref().map_or(0, |u| u.percent);
        let fill = meter_color(percent, &c);
        let text = match &usage {
            Some(u) if u.estimated => format!("≈{}%", u.percent),
            Some(u) => format!("{}%", u.percent),
            None => "–".to_owned(),
        };
        let tip = context_tooltip(usage.as_ref(), cx);
        let width = 44.;
        div()
            .id(SharedString::from(format!("st-{pane}-context")))
            .flex()
            .items_center()
            .gap_1p5()
            .px_1()
            .text_xs()
            .text_color(if ready == Ready::Off {
                c.muted_foreground
            } else {
                c.foreground
            })
            .child(
                div()
                    .w(px(width))
                    .h(px(6.))
                    .rounded_full()
                    .bg(c.border)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(px(width * f32::from(percent) / 100.))
                            .rounded_full()
                            .bg(fill),
                    ),
            )
            .child(div().min_w(px(30.)).child(text))
            .tooltip(move |_, cx| LinesTooltip::build(tip.clone(), cx))
            .into_any_element()
    }
}

/// A button's label: its own, else the text it sends.
fn button_label(b: &SessionButton) -> String {
    if b.label.trim().is_empty() {
        b.text.clone()
    } else {
        b.label.clone()
    }
}

/// A click handler that sends `command` to session `id`.
fn send_listener(
    id: &str,
    command: &'static str,
    cx: &mut Context<ProjectWindow>,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let id = id.to_owned();
    cx.listener(move |this, _, window, cx| this.send_and_focus(&id, command, window, cx))
}

fn separator(color: Hsla) -> impl IntoElement {
    div().w(px(1.)).h(px(16.)).mx_1().bg(color)
}

fn meter_color(percent: u8, c: &Colors) -> Hsla {
    if percent >= CONTEXT_HIGH {
        c.destructive
    } else if percent >= CONTEXT_WARN {
        hsla(38. / 360., 0.92, 0.50, 1.0)
    } else {
        c.primary
    }
}

fn context_tooltip(usage: Option<&ContextUse>, cx: &App) -> Vec<String> {
    let on = model(cx).read(cx).settings.session_status_line;
    let Some(u) = usage else {
        return vec![
            "Context: not known yet".into(),
            "It shows after Claude's first reply.".into(),
        ];
    };
    let mut lines = vec![format!("Context: {}% used", u.percent)];
    if let (Some(tokens), Some(window)) = (u.tokens, u.window) {
        lines.push(format!("{} of {} tokens", thousands(tokens), thousands(window)));
    }
    if u.estimated {
        lines.push("Estimated from the transcript.".into());
        if !on {
            lines.push("For exact numbers, turn on the status line in Settings.".into());
        }
    }
    lines.push("Compact frees space by summarising the conversation.".into());
    lines
}

fn plan_color(percent: u8, c: &Colors) -> Hsla {
    if percent >= PLAN_HIGH {
        c.destructive
    } else if percent >= PLAN_WARN {
        hsla(38. / 360., 0.92, 0.50, 1.0)
    } else {
        c.primary
    }
}

/// A rounded bar `width` wide, filled to `percent`.
fn bar(width: f32, percent: u8, fill: Hsla, track: Hsla) -> gpui_kit::Div {
    div()
        .w(px(width))
        .h(px(6.))
        .flex_shrink_0()
        .rounded_full()
        .bg(track)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(px(width * f32::from(percent.min(100)) / 100.))
                .rounded_full()
                .bg(fill),
        )
}

/// "$1.23", or "$0.004" → "<$0.01".
fn dollars(cents: u64) -> String {
    if cents == 0 {
        "<$0.01".to_owned()
    } else {
        format!("${}.{:02}", cents / 100, cents % 100)
    }
}

/// The plan usage panel: both limits with when they reset, a reached
/// limit, this session's cost, and Claude Code's own /usage.
fn plan_panel(
    view: &PlanView,
    id: &str,
    window_view: gpui_kit::WeakEntity<ProjectWindow>,
    cx: &App,
) -> AnyElement {
    let c = Colors::of(cx);
    let width = 280.;
    let mut panel = div().w(px(width)).p_1().flex().flex_col().gap_3();
    panel = panel.child(
        div()
            .flex()
            .items_baseline()
            .justify_between()
            .child(div().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).child("Plan usage"))
            .children((view.reading || view.updated_ms > 0).then(|| {
                div().text_xs().text_color(c.muted_foreground).child(if view.reading {
                    "Updating…".to_owned()
                } else {
                    format!("Updated {}", relative(view.updated_ms, view.now * 1000))
                })
            })),
    );
    if let Some(limit) = &view.limit {
        let amber = plan_color(PLAN_WARN, &c);
        panel = panel.child(
            div()
                .flex()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(amber.opacity(0.12))
                .border_1()
                .border_color(amber.opacity(0.4))
                .child(Icon::from(IconName::Hourglass).size_4().text_color(amber))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .text_xs()
                        .child(div().font_weight(gpui_kit::FontWeight::MEDIUM).child(limit.clone()))
                        .child(
                            div()
                                .text_color(c.muted_foreground)
                                .child("New prompts wait until then. Claude Code carries on by itself when the limit resets."),
                        ),
                ),
        );
    }
    let limit_row = |title: &str, window: Option<LimitWindow>| {
        let percent = window.map_or(0, |w| w.used_percentage);
        let fill = plan_color(percent, &c);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_xs()
                    .child(div().font_weight(gpui_kit::FontWeight::MEDIUM).child(title.to_owned()))
                    .child(window.map_or_else(|| "–".to_owned(), |w| format!("{}% used", w.used_percentage))),
            )
            .child(bar(width - 8., percent, fill, c.border))
            .child(div().text_xs().text_color(c.muted_foreground).child(match window {
                Some(w) if w.resets_at == 0 => "Starts with your next message".to_owned(),
                Some(w) => format!(
                    "Resets {} · {}",
                    local_reset_label(w.resets_at, view.now),
                    until_label(w.resets_at, view.now)
                ),
                None => "Not known yet".to_owned(),
            }))
    };
    if view.known {
        panel = panel
            .child(meter_choice(view.meter, &c))
            .child(limit_row("5-hour limit", view.five_hour))
            .child(limit_row("Weekly limit (all models)", view.seven_day));
        panel = panel.child(div().text_xs().text_color(c.muted_foreground).child(
            "One plan for every session, Claude Code elsewhere and claude.ai. Updates after each reply, when a session starts and when you open this.",
        ));
    } else {
        let why = if view.status_line_on {
            "Shows on a Pro, Max or Ultra plan, at the latest after Claude's first reply. With an API key there are no plan limits."
        } else {
            "Turn on “Context, plan usage, model and effort above sessions” in Settings to see the 5-hour and weekly limits here."
        };
        panel = panel.child(div().text_xs().text_color(c.muted_foreground).child(why));
    }
    if let Some(cents) = view.cost_cents {
        panel = panel.child(div().h(px(1.)).bg(c.border)).child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .text_xs()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(div().font_weight(gpui_kit::FontWeight::MEDIUM).child("This session"))
                        .child(format!("≈ {}", dollars(cents))),
                )
                .child(div().text_color(c.muted_foreground).child(if view.known {
                    "What it would cost at API prices; your plan covers it."
                } else {
                    "Estimated at API list prices; your bill may differ."
                })),
        );
    }
    let id = id.to_owned();
    panel
        .child(
            div().flex().justify_end().child(
                Button::new("plan-panel-usage")
                    .outline()
                    .size(ButtonSize::Sm)
                    .label("Details in Claude Code (/usage)")
                    .disabled(!view.idle)
                    .tooltip(if view.idle {
                        "Show Claude Code's own usage screen in this session"
                    } else {
                        "Works while Claude waits for a prompt"
                    })
                    .on_click(move |_, window, cx| {
                        let _ = window_view.update(cx, |this, cx| {
                            this.usage_panel = None;
                            this.send_and_focus(&id, "/usage", window, cx);
                        });
                    }),
            ),
        )
        .into_any_element()
}

/// "On the bar  [Fuller | 5-hour | Weekly]": which limit the meter shows,
/// saved in the settings for every session.
fn meter_choice(current: PlanMeter, c: &Colors) -> AnyElement {
    let mut group = div()
        .flex()
        .items_center()
        .gap_0p5()
        .p_0p5()
        .rounded_md()
        .border_1()
        .border_color(c.border)
        .bg(c.foreground.opacity(0.04));
    for (meter, label, tip) in [
        (PlanMeter::Fuller, "Fuller", "Show whichever limit is fuller"),
        (PlanMeter::FiveHour, "5-hour", "Always show the 5-hour limit"),
        (PlanMeter::Weekly, "Weekly", "Always show the weekly limit"),
    ] {
        let selected = current == meter;
        group = group.child(
            div().rounded(px(4.)).when(selected, |el| el.bg(c.selected_row)).child(
                Button::new(SharedString::from(format!("plan-meter-{label}")))
                    .ghost()
                    .size(ButtonSize::Xs)
                    .label(label)
                    // The pressed state for assistive technology; the
                    // look is the tinted cell around it.
                    .toggled(selected)
                    .tooltip(tip)
                    .on_click(move |_, _, cx| {
                        model(cx).update(cx, |m, cx| m.update_settings(cx, |s| s.plan_meter = meter));
                    }),
            ),
        );
    }
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().text_xs().text_color(c.muted_foreground).child("On the bar"))
        .child(group)
        .into_any_element()
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{PlanMeter, dollars, shown_limit, thousands};

    #[test]
    fn the_bar_shows_the_chosen_limit() {
        assert_eq!(shown_limit(PlanMeter::Fuller, Some(44), Some(59)), ("Week", Some(59)));
        assert_eq!(shown_limit(PlanMeter::Fuller, Some(60), Some(59)), ("5h", Some(60)));
        assert_eq!(shown_limit(PlanMeter::Fuller, Some(59), Some(59)), ("5h", Some(59)));
        assert_eq!(shown_limit(PlanMeter::Fuller, None, Some(20)), ("Week", Some(20)));
        assert_eq!(shown_limit(PlanMeter::Fuller, None, None), ("Usage", None));
        assert_eq!(shown_limit(PlanMeter::FiveHour, Some(44), Some(59)), ("5h", Some(44)));
        assert_eq!(shown_limit(PlanMeter::Weekly, Some(90), Some(59)), ("Week", Some(59)));
        // The chosen limit is not known (it reset): no number, not the other.
        assert_eq!(shown_limit(PlanMeter::FiveHour, None, Some(59)), ("5h", None));
    }

    #[test]
    fn dollars_from_cents() {
        assert_eq!(dollars(0), "<$0.01");
        assert_eq!(dollars(7), "$0.07");
        assert_eq!(dollars(1234), "$12.34");
    }

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(200_000), "200,000");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
