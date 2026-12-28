//! One open chat as the core hands it: a top line naming the agent and
//! where it stands, its rows laid out from where the reader is, and the
//! composer boxed with the model and mode on its bottom edge, or the
//! question the agent asks in its place.
//!
//! Where the reader is in the rows is the face's to keep, since it is a
//! matter of lines; the core hears where that is, and moves it only to the
//! newest row or to a row it was asked to go to.

use std::collections::HashSet;

use app_core::asks::AsksView;
use app_core::composer::ComposerView;
use app_core::feed::{FeedAct, Spot as Reading};
use app_core::kit::ChatId;
use app_core::{
    Act, AgentExit, ChatPane, ChatProblem, ControlsSummary, FieldId, Lands, Tool, Underway,
};
use app_term::{ChatAt, Code, Go, Key, Keys, TermIntent, TermScreen};
use ratatui::Frame as Paint;
use ratatui::layout::{Rect, Size};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ui_state::Composer;

use super::layout::{Anchor, Block, Frame, Laid, Rows};
use super::select::{self, FeedDrawn, On, Selection};
use super::{Click, Face, Out, Spot};
use crate::chat::composer::QueueEntry;
use crate::chat::draw::{ROUNDED, framed, marked_edge_in};
use crate::chat::feed::{self, FeedHit};
use crate::chat::selection::{Point, ScreenCells};
use crate::chat::words;
use crate::text::{self, push};
use crate::theme::Theme;

/// The overview beside the chat: about a third of the terminal, within
/// these widths.
const PANE_MIN: usize = 36;
const PANE_MAX: usize = 56;
/// The narrowest a tool opens beside the chat.
const TOOL_MIN: usize = 50;
/// The narrowest the chat gets beside the pane; narrower, the pane lies
/// over the feed instead.
const CHAT_MIN: usize = 60;
/// Prompts queued behind the running turn shown above the composer.
const QUEUED_SHOWN: usize = 3;
const MARGIN: usize = 2;

/// Where the reader is in one chat, and what was laid out last.
/// What a feed's blocks are laid out under: width, theme, leader, whether
/// pictures keep a box, and the agent's device.
type LaidEnv = (usize, Theme, char, Option<Size>, String);

#[derive(Debug, Default)]
pub struct ChatFace {
    anchor: Anchor,
    anchor_order: Option<u64>,
    rows: Rows,
    expanded: HashSet<ui_state::Key>,
    prev: Vec<Block>,
    /// What `prev` was laid out under: its blocks are only good again
    /// under the same width, theme, leader, thumbnails and device.
    prev_env: Option<LaidEnv>,
    /// Where the feed was last drawn and what each of its lines is, for a
    /// drag over it.
    pub(super) drawn: FeedDrawn,
    /// The anchor that keeps the feed as last drawn, for a drag to hold it
    /// still.
    held: Option<Anchor>,
    /// The width the message was last wrapped at.
    pub(super) message_width: usize,
    pub(super) review: super::review::ReviewFace,
    /// Lines to move by at the next layout: the wheel and paging arrive
    /// between frames.
    scroll: isize,
    /// The core's marks last acted on.
    to_newest: u64,
    jump: u64,
    /// What the core last heard of where the reader is.
    told: Option<(bool, Option<Reading>)>,
    /// Asked for older rows, until more arrive.
    asked_older: bool,
    /// What the terminal keeps of the ask in front.
    pub(super) ask: super::asks::AskFace,
    /// The waiting message under the pointer, which shows its buttons.
    pub(super) waiting_hover: Option<usize>,
}

impl ChatFace {
    /// Holds the feed where it was last drawn, whatever arrives.
    pub(super) fn hold(&mut self) {
        if let Some(held) = self.held.clone() {
            self.anchor = held;
        }
    }

    /// A turn's work clicked open or shut. Opened, its line goes to the
    /// top of the feed so the work is read in under it; the feed follows
    /// again once all of it fits. Shut, the feed stays as it stands.
    pub(super) fn turn_clicked(&mut self, turn: u64) {
        let line = self.rows.rows.iter().find_map(|row| match &row.kind {
            app_core::RowKind::TurnLine(line) if line.turn == turn => Some((&row.id, line.open)),
            app_core::RowKind::EarlierWork { turn: of, open, .. } if *of == turn => {
                Some((&row.id, *open))
            }
            _ => None,
        });
        match line {
            Some((key, false)) => {
                self.anchor = Anchor::Top {
                    key: key.clone(),
                    offset: 0,
                };
            }
            _ => self.hold(),
        }
    }

    /// Back to the newest row, following it.
    pub(crate) fn follow_newest(&mut self, chat: &ChatId, _pane: &ChatPane) -> Vec<Out> {
        self.anchor = Anchor::Bottom;
        self.scroll = 0;
        vec![Act::Feed(chat.clone(), FeedAct::ToNewest).into()]
    }

    /// To the oldest row held; reaching it asks for older ones.
    pub(crate) fn back_to_oldest(&mut self) {
        if let Some(oldest) = self.rows.rows.first() {
            self.anchor = Anchor::Top {
                key: oldest.id.clone(),
                offset: 0,
            };
            self.scroll = 0;
        }
    }

    pub(crate) fn scroll(&mut self, _chat: &ChatId, delta: isize) -> Vec<Out> {
        self.scroll += delta;
        Vec::new()
    }

    /// Level with the core's rows and marks.
    fn level(&mut self, pane: &ChatPane) {
        if !self.rows.rows.is(&pane.rows) {
            if self.rows.rows.len() != pane.rows.len() {
                self.asked_older = false;
            }
            self.rows = Rows::new(&pane.rows, Some(std::mem::take(&mut self.rows)));
        }
        if pane.feed.expanded.len() != self.expanded.len()
            || pane
                .feed
                .expanded
                .iter()
                .any(|key| !self.expanded.contains(key))
        {
            self.expanded = pane.feed.expanded.iter().cloned().collect();
        }
        if pane.feed.to_newest != self.to_newest {
            self.to_newest = pane.feed.to_newest;
            self.anchor = Anchor::Bottom;
            self.scroll = 0;
        }
        if let Some(jump) = &pane.feed.jump
            && jump.number != self.jump
        {
            self.jump = jump.number;
            self.anchor = Anchor::Top {
                key: jump.row.clone(),
                offset: 0,
            };
            self.scroll = 0;
        }
        // A chat opened again goes back to where its reader left it.
        if self.told.is_none()
            && let Some(left) = &pane.feed.left_at.spot
            && self.rows.index(&left.row).is_some()
        {
            self.anchor = Anchor::Top {
                key: left.row.clone(),
                offset: usize::try_from(-left.below).unwrap_or(0),
            };
        }
    }
}

pub(super) fn open(screen: &TermScreen) -> Option<ChatId> {
    app_term::open_chat(screen).cloned()
}

fn feed_act(chat: &ChatId, hit: &FeedHit) -> Option<TermIntent> {
    let act = match hit {
        FeedHit::Run(key) => FeedAct::Run(key.clone()),
        FeedHit::Step(key) => FeedAct::Detail(key.clone()),
        FeedHit::Group(key) => FeedAct::Group(key.clone()),
        FeedHit::Turn(turn) => FeedAct::Turn(*turn),
        FeedHit::Link(url) => FeedAct::Link(url.clone()),
        FeedHit::Attachment(blob) | FeedHit::Thumbnail { blob, .. } => FeedAct::Open(blob.clone()),
        FeedHit::Agent(agent) => {
            let profile = wire::ByteKey::from(chat.profile.clone());
            let open = app_core::fleet::FleetAct::Open(agent.clone());
            return Some(TermIntent::Act(Act::Fleet(profile, open)));
        }
        FeedHit::File(link) => {
            let of = app_core::files::FilesOf::Agent(chat.clone());
            let open = app_core::files::FilesAct::Open {
                link: link.clone(),
                aside: true,
            };
            return Some(TermIntent::Act(Act::Files(of, open)));
        }
        FeedHit::Round { review, text } => {
            let open = app_core::review::ReviewAct::OpenRound {
                sent: review.clone(),
                text: text.clone(),
            };
            return Some(TermIntent::Act(Act::Review(chat.clone(), open)));
        }
    };
    Some(TermIntent::Act(Act::Feed(chat.clone(), act)))
}

/// What the model, effort, permission and mode are, as the composer's
/// bottom edge says them.
fn controls(pane: &ChatPane) -> ControlsSummary {
    let Some(card) = &pane.card else {
        return ControlsSummary::default();
    };
    let runs = &card.runs_on;
    ControlsSummary {
        model: runs
            .models
            .iter()
            .find(|line| line.choice.current)
            .map(|line| line.choice.display_name.clone()),
        effort: runs
            .efforts
            .iter()
            .find(|line| line.choice.current)
            .map(|line| line.choice.value.clone()),
        permission: runs
            .permissions
            .iter()
            .find(|line| line.choice.current && !line.choice.normal)
            .map(|line| line.choice.clone()),
        mode: runs
            .modes
            .iter()
            .find(|line| line.choice.current && !line.choice.normal)
            .map(|line| line.choice.clone()),
    }
}

fn problem_words(problem: &ChatProblem, theme: Theme) -> (String, Style) {
    let away = |host: Option<&str>, away: app_core::AwayReason| {
        let host = host.unwrap_or("its device");
        match away {
            app_core::AwayReason::DeviceSignedOut => {
                format!("{host} away · this device is signed out")
            }
            app_core::AwayReason::DeviceRevoked => format!("{host} unpaired this device"),
            app_core::AwayReason::RelayNeedsPro => {
                format!("{host} away · {}", app_core::FREE_PLAN_AWAY)
            }
            app_core::AwayReason::Offline => format!("{host} away · not current"),
        }
    };
    match problem {
        ChatProblem::ExitedAway {
            exit,
            host,
            away: why,
        } => {
            let away = away(host.as_deref(), *why);
            let words = match words::exit_words(exit) {
                Some(ended) => format!("{ended} · {away}"),
                None => away,
            };
            (words, theme.warning())
        }
        ChatProblem::Exited(exit) => (
            words::exit_words(exit).unwrap_or_default().to_owned(),
            theme.faint(),
        ),
        ChatProblem::HostAway { host, away: why } => (away(host.as_deref(), *why), theme.warning()),
        ChatProblem::Detached { host } => (
            away(host.as_deref(), app_core::AwayReason::Offline),
            theme.warning(),
        ),
        ChatProblem::Reconnecting => ("reconnecting".to_owned(), theme.warning()),
        ChatProblem::CatchingUp => ("catching up".to_owned(), theme.faint()),
        ChatProblem::Refreshing => ("refreshing".to_owned(), theme.faint()),
    }
}

/// A click along a laid-out line: the line, the columns it covers (all of
/// them when none), and what it does.
type LineSpot = (usize, Option<(usize, usize)>, Click);

/// Lines laid out, with what clicking along each does, by line.
#[derive(Default)]
struct Lines {
    lines: Vec<Line<'static>>,
    spots: Vec<LineSpot>,
}

impl Lines {
    fn push(&mut self, line: Line<'static>) {
        self.lines.push(line);
    }

    fn spot(&mut self, columns: Option<(usize, usize)>, click: Click) {
        let row = self.lines.len().saturating_sub(1);
        self.spots.push((row, columns, click));
    }

    fn len(&self) -> usize {
        self.lines.len()
    }
}

/// Everything a layout of the rows reads, but where the reader is.
struct Env<'a> {
    rows: &'a Rows,
    expanded: &'a HashSet<ui_state::Key>,
    prev: &'a [Block],
    anchor_order: Option<u64>,
    width: usize,
    height: usize,
    theme: Theme,
    leader: char,
    asking: Option<&'a ui_state::Key>,
    tail: &'a [Line<'static>],
    live: Option<&'a ui_state::Key>,
    live_time: Option<&'a str>,
    thumbnails: Option<Size>,
    agents: &'a app_core::ChatAgents,
    host: &'a str,
}

impl Env<'_> {
    fn frame<'a>(&'a self, anchor: &'a Anchor) -> Frame<'a> {
        Frame {
            anchor,
            expanded: self.expanded,
            width: self.width,
            height: self.height,
            theme: self.theme,
            leader: self.leader,
            rows: self.rows,
            asking: self.asking,
            tail: self.tail,
            live: self.live,
            live_time: self.live_time,
            thumbnails: self.thumbnails,
            agents: self.agents,
            host: Some(self.host),
            prev: self.prev,
            anchor_order: self.anchor_order,
        }
    }
}

pub(super) fn draw(
    face: &mut Face,
    at: &ChatAt,
    paint: &mut Paint<'_>,
    area: Rect,
    footer: Option<Line<'static>>,
    now_ms: i64,
) -> (Vec<Spot>, Vec<Out>) {
    let theme = face.theme();
    let leader = face.leader();
    let thumbnails = face.thumbs.cell();
    let chat = &at.chat;
    let Some(pane) = face.screen.chats.get(chat).cloned() else {
        let line = Line::from(Span::styled("  Opening…", theme.muted()));
        paint.render_widget(Paragraph::new(vec![Line::default(), line]), area);
        return (Vec::new(), Vec::new());
    };
    let full = usize::from(area.width);
    let height = usize::from(area.height);
    if full < 2 * MARGIN + 8 || height < 4 {
        return (Vec::new(), Vec::new());
    }
    let side = at.overview || at.tool.is_some();
    let pane_width = match &at.tool {
        None => (full / 3).clamp(PANE_MIN, PANE_MAX).min(full),
        Some(tool) if tool.full => full,
        Some(_) => TOOL_MIN.max(full / 2).min(full),
    };
    let beside = side && full.saturating_sub(pane_width) >= CHAT_MIN;
    let width = if beside { full - pane_width } else { full };
    let feed_width = if side && pane_width < full {
        full - pane_width
    } else {
        full
    };
    let card = pane.agent.card.as_ref();
    let name = Some(pane.agent.name.as_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("new agent")
        .to_owned();
    let host = card
        .map(|card| card.host.clone())
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "its device".to_owned());
    let summary = controls(&pane);

    // The top: a blank line keeps the header off the terminal's edge.
    let mut top = Lines::default();
    top.push(Line::default());
    // The header runs the whole width, over a pane beside the chat too.
    header(&mut top, &pane, &name, full, theme);
    pairing_banner(&mut top, &face.screen.pages.devices_around, width, theme);
    top.push(Line::default());

    // The bottom, from the top down; its height decides the feed's.
    let mut bottom = Lines::default();
    let composer = &pane.composer;
    let mode = composer.mode.clone();
    if let Some(sign_in) = &composer.sign_in
        && !matches!(mode, Composer::Native { .. } | Composer::Ended)
    {
        for line in words::sign_in_notice(&host, sign_in, width, theme) {
            bottom.push(line);
        }
        bottom.push(Line::default());
    }
    if pane.start.is_some() {
        for line in words::start_unknown_notice(&host, width, theme) {
            bottom.push(line);
        }
        bottom.push(Line::default());
    }
    let needs = &face.screen.frame.needs;
    let chooses = !needs.presses().is_empty();
    if !needs.is_empty() {
        let first = bottom.len();
        let (lines, spots, _) = super::sandboxes::needs(needs, width, theme).into_parts();
        bottom.lines.extend(lines);
        let spots = spots.into_iter();
        bottom
            .spots
            .extend(spots.map(|(row, columns, click)| (first + row, Some(columns), click)));
        bottom.push(Line::default());
    }
    let (picked, steps) = match &face.screen.frame.at {
        app_term::At::Chat(at) => (at.waiting_picked, at.steps),
        _ => (None, None),
    };
    let hover = face.chats.get(chat).and_then(|at| at.waiting_hover);
    let waiting_hint = queue(
        &mut bottom,
        chat,
        composer,
        &host,
        (picked, hover),
        width,
        theme,
    );
    let mut cursor = None;
    let field = face.screen.frame.field.clone();
    let keys = face.screen.frame.keys.clone();
    let hint: Vec<(String, String)>;
    // The pane with the keys, named ahead of its keys.
    let mut label: Option<&str> = None;
    let ask_shown = pane
        .asks
        .as_ref()
        .filter(|asks| super::asks::boxed(&asks.card));
    if ask_shown.is_none() {
        face.page = None;
    }
    let stopping = pane.card.as_ref().and_then(|card| card.stopping.clone());
    if let Some(asked) = stopping {
        // Stopping cannot be had back, so it is asked first, in the place
        // the message would be written.
        let words = match &asked.job {
            Some(job) => format!("Stop {job}? The agent keeps running."),
            None => format!("Stop {name}? Its parent carries on."),
        };
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut line, words, theme.attention(), width);
        bottom.push(line);
        // The answer is a key, said (and clickable) in the keys row below.
        hint = more(&[("enter", "stop"), ("esc", "cancel")], leader);
    } else if let Some(asks) =
        ask_shown.filter(|_| composer.field.is_none() || !composer.has_message())
    {
        cursor = put_ask(&mut bottom, face, chat, asks, &summary, height, width);
        hint = ask_hint(face, asks, composer, &mode, leader);
    } else if let Composer::Native { stop } = &mode {
        let who = card
            .map(|card| card.provider_name.clone())
            .unwrap_or_default();
        for line in words::native_box(&who, stop, &summary, width, theme) {
            bottom.push(line);
        }
        let stops: &[(&str, &str)] = if composer.stop.ready().is_some() {
            &[("ctrl+x", "stop")]
        } else {
            &[]
        };
        hint = more(stops, leader);
    } else if mode == Composer::Ended {
        let who = card
            .map(|card| card.provider_name.clone())
            .unwrap_or_default();
        for line in words::ended_box(&who, &summary, width, theme) {
            bottom.push(line);
        }
        hint = more(&[], leader);
    } else {
        // What is written stays in sight under a question, and goes on
        // being written until Tab turns to that.
        if let Some(asks) = ask_shown {
            let rows = height.saturating_sub(super::compose::COMPOSER_LINES + 2);
            cursor = put_ask(&mut bottom, face, chat, asks, &summary, rows, width);
        }
        if !at.overview
            && let Some(line) = pane
                .card
                .as_ref()
                .and_then(|card| edge_row(card, width, theme))
        {
            bottom.push(line);
            bottom.spot(None, Face::go(Go::Overview));
        }
        commands(&mut bottom, composer, width, theme);
        // The settings flyover rises from the box, against its right end.
        if let Some(flyover) = face.screen.frame.flyover.clone() {
            let drawn = super::flyover::draw(face, &flyover, width - 2 * MARGIN, theme);
            let wide = drawn.lines.iter().map(text::line_width).max().unwrap_or(0);
            let left = width.saturating_sub(MARGIN + wide);
            for (line, click) in drawn.lines.into_iter().zip(drawn.clicks) {
                let mut placed = Line::from(Span::raw(" ".repeat(left)));
                placed.spans.extend(line.spans);
                bottom.push(placed);
                if let Some(click) = click {
                    bottom.spot(Some((left, left + wide)), click);
                }
            }
        }
        let id = FieldId::Message(chat.clone());
        face.chats.entry(chat.clone()).or_default().message_width =
            width.saturating_sub(2 * MARGIN + 4).max(1);
        let empty = super::field::Editor::default();
        let editor = face.editor(&id).unwrap_or(&empty);
        let has_keys = field.as_ref() == Some(&id);
        let focused = has_keys || matches!(keys, Keys::Chat(_));
        let editor_width = width.saturating_sub(2 * MARGIN + 4).max(1);
        let (mut body, (row, col)) = super::compose::editor_lines(
            editor,
            &composer.chips,
            &format!("Message {name}"),
            editor_width,
            theme,
        );
        // The box already says where to type, so the edge mark becomes a
        // prompt.
        for (i, line) in body.iter_mut().enumerate() {
            if let Some(first) = line.spans.first_mut() {
                *first = Span::styled(if i == 0 { "› " } else { "  " }, theme.muted());
            }
        }
        let skip = (row + 1).saturating_sub(super::compose::COMPOSER_LINES);
        // Review drafts go with the whole message. Keep them above the
        // editable rows even when a long message scrolls.
        let mut rows = Vec::new();
        let chip = composer
            .comments
            .as_ref()
            .and_then(|chip| review_chip(&mut rows, chip, editor_width, theme));
        let first_editor_row = 1 + rows.len();
        rows.extend(
            body.into_iter()
                .skip(skip)
                .take(super::compose::COMPOSER_LINES),
        );
        let unguarded = summary
            .permission
            .as_ref()
            .is_some_and(|permission| permission.never_asks);
        // Holding the keys, the box's edge is grey; otherwise it recedes
        // to a hairline. An agent that acts without asking keeps it in the
        // warning ink either way.
        let edge = if unguarded {
            theme.warning()
        } else if focused {
            theme.muted()
        } else {
            theme.hairline()
        };
        let glyphs = crate::chat::draw::box_glyphs(&summary);
        let (mut lines, _, _) = framed(rows, edge, glyphs, &summary, width, theme);
        let not_done = pane.card.as_ref().and_then(|card| card.not_done.as_ref());
        let title = edge_title(composer, &mode, &host, card, not_done, now_ms, theme);
        if let Some((words, ink)) = title
            && let Some(first) = lines.first_mut()
        {
            *first = marked_edge_in(&words, ink, edge, glyphs, width);
        }
        if has_keys {
            cursor = Some((
                bottom.len() + first_editor_row + row - skip,
                MARGIN + 2 + col,
            ));
        }
        let edges = lines.len().saturating_sub(2);
        for (at, line) in lines.into_iter().enumerate() {
            bottom.push(line);
            // The chip's ✕ asks to discard the drafts; the rest of it opens
            // the review.
            if at == 1
                && let Some((whole, close)) = chip
            {
                let discard = Click::Discard(chat.clone());
                bottom.spot(Some(close), discard);
                bottom.spot(Some(whole), Face::go(Go::Tool(Tool::Review)));
            }
            if (first_editor_row..=edges).contains(&at) {
                let left = area.x + (MARGIN + 4) as u16;
                bottom.spot(
                    None,
                    Click::Caret {
                        chat: chat.clone(),
                        row: skip + at - first_editor_row,
                        left,
                        width: editor_width,
                    },
                );
            }
        }
        hint = match (&keys, waiting_hint) {
            (Keys::Waiting(_), Some(pairs)) => more(pairs, leader),
            (Keys::Needs, _) => more(
                &[("enter", "press"), ("esc", "back to the message")],
                leader,
            ),
            (Keys::Ask(_), _) if let Some(asks) = ask_shown => {
                ask_hint(face, asks, composer, &mode, leader)
            }
            _ if focused => {
                let empty = editor.is_empty();
                let mut pairs = composer_hint(composer, &mode, empty, &pane, steps, leader);
                if ask_shown.is_some() {
                    pairs.insert(0, ("tab".to_owned(), "answer".to_owned()));
                } else if chooses {
                    pairs.insert(0, ("tab".to_owned(), "choose".to_owned()));
                }
                pairs
            }
            (Keys::Tool(_, tool), _) => {
                let full = at.tool.as_ref().is_some_and(|tool| tool.full);
                let pairs = match tool {
                    Tool::Review => super::review::hints(&pane, at, full),
                    _ => super::files::hints(face, chat, tool, full),
                };
                label = Some(match tool {
                    Tool::Review => "Review",
                    _ => "Files",
                });
                let pairs: Vec<(&str, &str)> = pairs
                    .iter()
                    .map(|(key, word)| (key.as_str(), word.as_str()))
                    .collect();
                more(&pairs, leader)
            }
            (Keys::Field(FieldId::ReviewComment(_)), _) => {
                label = Some("Review");
                let full = at.tool.as_ref().is_some_and(|tool| tool.full);
                let pairs = super::review::hints(&pane, at, full);
                let pairs: Vec<(&str, &str)> = pairs
                    .iter()
                    .map(|(key, word)| (key.as_str(), word.as_str()))
                    .collect();
                more(&pairs, leader)
            }
            (Keys::Field(FieldId::ReviewSearch(_)), _) => {
                label = Some("Find");
                more(
                    &[("enter", "go to the first"), ("esc", "back to the diff")],
                    leader,
                )
            }
            (Keys::Overview(_), _) => {
                label = Some("Overview");
                let mut pairs = Vec::new();
                if at.job_picked.is_some() {
                    pairs.push(("x", "stop"));
                    let jobs = pane.card.iter().flat_map(|card| &card.jobs);
                    if jobs.filter(|job| job.stop.ready().is_some()).count() > 1 {
                        pairs.push(("↑↓", "move"));
                    }
                }
                pairs.push(("esc", "back to the message"));
                more(&pairs, leader)
            }
            _ => more(&[], leader),
        };
    }
    // A blank line lets the box breathe above the keys.
    bottom.push(Line::default());
    match footer {
        Some(footer) => bottom.push(footer),
        None => {
            let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
            let frame = &face.screen.frame;
            let hint = match &frame.selected {
                Some(selected) => {
                    if frame.copy_on_select {
                        line.spans.push(Span::styled("copied  ", theme.muted()));
                    }
                    selected_hint(selected)
                }
                None => hint,
            };
            let mut pairs: Vec<(&str, &str)> = hint
                .iter()
                .map(|(key, word)| (key.as_str(), word.as_str()))
                .collect();
            if let Some(label) = label {
                push(
                    &mut line,
                    label,
                    theme.attention().add_modifier(Modifier::BOLD),
                    full,
                );
                push(&mut line, "  ", theme.faint(), full);
            }
            // The way to more keys stands at the right end, where it always is.
            let more = pairs
                .last()
                .filter(|(key, word)| key.starts_with("ctrl+") && *word == "more")
                .copied();
            if more.is_some() {
                pairs.pop();
            }
            let more_width = more.map_or(0, |(key, word)| {
                text::str_width(key) + 1 + text::str_width(word)
            });
            let room = full.saturating_sub(text::line_width(&line) + MARGIN + more_width + 3);
            let drawn = text::push_hints(&mut line, &pairs, room, theme);
            let mut more_at = None;
            if let Some((key, word)) = more {
                let at = full.saturating_sub(MARGIN + more_width);
                text::pad_to(&mut line, at);
                push(&mut line, key, theme.emphasis(), full);
                push(&mut line, format!(" {word}"), theme.faint(), full);
                more_at = hint_key(key).map(|key| ((at, at + more_width), key));
            }
            bottom.push(line);
            for (at, columns) in drawn {
                if let Some(key) = hint_key(pairs[at].0) {
                    bottom.spot(Some(columns), Click::Key(key));
                }
            }
            if let Some((columns, key)) = more_at {
                bottom.spot(Some(columns), Click::Key(key));
            }
        }
    }

    // The rows between them, laid out from where the reader is.
    let feed_top = top.len();
    let feed_height = height.saturating_sub(top.len() + bottom.len());
    let chat_face = face.chats.entry(chat.clone()).or_default();
    chat_face.level(&pane);
    let mut tail = tail(&pane, &host, feed_width, theme);
    let asked = ask_shown.map(|asks| asks.card.item_key.clone());
    let newest = chat_face
        .rows
        .rows
        .iter()
        .rev()
        .find(|row| Some(row.id.as_str()) != asked.as_deref())
        .map(|row| &**row);
    let live = app_core::live_row(composer.activity.as_ref(), newest, &pane.feed.agents.live)
        .filter(|live| {
            chat_face
                .rows
                .index(&live.row)
                .is_some_and(|at| feed::is_step(&chat_face.rows.rows[at]))
        });
    let live_time = live.as_ref().and_then(|live| {
        let activity = composer.activity.as_ref().filter(|_| live.timed)?;
        let ms = (now_ms - activity.since_ms).max(0);
        (ms >= 1_000).then(|| text::duration(ms - ms % 1_000))
    });
    if live.is_none()
        && let Some(activity) = &pane.feed.activity
    {
        tail.push(words::quiet_activity(
            activity,
            &pane.feed.agents.live,
            now_ms,
            feed_width,
            theme,
        ));
        tail.push(Line::default());
    }
    // A plan stays in the feed, as the agent's text, while the box asks.
    let asking = ask_shown
        .filter(|asks| !matches!(asks.card.body, app_core::AskBody::Plan { .. }))
        .map(|asks| asks.card.item_key.clone());
    let mut outs = Vec::new();
    let mut feed_lines: Vec<Line<'static>>;
    // What each feed line holds, where pictures are drawn over them.
    let mut pictures = None;
    let mut feed_spots = Vec::new();
    if chat_face.rows.rows.is_empty() && tail.is_empty() {
        // Caught up and still empty, or still loading: the chat says so
        // rather than standing blank. A message on its way is something.
        let composer = &pane.composer;
        let on_its_way = !composer.queue.is_empty() || !composer.underway.is_empty();
        let words = if pane.feed.loading {
            "Loading…"
        } else if pane.feed.nothing_yet && !on_its_way {
            "Nothing here yet. Write to the agent below to start."
        } else {
            ""
        };
        // Centred, where the eye lands in an empty pane.
        let indent = feed_width.saturating_sub(text::str_width(words)) / 2;
        feed_lines = vec![Line::default(); feed_height / 2];
        feed_lines.push(Line::from(Span::styled(
            format!("{}{words}", " ".repeat(indent)),
            theme.muted(),
        )));
    } else {
        // A drag held past an edge scrolls the feed a line at a time.
        let edge = match &mut face.selection {
            Some(Selection {
                on: On::Feed(at, _),
                edge: Some((way, since)),
                ..
            }) if at == chat && now_ms.saturating_sub(*since) >= select::EDGE_MS => {
                *since = now_ms;
                chat_face.scroll += *way;
                Some(*way)
            }
            _ => None,
        };
        let scroll = std::mem::take(&mut chat_face.scroll);
        // Some protocols draw nothing of a picture wider than its room, so
        // a narrow feed keeps the chip.
        let thumbnails = thumbnails.filter(|_| feed_width >= super::thumbs::LEAST_FEED_WIDTH);
        let laid_env = (feed_width, theme, leader, thumbnails, host.clone());
        if chat_face.prev_env.as_ref() != Some(&laid_env) {
            chat_face.prev.clear();
            chat_face.prev_env = Some(laid_env);
        }
        let env = Env {
            rows: &chat_face.rows,
            expanded: &chat_face.expanded,
            prev: &chat_face.prev,
            anchor_order: chat_face.anchor_order,
            width: feed_width,
            height: feed_height,
            theme,
            leader,
            asking: asking.as_ref(),
            tail: &tail,
            live: live.as_ref().map(|live| &live.row),
            live_time: live_time.as_deref(),
            thumbnails,
            agents: &pane.feed.agents,
            host: &host,
        };
        let mut anchor = chat_face.anchor.clone();
        let mut laid = env.frame(&anchor).layout();
        if scroll != 0 {
            anchor = env.frame(&anchor).scrolled(&laid, scroll);
            laid = env.frame(&anchor).layout();
        }
        let loading = env.rows.loading();
        chat_face.anchor = anchor;
        if laid.at_bottom && !loading {
            chat_face.anchor = Anchor::Bottom;
        }
        chat_face.anchor_order = laid
            .blocks
            .first()
            .map(|block| block.row.order)
            .filter(|_| chat_face.anchor != Anchor::Bottom);
        let places = laid.places();
        if let Some(selection) = &mut face.selection
            && let On::Feed(at, on) = &mut selection.on
            && at == chat
        {
            let mut drawn = places.iter().flatten();
            let end = match edge {
                Some(..0) => drawn.next().map(|(place, line, _)| (place, line, 0)),
                Some(_) => drawn
                    .last()
                    .map(|(place, line, _)| (place, line, usize::MAX)),
                None => None,
            };
            if let Some((place, line, col)) = end {
                on.head = Point {
                    place: *place,
                    line: *line,
                    col,
                };
            }
            if selection.unread {
                selection.unread = false;
                let words = env.frame(&chat_face.anchor).selected_text(on);
                outs.push(TermIntent::Selected(Some(words)).into());
            }
        }
        outs.extend(reading(chat_face, chat, &laid, &pane));
        chat_face.drawn = FeedDrawn {
            rect: Rect::new(
                area.x,
                area.y + feed_top as u16,
                feed_width as u16,
                feed_height as u16,
            ),
            lines: places,
        };
        chat_face.held = laid.held();
        feed_lines = laid.lines.clone();
        if thumbnails.is_some() {
            pictures = Some(laid.hits.clone());
        }
        text::drop_cut_padding(&mut feed_lines);
        for (row, hits) in laid.hits.iter().enumerate().take(feed_lines.len()) {
            for (columns, hit) in hits {
                if let Some(intent) = feed_act(chat, hit) {
                    feed_spots.push((row, *columns, Click::Do(intent)));
                }
            }
        }
        if chat_face.anchor != Anchor::Bottom
            && let Some(last) = feed_lines.len().checked_sub(1)
        {
            // The way back to the newest row sits in the blank line under
            // the feed, never over history.
            let words = if pane.feed.new_activity {
                "↓ new activity · ctrl+end"
            } else {
                "↓ newest · ctrl+end"
            };
            let control = Line::from(Span::styled(words.to_owned(), theme.muted()));
            let control_width = text::line_width(&control);
            let from = feed_width.saturating_sub(control_width + MARGIN);
            feed_lines[last] = text::overlay(&Line::default(), from, control, feed_width);
            feed_spots.retain(|(row, _, _)| *row != last);
            let back = Act::Feed(chat.clone(), FeedAct::ToNewest);
            feed_spots.push((
                last,
                Some((from, from + control_width)),
                Click::Do(TermIntent::Act(back)),
            ));
        }
        chat_face.prev = laid.blocks;
    }
    feed_lines.truncate(feed_height);
    feed_lines.resize_with(feed_height, Line::default);

    // Everything down the screen, then the places on it a click lands on.
    let bottom_top = feed_top + feed_height;
    let mut spots = Vec::new();
    let mut place = |offset: usize,
                     (row, columns, click): (usize, Option<(usize, usize)>, Click),
                     wide: usize| {
        let (from, to) = columns.unwrap_or((0, wide));
        let to = to.min(wide);
        spots.push(Spot {
            area: Rect::new(
                area.x + from as u16,
                area.y + (offset + row) as u16,
                to.saturating_sub(from) as u16,
                1,
            ),
            click,
        });
    };
    for spot in top.spots {
        place(0, spot, full);
    }
    for spot in feed_spots {
        place(feed_top, spot, feed_width);
    }
    // The keys' line runs the whole width, under a pane beside the chat too.
    let keys_row = bottom.lines.len().saturating_sub(1);
    for spot in bottom.spots {
        let wide = if spot.0 == keys_row { full } else { width };
        place(bottom_top, spot, wide);
    }
    let mut lines = top.lines;
    lines.extend(feed_lines);
    lines.extend(bottom.lines);
    paint.render_widget(Paragraph::new(lines), area);
    if let Some(Selection {
        on: On::Feed(at, on),
        ..
    }) = &face.selection
        && at == chat
        && let Some(chat_face) = face.chats.get(chat)
    {
        let rect = chat_face.drawn.rect;
        let buffer = paint.buffer_mut();
        for (row, drawn) in chat_face.drawn.lines.iter().enumerate() {
            let Some((place, line, text)) = drawn else {
                continue;
            };
            let Some((from, to)) = on.columns(*place, *line, *text) else {
                continue;
            };
            let y = rect.y + row as u16;
            for x in from..to.min(usize::from(rect.width)) {
                buffer[(rect.x + x as u16, y)].set_style(theme.selection());
            }
        }
    }
    if let Some(hits) = &pictures {
        let feed = Rect::new(
            area.x,
            area.y + feed_top as u16,
            feed_width as u16,
            feed_height as u16,
        );
        // A tool lying over the feed covers what the pictures would show.
        let covered = side && !beside;
        face.thumbs
            .draw(paint, chat, feed, hits, 0..feed_height, covered, theme);
    }
    if let Some((row, col)) = cursor {
        paint.set_cursor_position(ratatui::layout::Position::new(
            area.x + col.min(width.saturating_sub(1)) as u16,
            area.y + (bottom_top + row) as u16,
        ));
    }
    if side {
        // Beside the chat from the feed's first line down to the line above
        // the keys; over the feed alone when it lies on top.
        let x = area.x + (full - pane_width) as u16;
        let y = area.y + feed_top as u16;
        let bottom_edge = if beside {
            area.y + area.height.saturating_sub(1)
        } else {
            y + feed_height as u16
        };
        let mut rect = Rect::new(x, y, pane_width as u16, bottom_edge.saturating_sub(y));
        paint.render_widget(Clear, rect);
        // A pane beside the chat is set apart by a rule, which brightens
        // while the pane has the keys. A tool at full size needs none.
        if pane_width < full && rect.width > 2 {
            let ink = match keys {
                Keys::Tool(..) | Keys::Overview(_) => theme.muted(),
                _ => theme.hairline(),
            };
            let rule: Vec<Line<'static>> = (0..rect.height)
                .map(|_| Line::from(Span::styled("│", ink)))
                .collect();
            paint.render_widget(Paragraph::new(rule), Rect { width: 1, ..rect });
            rect = Rect {
                x: rect.x + 1,
                width: rect.width - 1,
                ..rect
            };
        }
        let mut over = match &at.tool {
            Some(tool) => {
                face.tool_at = Some((rect, chat.clone(), tool.tool.clone()));
                face.tool_gutters.clear();
                let (spots, said) = super::tools::draw(face, chat, &tool.tool, paint, rect, now_ms);
                outs.extend(said);
                let gutters = std::mem::take(&mut face.tool_gutters);
                face.tool_cells = Some(ScreenCells::capture(paint.buffer_mut(), rect, gutters));
                if let Some(Selection {
                    on: On::Tool(on, cells),
                    ..
                }) = &face.selection
                    && cells.rect == rect
                {
                    on.paint(paint.buffer_mut(), cells, theme.selection());
                }
                spots
            }
            None => super::card::draw(face, chat, paint, rect, now_ms),
        };
        // What lies over the feed is found before the feed under it.
        over.extend(spots);
        spots = over;
    }
    (spots, outs)
}

/// The agent's name, where it works, how the chat stands, and the ways
/// to its changes and home.
fn header(top: &mut Lines, pane: &ChatPane, name: &str, width: usize, theme: Theme) {
    let card = pane.agent.card.as_ref();
    let bar = || Span::styled(" │ ", theme.faint());
    let mut right: Vec<(Vec<Span<'static>>, Option<Click>)> = Vec::new();
    if let Some(problem) = &pane.feed.problem {
        let (words, style) = problem_words(problem, theme);
        right.push((vec![Span::styled(words, style)], None));
    }
    let works = pane.card.as_ref().map(|card| &card.works_in);
    if works.is_some_and(|works| works.reviews) {
        let control = theme.muted();
        let mut spans = vec![Span::styled("[Diff", control)];
        if let Some(totals) = works.and_then(|works| works.changes.as_ref()) {
            let ink = |changed: u32, ink: Style| if changed > 0 { ink } else { theme.faint() };
            spans.push(Span::styled(
                format!(" +{}", totals.added),
                ink(totals.added, theme.ok()),
            ));
            spans.push(Span::styled(
                format!(" −{}", totals.removed),
                ink(totals.removed, theme.error()),
            ));
        }
        spans.push(Span::styled("]", control));
        right.push((spans, Some(Face::go(Go::Tool(Tool::Review)))));
    }
    right.push((
        vec![Span::styled("[Home]", theme.muted())],
        Some(Face::go(Go::Home)),
    ));
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut places = Vec::new();
    for (words, click) in right {
        if !spans.is_empty() {
            spans.push(bar());
        }
        let from: usize = spans
            .iter()
            .map(|span| text::str_width(&span.content))
            .sum();
        let columns: usize = words
            .iter()
            .map(|span| text::str_width(&span.content))
            .sum();
        if let Some(click) = click {
            places.push((from, from + columns, click));
        }
        spans.extend(words);
    }
    let right_width: usize = spans
        .iter()
        .map(|span| text::str_width(&span.content))
        .sum();
    let end = width.saturating_sub(MARGIN);
    let right_at = end.saturating_sub(right_width);
    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
    let room = right_at.saturating_sub(MARGIN);
    push(&mut line, name, theme.bright(), room);
    if let Some(card) = card {
        // Where it works: its branch and its path as the person would
        // write it, and its device when that is not this one.
        let local = pane.card.as_ref().is_some_and(|card| card.works_in.here);
        let mut place = if local {
            text::tilde(&card.folder)
        } else {
            card.folder.clone()
        };
        if let Some(branch) = &card.branch {
            place = format!("{branch} {place}");
        }
        if !local && !card.host.is_empty() {
            place = format!("{place} · {}", card.host);
        }
        if !place.trim().is_empty() && text::line_width(&line) + 6 < room {
            line.spans.push(bar());
            push(&mut line, place, theme.faint(), room);
        }
    }
    let mut clicks = Vec::new();
    if text::line_width(&line) + 2 <= right_at {
        text::pad_to(&mut line, right_at);
        line.spans.extend(spans);
        for (from, to, click) in places {
            clicks.push((right_at + from, right_at + to, click));
        }
    }
    top.push(line);
    for (from, to, click) in clicks {
        top.spot(Some((from, to)), click);
    }
}

/// Incoming pairing asks or failed pairing answers, shown under the chat's
/// header while any wait.
fn pairing_banner(
    top: &mut Lines,
    around: &app_core::devices::DevicesAround,
    width: usize,
    theme: Theme,
) {
    for ask in &around.asks {
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut line, "● ", theme.attention(), width);
        let to = ask
            .other_profile
            .as_ref()
            .map_or_else(String::new, |profile| format!(" with {profile}"));
        let words = if ask.waiting {
            format!("Waiting for {}…", ask.name)
        } else {
            format!("{} asks to pair{to} ({})", ask.name, ask.number)
        };
        let text_from = text::line_width(&line);
        push(&mut line, words, theme.text(), width);
        let text_to = text::line_width(&line);
        let mut spots = vec![((text_from, text_to), Face::go(Go::Devices))];
        for (label, offer) in [
            ("pair", &ask.yes),
            ("not now", &ask.no),
            ("ignore", &ask.ignore),
        ] {
            if let Some(act) = offer.ready() {
                push(&mut line, "  ", theme.muted(), width);
                let from = text::line_width(&line);
                push(&mut line, format!("[{label}]"), theme.attention(), width);
                let to = text::line_width(&line);
                spots.push(((from, to), Click::Do(TermIntent::Act(act.clone()))));
            }
        }
        top.push(line);
        for (columns, click) in spots {
            top.spot(Some(columns), click);
        }
    }
    for failed in &around.failed {
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut line, "● ", theme.warning(), width);
        push(
            &mut line,
            failed.why.words(&failed.name),
            theme.warning(),
            width,
        );
        let mut spot = None;
        if let Some(act) = failed.put_away.ready() {
            push(&mut line, "  ", theme.muted(), width);
            let from = text::line_width(&line);
            push(&mut line, "[ok]", theme.attention(), width);
            let to = text::line_width(&line);
            spot = Some(((from, to), Click::Do(TermIntent::Act(act.clone()))));
        }
        top.push(line);
        if let Some((columns, click)) = spot {
            top.spot(Some(columns), click);
        }
    }
}

/// The running turn's live end, scrolled with the rows: a message on its
/// way while the agent was idle, and how an exited agent ended.
fn tail(pane: &ChatPane, host: &str, width: usize, theme: Theme) -> Vec<Line<'static>> {
    let mut tail = Vec::new();
    for underway in pane.composer.underway.iter() {
        let prompt = &underway.prompt;
        if prompt.lands != Lands::Feed {
            continue;
        }
        let Underway::Sending { waiting } = prompt.underway else {
            continue;
        };
        let when = if waiting {
            format!("waiting for {host}…")
        } else {
            "sending…".to_owned()
        };
        tail.extend(feed::pending_prompt(&prompt.text, &when, width, theme));
    }
    let exit = match &pane.feed.problem {
        Some(ChatProblem::Exited(exit) | ChatProblem::ExitedAway { exit, .. }) => Some(exit),
        _ => None,
    };
    let ended = match exit {
        // Without its words the last turn has closed with them.
        Some(AgentExit::Failed { detail }) => detail.as_deref(),
        exit => exit.and_then(words::exit_words),
    };
    if let Some(words) = ended {
        tail.extend(crate::chat::rows::ended(words, width, theme));
        tail.push(Line::default());
    }
    tail
}

/// Says where the reader is when that moved, and asks for older rows near
/// the oldest.
fn reading(face: &mut ChatFace, chat: &ChatId, laid: &Laid, pane: &ChatPane) -> Vec<Out> {
    let mut outs = Vec::new();
    let newest = face.anchor == Anchor::Bottom;
    let at = laid.blocks.first().map(|block| Reading {
        row: block.key.clone(),
        below: -i32::try_from(laid.top_offset).unwrap_or(0),
    });
    let now = (newest, at);
    if face.told.as_ref() != Some(&now) {
        face.told = Some(now.clone());
        let (newest, at) = now;
        outs.push(Act::Feed(chat.clone(), FeedAct::Reading { newest, at }).into());
    }
    if laid.page && !face.asked_older && pane.feed.older == app_core::kit::Older::Idle {
        face.asked_older = true;
        outs.push(Act::Feed(chat.clone(), FeedAct::Older).into());
    }
    outs
}

/// Messages waiting behind the running turn, and this client's that may
/// not have arrived, one line each with what can be done with them.
///
/// The one the arrows picked, or under the pointer, reads in full and shows
/// its buttons; what its keys do there is returned.
fn queue(
    bottom: &mut Lines,
    chat: &ChatId,
    composer: &ComposerView,
    host: &str,
    (picked, hover): (Option<usize>, Option<usize>),
    width: usize,
    theme: Theme,
) -> Option<&'static [(&'static str, &'static str)]> {
    let mut entries: Vec<(QueueEntry, Vec<app_core::Offer>)> = Vec::new();
    for queued in composer.queue.iter() {
        let offers = vec![queued.send_now.clone(), queued.withdraw.clone()];
        entries.push((QueueEntry::Queued(queued.row.clone()), offers));
    }
    for underway in composer.underway.iter() {
        let prompt = &underway.prompt;
        let text = crate::chat::rows::segments_of(&prompt.text);
        match prompt.underway {
            Underway::MayNotHaveArrived => {
                let offers = vec![underway.resend.clone(), underway.discard.clone()];
                let input_id = prompt.input_id.0.clone();
                entries.push((QueueEntry::Unconfirmed { input_id, text }, offers));
            }
            Underway::Sending { waiting } if prompt.lands == Lands::Queue => {
                let input_id = prompt.input_id.0.clone();
                let waiting = waiting.then(|| host.to_owned());
                let entry = QueueEntry::Sending {
                    input_id,
                    text,
                    waiting,
                };
                entries.push((entry, Vec::new()));
            }
            Underway::Sending { .. } => {}
        }
    }
    if entries.is_empty() {
        return None;
    }
    let hint = picked
        .and_then(|at| entries.get(at))
        .map(|(entry, _)| entry.hint());
    let more = entries.len().saturating_sub(QUEUED_SHOWN);
    for (at, (entry, offers)) in entries.iter().enumerate().skip(more) {
        let lit = picked == Some(at) || hover == Some(at);
        let drawn = feed::queued_line(entry, lit, width, theme);
        bottom.push(drawn.line.clone());
        let shown = offers.iter().filter(|offer| offer.ready().is_some());
        for (columns, offer) in drawn.controls.iter().zip(shown) {
            if let Some(act) = offer.ready() {
                bottom.spot(Some(*columns), Click::Do(TermIntent::Act(act.clone())));
            }
        }
        bottom.spot(None, Click::Waiting(chat.clone(), at));
    }
    if more > 0 {
        bottom.push(Line::from(Span::styled(
            format!("{}+{more} more queued", " ".repeat(feed::WORDS)),
            theme.faint(),
        )));
    }
    hint
}

/// The agent's commands that match what is being written, each a line to
/// click or walk to with the arrows.
fn commands(bottom: &mut Lines, composer: &ComposerView, width: usize, theme: Theme) {
    for offer in composer.commands.iter() {
        let command = &offer.command;
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        let (mark, mark_ink, name_ink, desc_ink) = match offer.lit {
            true => ("› ", theme.attention(), theme.emphasis(), theme.muted()),
            false => ("  ", theme.faint(), theme.text(), theme.faint()),
        };
        push(&mut line, mark, mark_ink, width);
        let sigil = match command.sigil.is_empty() {
            true => "/",
            false => command.sigil.as_str(),
        };
        push(
            &mut line,
            format!("{sigil}{}", command.name),
            name_ink,
            width,
        );
        if !command.description.is_empty() {
            push(&mut line, "  ", theme.faint(), width);
            let room = width.saturating_sub(text::line_width(&line) + MARGIN);
            push(
                &mut line,
                text::ellipsize(text::first_line(&command.description), room),
                desc_ink,
                width,
            );
        }
        bottom.push(line);
        if let Some(act) = offer.pick.ready() {
            bottom.spot(None, Click::Do(TermIntent::Act(act.clone())));
        }
    }
    if !composer.commands.is_empty() {
        bottom.push(Line::default());
    }
}

/// What the composer's top edge says stands in the way of sending, most
/// pressing first.
fn edge_title(
    composer: &ComposerView,
    mode: &Composer,
    host: &str,
    card: Option<&app_core::FleetCard>,
    not_done: Option<&app_core::card::NotDoneView>,
    now_ms: i64,
    theme: Theme,
) -> Option<(String, Style)> {
    if let Some(notice) = &composer.notice {
        return Some((notice_words(notice), theme.error()));
    }
    if let Some(it) = not_done {
        return Some((super::words::not_done_by_agent(it), theme.error()));
    }
    // Enter was pressed while a file was still on its way: the message goes
    // once it is in, and says so.
    if composer.send_once_attached == app_core::Offer::Disabled(app_core::Why::StillAttaching) {
        let names: Vec<String> = composer
            .chips
            .iter()
            .filter(|chip| chip.attaching)
            .map(|chip| {
                crate::chat::rows::chip(&chip.view)
                    .trim_matches(['[', ']'])
                    .split(" · ")
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        let what = match names.as_slice() {
            [one] => format!("{one} is"),
            _ => "the files are".to_owned(),
        };
        return Some((format!("Sends once {what} attached"), theme.muted()));
    }
    if let Some(card) = card
        && let Some(words) = words::waiting_words(mode, host, card.host_reach)
    {
        return Some((words, theme.faint()));
    }
    if *mode == Composer::Resume {
        return Some(("Enter resumes".to_owned(), theme.muted()));
    }
    let limit = composer.limit.as_ref()?;
    let mut words = "Usage limit reached".to_owned();
    if let Some(at) = limit.resets_at_ms.filter(|at| *at > now_ms) {
        words.push_str(&format!(" · resets {}", crate::chat::resets(at, now_ms)));
    }
    Some((words, theme.warning()))
}

/// Why something was not sent, attached or done, in the words a person
/// reads on the composer's edge.
fn notice_words(notice: &app_core::composer::Notice) -> String {
    use app_core::ClientCommand;
    use app_core::composer::Notice;
    use app_core::message::NotAttachedWhy;
    let list = |offered: &[String]| offered.join(", ");
    match notice {
        Notice::NotSent(refused) => format!("Not sent: {}", super::asks::refusal_words(refused)),
        Notice::NotAttached(file) => match &file.why {
            NotAttachedWhy::TooLarge { limit_mb } => format!(
                "{} is not attached because it is over the {limit_mb} MB limit for attachments.",
                file.name
            ),
            NotAttachedWhy::NoImages => "This agent takes no images.".to_owned(),
            NotAttachedWhy::Failed(why) => format!("{} is not attached: {why}", file.name),
        },
        Notice::AnswerTooLate => {
            "Your answer came too late. The agent is carrying on, and may ask again.".to_owned()
        }
        Notice::NoLongerWaiting => "The agent had already started on it.".to_owned(),
        Notice::NotConfirmed => "The connection dropped before the agent answered.".to_owned(),
        Notice::NoSuchCommand {
            command,
            offered,
            hint,
        } => {
            let name = match command.starts_with('/') {
                true => command.clone(),
                false => format!("/{command}"),
            };
            if let Some(hint) = hint {
                return format!("This agent takes a skill as a mention: type {hint}.");
            }
            let runs: Vec<String> = offered
                .iter()
                .map(|offer| match offer.starts_with(['/', '$']) {
                    true => offer.clone(),
                    false => format!("/{offer}"),
                })
                .collect();
            match runs.is_empty() {
                true => format!("This agent does not run {name} here."),
                false => format!(
                    "This agent does not run {name} here. It runs {}.",
                    runs.join(", ")
                ),
            }
        }
        Notice::NoSuchValue {
            command,
            value,
            offered,
        } => {
            let what = match command {
                ClientCommand::Effort => "effort level",
                _ => "model",
            };
            match offered.is_empty() {
                true => format!("No {what} named {value}."),
                false => format!("No {what} named {value}. It offers {}.", list(offered)),
            }
        }
        Notice::NotRunning(command) => match command {
            ClientCommand::Model => "The model can be changed once the agent runs.",
            ClientCommand::Effort => "The effort can be changed once the agent runs.",
            ClientCommand::Rename => "The agent can be renamed once it runs.",
        }
        .to_owned(),
        Notice::NotRenamed(why) => format!("Not renamed: {why}"),
        Notice::NotRestarted(why) => format!("Not started again: {why}"),
    }
}

/// The row on the composer's box while the overview is shut: what is still
/// in flight in this chat (the task in progress and how many are done, how
/// many jobs run in the background), set apart by space rather than dots,
/// and the key that opens the overview. None when there is nothing to say.
fn edge_row(card: &app_core::card::CardView, width: usize, theme: Theme) -> Option<Line<'static>> {
    // Columns between the groups.
    const GAP: usize = 4;
    // The task's name is the one part that gives way: it shortens, then
    // drops, before anything else does.
    const NAME_MIN: usize = 12;
    let mut name = None;
    let mut groups: Vec<String> = Vec::new();
    if let Some(tasks) = card.tasks.as_ref().filter(|tasks| tasks.done < tasks.total) {
        if !tasks.current.is_empty() {
            name = Some(tasks.current.clone());
        }
        groups.push(format!("{} of {} tasks", tasks.done, tasks.total));
    }
    let jobs = card.jobs.len();
    if jobs > 0 {
        let s = if jobs == 1 { "" } else { "s" };
        groups.push(format!("{jobs} background job{s}"));
    }
    if groups.is_empty() {
        return None;
    }
    groups.push("ctrl+o".to_owned());
    let room = width.saturating_sub(MARGIN);
    let fixed = MARGIN
        + groups
            .iter()
            .map(|words| text::str_width(words))
            .sum::<usize>()
        + GAP * (groups.len() - 1);
    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
    if let Some(name) = name {
        let name_room = room.saturating_sub(fixed + 2);
        if name_room >= NAME_MIN {
            push(
                &mut line,
                text::ellipsize(&name, name_room),
                theme.muted(),
                room,
            );
            push(&mut line, "  ", theme.faint(), room);
        }
    }
    for (i, words) in groups.into_iter().enumerate() {
        if i > 0 {
            push(&mut line, " ".repeat(GAP), theme.faint(), room);
        }
        push(&mut line, words, theme.faint(), room);
    }
    Some(line)
}

/// Add the review above the message if it fits. Click columns include
/// the outer margin, the box side and one space inside it.
fn review_chip(
    rows: &mut Vec<Line<'static>>,
    chip: &app_core::ReviewChip,
    width: usize,
    theme: Theme,
) -> Option<((usize, usize), (usize, usize))> {
    // Past the prompt's column, where the words under it start.
    const AT: usize = MARGIN + 4;
    let words = match chip.comments {
        1 => "[review · 1 comment ".to_owned(),
        n => format!("[review · {n} comments "),
    };
    let mut line = Line::from(Span::raw("  "));
    line.spans.push(Span::styled(words, theme.chip_raised()));
    let close = AT + text::line_width(&line) - 2;
    line.spans.push(Span::styled("✕]", theme.chip_raised()));
    let len = text::line_width(&line);
    if len > width {
        return None;
    }
    if chip.moved {
        push(&mut line, " written on older code", theme.faint(), width);
    }
    rows.push(line);
    Some(((AT, AT + len), (close, close + 1)))
}

/// The keys under the composer, few enough to read at a glance and ending
/// with the way to more.
fn composer_hint(
    composer: &ComposerView,
    mode: &Composer,
    empty: bool,
    pane: &ChatPane,
    steps: Option<app_term::Steps>,
    leader: char,
) -> Vec<(String, String)> {
    let working = composer.activity.is_some();
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    match mode {
        Composer::Send => {
            if working {
                pairs.push(("enter", "queue"));
                pairs.push(("ctrl+x", "interrupt"));
            } else if !empty && !crate::terminal::shift_enter_reported() {
                // Shift+Enter is the newline everyone expects; where the
                // terminal cannot tell it from Enter, say the key that
                // works.
                pairs.push(("ctrl+j", "newline"));
            }
            let next = pane.card.as_ref().map(|card| &card.runs_on.next);
            if next.is_some_and(|next| next.ready().is_some()) {
                pairs.push(match steps {
                    Some(app_term::Steps::Mode) => ("shift+tab", "mode"),
                    _ => ("shift+tab", "permission"),
                });
            }
        }
        Composer::Resume => pairs.push(("enter", "resume")),
        Composer::Waiting(_) => {
            use app_core::AwayReason;
            let until = match &pane.feed.problem {
                Some(ChatProblem::HostAway { away, .. }) => match away {
                    AwayReason::DeviceSignedOut => "can’t send until this device signs in",
                    AwayReason::DeviceRevoked => "can’t send until you pair again",
                    AwayReason::Offline | AwayReason::RelayNeedsPro => {
                        "can’t send until its device is back"
                    }
                },
                Some(ChatProblem::Detached { .. }) => "can’t send until its device is back",
                Some(ChatProblem::Reconnecting) => "can’t send until amux is back",
                Some(ChatProblem::CatchingUp) => "can’t send until caught up",
                _ => "can’t send yet",
            };
            return vec![("enter".to_owned(), until.to_owned())];
        }
        Composer::Native { .. } | Composer::Ended => {}
    }
    more(&pairs, leader)
}

/// The keys for words selected: those the core offers for them, and the
/// way to let them go.
fn selected_hint(selected: &app_term::Selected) -> Vec<(String, String)> {
    let pairs = [
        ("r", "reply", selected.quote.ready().is_some()),
        ("c", "copy", selected.copy.ready().is_some()),
        ("esc", "clear", true),
    ];
    pairs
        .into_iter()
        .filter(|(_, _, shown)| *shown)
        .map(|(key, word, _)| (key.to_owned(), word.to_owned()))
        .collect()
}

fn more(pairs: &[(&str, &str)], leader: char) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = pairs
        .iter()
        .map(|(key, word)| ((*key).to_owned(), (*word).to_owned()))
        .collect();
    out.push((format!("ctrl+{leader}"), "more".to_owned()));
    out
}

/// The key a hint names, as a click presses it.
fn hint_key(name: &str) -> Option<Key> {
    let (ctrl, name) = match name.split_once('+') {
        Some(("ctrl", name)) => (true, name),
        Some(("shift", "tab")) => return Some(Key::plain(Code::BackTab)),
        Some(_) => return None,
        None => (false, name),
    };
    let code = match name {
        "enter" => Code::Enter,
        "esc" => Code::Esc,
        "end" => Code::End,
        "tab" => Code::Tab,
        name if name.chars().count() == 1 => Code::Char(name.chars().next()?),
        _ => return None,
    };
    Some(Key {
        code,
        ctrl,
        alt: false,
    })
}

/// Puts the question's box under what is there, and says where the caret is
/// when it has a field.
fn put_ask(
    bottom: &mut Lines,
    face: &mut Face,
    chat: &ChatId,
    asks: &AsksView,
    summary: &ControlsSummary,
    rows: usize,
    width: usize,
) -> Option<(usize, usize)> {
    let (lines, cursor) = ask_box(face, chat, asks, summary, rows, bottom.len(), width);
    for (line, spots) in lines {
        bottom.push(line);
        for (columns, click) in spots {
            bottom.spot(Some(columns), click);
        }
    }
    cursor
}

/// The keys of a question that has them.
fn ask_hint(
    face: &Face,
    asks: &AsksView,
    composer: &ComposerView,
    mode: &Composer,
    leader: char,
) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    if face.page.as_ref().is_some_and(|page| page.part.unread) {
        pairs.push(("↓", "read on"));
    } else if asks.by_return.ready().is_some() {
        // In a reply or a form's field, Enter sends what was written.
        let typing = face.walked_field().is_some();
        let enter = if typing { "send" } else { "choose" };
        pairs.push(("enter", enter));
    }
    if asks.back.ready().is_some() {
        pairs.push(("esc", "back"));
    }
    // A subagent's chat takes no messages: Ctrl+X stops the subagent, not a
    // turn.
    if composer.stop.ready().is_some() {
        let stop = match mode {
            Composer::Native { .. } => "stop",
            _ => "interrupt",
        };
        pairs.push(("ctrl+x", stop));
    }
    more(&pairs, leader)
}

type AskLines = Vec<(Line<'static>, Vec<((usize, usize), Click)>)>;

/// Draws the ask inside the box, walked as the face keeps it: on an ask
/// that is new, the arrows start at the answer Enter gives (the refusal,
/// where approving must be deliberate), and a field that opens is walked
/// to.
fn draw_ask(
    face: &mut Face,
    chat: &ChatId,
    asks: &AsksView,
    rows: usize,
    width: usize,
) -> super::asks::Drawn {
    let of = super::PageOf::Ask(chat.clone(), asks.card.key.clone());
    let idle = face.screen.frame.keys != Keys::Ask(chat.clone());
    let fresh = face.page.as_ref().map(|page| &page.of) != Some(&of);
    if fresh {
        face.page = Some(super::PageAt {
            of,
            stops: Vec::new(),
            walks: super::doc::Walks::default(),
            walk: None,
            walked: false,
            top: 0,
            // Whoever gives a key sees first what it is for.
            part: super::Part {
                reads: asks.key.is_some(),
                ..super::Part::default()
            },
            keys: Vec::new(),
        });
    }
    // Each step of a question starts again where an ask starts, not on the
    // place the last step was left at. Reset the ask face for a new ask before
    // recording its step, or the first draw's `face.ask(...)` wipes `step` and
    // makes the next frame think the question stepped back to the first stop.
    let step = (asks.questions.as_ref()).map(|questions| (questions.step, questions.reviewing));
    let chat_face = face.chats.entry(chat.clone()).or_default();
    chat_face.ask.ask(&asks.card.key);
    let stepped = !fresh && chat_face.ask.step != step;
    chat_face.ask.step = step;
    if stepped && let Some(page) = face.page.as_mut() {
        page.walk = None;
    }
    let theme = face.theme;
    let walk_to = |stops: &[super::doc::Stop], offer: Option<&app_core::Offer>| {
        let act = offer.and_then(|offer| offer.ready())?;
        let intent = TermIntent::Act(act.clone());
        stops
            .iter()
            .position(|stop| *stop == super::doc::Stop::Press(intent.clone()))
    };
    let mut was = face.walked().filter(|_| !fresh && !stepped);
    for _ in 0..2 {
        let fields = super::Fields {
            held: &face.fields,
            walked: face.walked_field().filter(|_| !idle),
            idle,
        };
        let chat_face = face.chats.entry(chat.clone()).or_default();
        let drawn = super::asks::draw(asks, chat, &fields, &mut chat_face.ask, rows, width, theme);
        let stops = drawn.doc.stops();
        let ids: Vec<FieldId> = stops
            .iter()
            .filter_map(|stop| match stop {
                super::doc::Stop::Field(id, _) => Some(id.clone()),
                super::doc::Stop::Press(_) | super::doc::Stop::Row(_) => None,
            })
            .collect();
        let opened = ids
            .iter()
            .position(|id| !chat_face.ask.fields.contains(id) && !fresh);
        chat_face.ask.fields = ids.clone();
        let page = face.page.as_mut().expect("made above");
        page.stops = stops.clone();
        page.keys = drawn.keys.clone();
        if (fresh || stepped) && page.walk.is_none() {
            let main = asks.main.as_ref().map(|main| &main.press);
            let esc = asks.refusals.first().map(|no| &no.press);
            // A question leads with its first option.
            let first = asks.questions.as_ref().and_then(|questions| {
                let each = questions.each.get(usize::try_from(questions.step).ok()?)?;
                each.options.first().map(|option| &option.pick)
            });
            // A link leads with opening it, which is what it asks for.
            let open = asks.link.as_ref().map(|link| &link.open);
            // Questions read over before they go lead with sending them.
            let send = asks
                .questions
                .as_ref()
                .filter(|questions| questions.reviewing);
            let send = send.map(|questions| &questions.send);
            let leads = match asks.card.default_to_no {
                true => vec![esc],
                false => vec![open, main, send, first],
            };
            // An ask with no likely answer (a question, a form) starts on
            // its first option or field.
            let is_field = |stop: &super::doc::Stop| matches!(stop, super::doc::Stop::Field(..));
            // A key that is missing is pasted first, wherever it goes.
            let pastes = asks
                .key
                .as_ref()
                .and_then(|_| stops.iter().position(is_field));
            page.walk = pastes
                .or_else(|| leads.into_iter().find_map(|lead| walk_to(&stops, lead)))
                .or((!stops.is_empty()).then_some(0));
            // A field started on is drawn again, with its caret.
            if let Some(super::doc::Stop::Field(..)) = page.walk.and_then(|at| stops.get(at)) {
                was = page.walk.and_then(|at| stops.get(at)).cloned();
                continue;
            }
        }
        if let Some(at) = opened {
            was = None;
            let id = &ids[at];
            page.walk = stops
                .iter()
                .position(|stop| matches!(stop, super::doc::Stop::Field(field, _) if field == id));
            continue;
        }
        // What was walked to stays walked to as stops come and go before
        // it: picking an option can make the question's tabs pressable.
        let kept = was
            .as_ref()
            .and_then(|was| stops.iter().position(|stop| stop == was));
        page.walk = kept.or(page
            .walk
            .filter(|_| !stops.is_empty())
            .map(|at| at.min(stops.len() - 1)));
        return drawn;
    }
    let fields = super::Fields {
        held: &face.fields,
        walked: face.walked_field().filter(|_| !idle),
        idle,
    };
    let chat_face = face.chats.entry(chat.clone()).or_default();
    super::asks::draw(asks, chat, &fields, &mut chat_face.ask, rows, width, theme)
}

/// The question in the composer's box, its edge in the attention ink, and
/// where the caret is when it has a field.
/// The rows of a chat that are not the ask's words: the header and the
/// blanks around it, the box's two edges, the keys line and the blank
/// above it, and one row of the feed.
const ASK_AROUND: usize = 3 + 2 + 2 + 1;

fn ask_box(
    face: &mut Face,
    chat: &ChatId,
    asks: &AsksView,
    summary: &ControlsSummary,
    rows: usize,
    above: usize,
    width: usize,
) -> (AskLines, Option<(usize, usize)>) {
    let theme = face.theme;
    let inner = width.saturating_sub(2 * MARGIN + 4).max(1);
    let room = rows.saturating_sub(above + ASK_AROUND).max(3);
    let drawn = draw_ask(face, chat, asks, room, inner);
    let walk = face.page.as_ref().and_then(|page| page.walk);
    let walked_row = walk.and_then(|at| drawn.doc.stop_line(at));
    let walked = walk.and_then(|at| face.page.as_ref()?.stops.get(at).cloned());
    let (mut lines, mut spots, mut caret) = drawn.doc.into_parts();
    // A box taller than the room left shows the part with the caret or the
    // line walked to, so the header above and the keys below stay in sight.
    // One that is read shows the part it was read to, until that is in it.
    let mut top = 0;
    let mut part = face.page.as_ref().map(|page| page.part).unwrap_or_default();
    (part.rows, part.unread) = (0, false);
    if lines.len() > room {
        let kept = face.page.as_ref().map_or(0, |page| page.top);
        top = kept.min(lines.len() - room);
        part.rows = room;
        if let Some(row) = caret.map(|(row, _)| row).or(walked_row) {
            part.unread = part.reads && row >= top + room;
            part.reads = part.unread;
            if !part.unread {
                top = top.min(row).max((row + 1).saturating_sub(room));
            }
        }
        lines = lines.drain(top..top + room).collect();
        spots.retain(|(row, _, _)| (top..top + room).contains(row));
        for (row, _, _) in &mut spots {
            *row -= top;
        }
        caret = caret.and_then(|(row, col)| Some((row.checked_sub(top)?, col)));
        caret = caret.filter(|(row, _)| *row < room);
    }
    if let Some(page) = face.page.as_mut() {
        (page.top, page.part) = (top, part);
    }
    let walked_row = walked_row.and_then(|row| row.checked_sub(top));
    // The line walked to is marked where it starts, or, among offers on
    // one line, the one walked to is lit.
    if let Some(row) = walked_row
        && let Some(line) = lines.get_mut(row)
    {
        let leads = line.spans.first().is_some_and(|span| span.content == "  ");
        if leads {
            line.spans[0] = Span::styled("› ", theme.attention());
        } else if let Some(super::doc::Stop::Press(intent)) = &walked
            && let Some((_, (from, to), _)) = spots
                .iter()
                .find(|(at, _, click)| *at == row && *click == Click::Do(intent.clone()))
        {
            text::highlight(
                line,
                *from,
                *to,
                theme
                    .attention()
                    .add_modifier(ratatui::style::Modifier::REVERSED),
            );
        }
    }
    let (lines, _, _) = framed(lines, theme.attention(), &ROUNDED, summary, width, theme);
    let mut out: AskLines = lines.into_iter().map(|line| (line, Vec::new())).collect();
    for (row, (from, to), click) in spots {
        if let Some((_, spots)) = out.get_mut(row + 1) {
            spots.push(((MARGIN + 2 + from, MARGIN + 2 + to), click));
        }
    }
    let cursor = caret.map(|(row, col)| (above + 1 + row, MARGIN + 2 + col));
    (out, cursor)
}
