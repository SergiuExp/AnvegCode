//! Git blame in an editor's line-number gutter: who last changed each
//! line and how long ago, with a bar whose strength fades with age.
//! Right-click ▸ Show Blame turns it on for that tab. Hovering a label
//! shows the commit; clicking it opens the file's History there.

use anveg_core::git::{Blame, BlameCommit};
use anveg_core::time;
use gpui_kit::base::input::{GutterLabel, GutterLabels};
use gpui_kit::{
    AnyElement, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div, hsla, px,
};

use crate::ui::Colors;

/// The label column, in characters: a ten-character name, a space and
/// the age ("11 mo ago").
pub const WIDTH: usize = 20;
const AUTHOR: usize = 10;

/// Files longer than this get no blame (git takes too long).
pub const MAX_LINES: usize = 20_000;

/// The gutter labels for `blame` (`now` in Unix seconds): the text on
/// the first line of each run of lines from one commit, the bar on all.
pub fn labels(blame: &Blame, now: i64, uncommitted: Hsla) -> GutterLabels {
    let mut previous = None;
    let lines = blame
        .lines
        .iter()
        .map(|&ix| {
            let first = previous != Some(ix);
            previous = Some(ix);
            match blame.commits.get(ix) {
                Some(c) => GutterLabel {
                    text: if first {
                        label_text(c, now).into()
                    } else {
                        SharedString::default()
                    },
                    bar: Some(bar(c, now, uncommitted)),
                },
                None => GutterLabel::default(),
            }
        })
        .collect();
    GutterLabels {
        width: WIDTH,
        lines,
    }
}

/// "Sergiu     3 wk ago", or "Not committed".
pub fn label_text(c: &BlameCommit, now: i64) -> String {
    if c.uncommitted {
        return "Not committed".to_owned();
    }
    let mut author: String = c.author.chars().take(AUTHOR).collect();
    if c.author.chars().count() > AUTHOR {
        author.pop();
        author.push('…');
    }
    format!(
        "{author:<AUTHOR$} {}",
        time::relative(c.time * 1000, now * 1000)
    )
}

/// The age bar: solid for this week's changes, fading over two years.
fn bar(c: &BlameCommit, now: i64, uncommitted: Hsla) -> Hsla {
    if c.uncommitted {
        return uncommitted;
    }
    hsla(0.58, 0.65, 0.55, age_opacity(now - c.time))
}

/// 1.0 up to a week old, down to 0.12 at two years (by the log of the age).
pub fn age_opacity(age_secs: i64) -> f32 {
    const WEEK: f32 = 604_800.0;
    const TWO_YEARS: f32 = 63_072_000.0;
    let age = (age_secs.max(0) as f32).max(WEEK);
    let t = ((age / WEEK).ln() / (TWO_YEARS / WEEK).ln()).clamp(0.0, 1.0);
    1.0 - t * 0.88
}

/// Why blame can't show, for a toast.
pub fn error_text(name: &str, error: &anyhow::Error) -> String {
    let text = format!("{error:#}");
    if text.contains("no such path") {
        format!("No blame: {name} isn't committed yet.")
    } else if text.contains("not a git repository") {
        format!("No blame: {name} is not in a git repository.")
    } else if text.contains("no such ref") || text.contains("bad revision") {
        "No blame: the repository has no commits yet.".to_owned()
    } else {
        format!("Could not get blame: {text}")
    }
}

/// The hover card: hash, author, date and the whole message.
pub fn card(c: &BlameCommit, colors: Colors) -> AnyElement {
    let body = div()
        .w(px(360.))
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.background)
        .shadow_md()
        .text_sm();
    if c.uncommitted {
        return body
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child("Not committed yet"),
            )
            .child(
                div()
                    .text_color(colors.muted_foreground)
                    .child("Changed here or in the working tree."),
            )
            .into_any_element();
    }
    let when = time::local_date_time_label(c.time);
    body.child(
        div()
            .flex()
            .gap_2()
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(SharedString::from(c.author.clone())),
            )
            .child(div().text_color(colors.muted_foreground).child(when)),
    )
    .child(div().child(SharedString::from(message_preview(&c.message))))
    .child(
        div()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(format!("{}  ·  Click to show in History", c.short())),
    )
    .into_any_element()
}

/// The message cut to a dozen lines for the card.
fn message_preview(message: &str) -> String {
    const LINES: usize = 12;
    let lines: Vec<&str> = message.trim_end().lines().collect();
    if lines.len() <= LINES {
        return lines.join("\n");
    }
    format!("{}\n…", lines[..LINES].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(author: &str, age: i64, now: i64) -> BlameCommit {
        BlameCommit {
            sha: "0123456789abcdef0123456789abcdef01234567".into(),
            author: author.into(),
            time: now - age,
            summary: "s".into(),
            message: "s".into(),
            uncommitted: false,
        }
    }

    #[test]
    fn labels_fit_the_column() {
        let now = 2_000_000_000;
        let c = commit("Sergiu", 21 * 86_400, now);
        assert_eq!(label_text(&c, now), "Sergiu     3 wk ago");
        let long = commit("Alexandra Popescu", 400 * 86_400, now);
        assert_eq!(label_text(&long, now), "Alexandra… 1 yr ago");
        assert!(label_text(&long, now).chars().count() <= WIDTH);
        let mut mine = commit("x", 0, now);
        mine.uncommitted = true;
        assert_eq!(label_text(&mine, now), "Not committed");
    }

    #[test]
    fn a_run_of_lines_has_one_label() {
        let now = 2_000_000_000;
        let blame = Blame {
            commits: vec![commit("A", 3600, now), commit("B", 3600, now)],
            lines: vec![0, 0, 1, 0],
        };
        let labels = labels(&blame, now, hsla(0., 0., 0.5, 1.));
        let texts: Vec<&str> = labels.lines.iter().map(|l| l.text.as_ref()).collect();
        assert_eq!(
            texts,
            [
                "A          1 hr ago",
                "",
                "B          1 hr ago",
                "A          1 hr ago"
            ]
        );
        assert!(labels.lines.iter().all(|l| l.bar.is_some()));
    }

    #[test]
    fn bars_fade_with_age() {
        assert_eq!(age_opacity(3600), 1.0);
        assert!(age_opacity(30 * 86_400) < 1.0);
        assert!(age_opacity(365 * 86_400) < age_opacity(30 * 86_400));
        assert!((age_opacity(10 * 365 * 86_400) - 0.12).abs() < 1e-4);
    }

    #[test]
    fn long_messages_are_cut() {
        let message = (1..=20)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let preview = message_preview(&message);
        assert!(preview.starts_with("1\n2") && preview.ends_with("12\n…"));
    }
}
