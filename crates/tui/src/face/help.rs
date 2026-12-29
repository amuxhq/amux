//! Every key, on one page that scrolls.

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use crate::text::{self, push};
use crate::theme::Theme;

/// The width of the keys' column.
const KEYS: usize = 24;

pub(super) fn lines(
    leader: char,
    [sandboxes, secrets]: [bool; 2],
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    let leader = format!("ctrl+{leader}");
    let mut rows: Vec<(String, &str)> = [
        ("Home", ""),
        ("j / k, ↑ / ↓", "move; the mouse highlights what it is over"),
        ("g / G", "the first or the last agent"),
        ("enter, click", "open the chat"),
        ("/", "filter by name, agent, folder or device; esc clears"),
        ("n", "new agent: its first prompt, then enter"),
        ("r", "rename, in place"),
        (
            "x",
            "settle (a message resumes it), or delete once settled; asks before cutting work short or deleting",
        ),
        ("p", "pin to the top, or unpin"),
        ("h", "devices"),
        (
            "u",
            "usage: what is left of each subscription, and what the agents used",
        ),
        (
            ",",
            "settings: this device, repositories, chats, usage counts, the account",
        ),
        ("b", "report a problem: mark the screen, write a note"),
        ("q", "quit to the shell; agents keep running"),
        ("", ""),
        ("Chat", ""),
        ("enter", "send; queue while it works; resume an exited agent"),
        ("shift+enter / ctrl+j", "new line"),
        ("ctrl+v", "attach an image or file from the clipboard"),
        (
            "↑ in an empty composer",
            "the last prompt again",
        ),
        (
            "ctrl+x",
            "interrupt: end the turn; the agent stays. In a subagent’s chat, stop the subagent",
        ),
        ("ctrl+c", "clear the draft; twice on nothing quits"),
        (
            "pgup / pgdn, wheel",
            "scroll; ctrl+end (or the ↓ button) jumps to the newest",
        ),
        (
            "click",
            "hints, [Home], a pinned message, a folded line, a subagent, a file or attachment",
        ),
        (
            "shift+drag",
            "select text to copy (option+drag in iTerm2 and Ghostty)",
        ),
        (
            "tab",
            "to the buttons of what is said over the box, then to the tool beside it",
        ),
        (
            "esc",
            "back out one level: a flyover, a field, the pane; never stops the agent",
        ),
        ("", ""),
        ("Overview", ""),
        ("↑ / ↓", "move between the background jobs"),
        ("x", "stop the one marked; asks first"),
        ("", ""),
        ("Asks", ""),
        ("↑ / ↓, tab", "move between the answers and fields"),
        ("digits, letters", "press the answer or offer they are shown beside"),
        ("enter", "the answer the arrows are on, else the expected one"),
        ("esc", "back a step, or the first way to turn it down"),
        ("f", "the whole command or diff, inside the box"),
        ("", ""),
        ("Leader", ""),
    ]
    .into_iter()
    .map(|(key, words)| (key.to_owned(), words))
    .collect();
    // Said only where there are any.
    let pages = [
        (
            sandboxes,
            app_term::SANDBOXES_KEY,
            "sandboxes",
            "sandboxes: what they run on, their repositories and sign-ins",
        ),
        (
            secrets,
            app_term::SECRETS_KEY,
            "secrets",
            "secrets: the keys and passwords agents may ask for",
        ),
    ];
    let pages: Vec<_> = pages.into_iter().filter(|(there, ..)| *there).collect();
    for (_, key, _, words) in &pages {
        if let Some(at) = rows.iter().position(|(key, _)| key == ",") {
            rows.insert(at, (key.to_string(), words));
        }
    }
    // The leader's chords, by their whole keys.
    let chords: [(&str, &str); 12] = [
        ("s", "home"),
        ("n", "new agent, starting from this chat’s settings"),
        ("h", "devices"),
        ("u", "usage"),
        (",", "settings"),
        ("d", "quit to the shell; agents keep running"),
        ("b", "report a problem: mark the screen, write a note"),
        ("o", "the overview of what is in flight"),
        ("r", "review changes; comments go in the draft"),
        ("f", "the files of its folder, to find, read and refer to"),
        (
            "x",
            "settle the agent; asks before cutting work short or ending it for good",
        ),
        ("?", "these keys"),
    ];
    rows.extend(
        chords
            .iter()
            .map(|(key, words)| (format!("{leader} {key}"), *words)),
    );
    for (_, key, name, _) in &pages {
        rows.insert(rows.len() - 1, (format!("{leader} {key}"), name));
    }
    let mut lines = vec![
        Line::from(Span::styled("  Keys", theme.emphasis())),
        Line::default(),
    ];
    // Headings like home's (bold, muted, a hairline to the edge); keys read
    // first as on the hint line, their words faint.
    for (key, words) in rows {
        let mut line = Line::from(Span::raw("  "));
        if words.is_empty() && !key.is_empty() {
            push(
                &mut line,
                &key,
                theme.muted().add_modifier(Modifier::BOLD),
                width,
            );
            push(&mut line, " ", theme.muted(), width);
            let rule = width.saturating_sub(text::line_width(&line) + 2);
            push(&mut line, "─".repeat(rule), theme.hairline(), width);
        } else if !words.is_empty() {
            push(&mut line, format!("{key:<KEYS$}"), theme.emphasis(), width);
            // The words wrap under their own column: cut at the edge, a
            // narrow terminal would lose the end of a rule.
            let room = width.saturating_sub(2 * 2 + KEYS).max(12);
            let mut parts = text::wrap(words, room).into_iter();
            if let Some(first) = parts.next() {
                push(&mut line, first, theme.faint(), width);
            }
            lines.push(line);
            for part in parts {
                let mut more = Line::from(Span::raw(" ".repeat(2 + KEYS)));
                push(&mut more, part, theme.faint(), width);
                lines.push(more);
            }
            continue;
        }
        lines.push(line);
    }
    lines.push(Line::default());
    let mut closes = Line::from(Span::raw("  "));
    push(&mut closes, "j/k", theme.emphasis(), width);
    push(&mut closes, " scroll   ", theme.faint(), width);
    push(&mut closes, "any other key", theme.emphasis(), width);
    push(&mut closes, " closes", theme.faint(), width);
    lines.push(closes);
    lines
}
