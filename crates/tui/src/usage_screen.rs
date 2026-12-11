//! The Usage screen: what is left of every provider account and what the
//! agents used, and the same of one account. Everything it shows is the
//! fleet's word and the activity the devices last answered with; redeeming
//! a reset asks first, since it cannot be undone.

use std::collections::{HashMap, HashSet};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ui_state::{AgentKey, FleetState};
use ui_view::{
    AccountOn, ActivityBar, ActivityRange, ActivitySummary, ActivityView, AgentUse, LimitStanding,
    LimitView, ProviderPart, ResetRedeemed, ResetView, UsageAccount, UsageView, UsedView,
};
use wire::ByteKey;

use crate::chat::feed::local_time;
use crate::text::{self, push, push_right};
use crate::theme::Theme;

/// The key that opens the screen from home.
pub const USAGE_KEY: char = 'u';

const MARGIN: usize = 2;
/// Where a row's words start: after the focus mark.
const LABEL_COL: usize = MARGIN + 2;
/// The widest the page runs: past it, a name and its figures are too far
/// apart to read as one row.
const WIDEST: usize = 104;
/// The chart is the fewest rows from here up that its marks divide evenly.
const CHART_ROWS: usize = 8;
/// How many lines a list starts with, until the rest are asked for.
const FEW: usize = 5;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// What the app does for the Usage screen.
#[derive(Clone, Debug, PartialEq)]
pub enum UsageEffect {
    /// Ask every device what was used over the range.
    Ask(ActivityRange),
    OpenAgent(AgentKey),
    Redeem {
        account: ByteKey,
        credit: String,
    },
    /// Back to home.
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum List {
    Models,
    Repositories,
    Agents,
}

/// Something on the page the highlight can rest on.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Account(ByteKey),
    /// A reset to redeem, by its place in the account's list.
    Reset(usize),
    Agent(AgentKey),
    /// "Show all": the rest of a list.
    More(List),
}

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Key(KeyEvent),
    Target(Target),
    Range(ActivityRange),
    /// A bar of the chart, whose values the legend shows under the pointer.
    Bar(usize),
    Confirm(bool),
}

/// One line of the page, what it belongs to and what its columns do.
#[derive(Default)]
struct Drawn {
    line: Line<'static>,
    target: Option<Target>,
    spots: Vec<((usize, usize), Hit)>,
}

impl From<Line<'static>> for Drawn {
    fn from(line: Line<'static>) -> Self {
        Drawn {
            line,
            ..Default::default()
        }
    }
}

/// A reset about to be redeemed.
#[derive(Debug)]
struct Confirming {
    account: ByteKey,
    reset: ResetView,
    yes: bool,
}

#[derive(Debug, Default)]
pub struct UsageScreen {
    usage: UsageView,
    range: ActivityRange,
    /// The last answer for each range, kept while a newer one is on its way.
    answers: HashMap<ActivityRange, ActivityView>,
    /// The account whose page this is; None for every account's.
    account: Option<ByteKey>,
    focus: usize,
    /// Where the highlight goes back to when an account's page closes.
    came_from: usize,
    top: usize,
    /// The furthest the last frame could scroll.
    furthest: usize,
    /// A key moved the highlight, so the page scrolls to it.
    reveal: bool,
    whole: HashSet<List>,
    hovered: Option<usize>,
    confirming: Option<Confirming>,
    redeeming: bool,
    outcome: Option<String>,
    spots: Vec<(u16, (u16, u16), Hit)>,
}

impl UsageScreen {
    pub fn new(usage: UsageView) -> UsageScreen {
        UsageScreen {
            usage,
            ..Default::default()
        }
    }

    pub fn range(&self) -> ActivityRange {
        self.range
    }

    /// The limits as they stand now; true when activity answered earlier may
    /// be out of date.
    pub fn read(&mut self, usage: UsageView) -> bool {
        let moved = self.usage.activity_mark != usage.activity_mark;
        self.usage = usage;
        moved
    }

    pub fn answered(&mut self, activity: ActivityView) {
        self.answers.insert(activity.range, activity);
    }

    /// What came of redeeming a reset, or why it could not be asked.
    pub fn redeemed(&mut self, outcome: Result<ResetRedeemed, String>) {
        self.redeeming = false;
        self.outcome = Some(match outcome {
            Ok(ResetRedeemed::Reset) => "Your limits were reset.".to_owned(),
            Ok(ResetRedeemed::NothingToReset) => {
                "Nothing needed resetting, so the reset is kept.".to_owned()
            }
            Ok(ResetRedeemed::NoCredit) => {
                "That reset was already used, or has expired.".to_owned()
            }
            Err(why) => format!("Could not redeem the reset: {why}"),
        });
    }

    fn shown_account(&self) -> Option<&UsageAccount> {
        let key = self.account.as_ref()?;
        self.usage
            .accounts
            .iter()
            .find(|account| account.key == *key)
    }

    /// What was used on the account shown, or by every agent; None until
    /// the first answer.
    fn summary(&self) -> Option<ActivitySummary> {
        let activity = self.answers.get(&self.range)?;
        let Some(key) = &self.account else {
            return Some(activity.all.clone());
        };
        Some(activity.of(key).cloned().unwrap_or_default())
    }

    /// How many of a list's `count` are drawn.
    fn drawn(&self, list: List, count: usize) -> usize {
        if self.whole.contains(&list) {
            count
        } else {
            count.min(FEW)
        }
    }

    fn targets(&self, fleet: &FleetState) -> Vec<Target> {
        let mut targets = Vec::new();
        match self.shown_account() {
            Some(account) => targets.extend((0..account.resets.len()).map(Target::Reset)),
            None => targets.extend(
                self.usage
                    .accounts
                    .iter()
                    .filter(|account| account.signed_in)
                    .map(|account| Target::Account(account.key.clone())),
            ),
        }
        if let Some(summary) = self.summary() {
            let mut more = |list, count: usize| {
                if self.drawn(list, count) < count {
                    targets.push(Target::More(list));
                }
            };
            more(List::Models, summary.models.len());
            more(List::Repositories, summary.repositories.len());
            if self.account.is_some() {
                let count = self.drawn(List::Agents, summary.agents.len());
                targets.extend(
                    summary.agents[..count]
                        .iter()
                        .filter(|agent| opens(agent, fleet))
                        .map(|agent| Target::Agent(agent.agent.clone())),
                );
                if count < summary.agents.len() {
                    targets.push(Target::More(List::Agents));
                }
            }
        }
        targets
    }

    pub fn key(&mut self, key: KeyEvent, fleet: &FleetState) -> Vec<UsageEffect> {
        if let Some(confirming) = &mut self.confirming {
            match key.code {
                KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                    confirming.yes = !confirming.yes;
                }
                KeyCode::Enter => {
                    let yes = confirming.yes;
                    return self.confirm(yes);
                }
                KeyCode::Char('y') => return self.confirm(true),
                KeyCode::Esc | KeyCode::Char('n' | 'q') => self.confirming = None,
                _ => {}
            }
            return Vec::new();
        }
        let targets = self.targets(fleet);
        self.focus = self.focus.min(targets.len().saturating_sub(1));
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | USAGE_KEY) => {
                if self.account.take().is_none() {
                    return vec![UsageEffect::Close];
                }
                self.focus = self.came_from;
                self.turn_page();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                // Past the last thing to highlight the page still scrolls.
                if self.focus + 1 < targets.len() {
                    self.focus += 1;
                    self.reveal = true;
                } else {
                    self.scroll(1);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                // Scrolled past the highlight, the page comes back to it
                // first.
                if self.focus > 0 && self.drew(&targets[self.focus]) {
                    self.focus -= 1;
                    self.reveal = true;
                } else {
                    self.scroll(-1);
                }
            }
            KeyCode::PageDown => self.scroll(10),
            KeyCode::PageUp => self.scroll(-10),
            KeyCode::Home | KeyCode::Char('g') => {
                self.focus = 0;
                self.top = 0;
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.focus = targets.len().saturating_sub(1);
                self.top = self.furthest;
            }
            KeyCode::Left => return self.step_range(-1),
            KeyCode::Right | KeyCode::Tab => return self.step_range(1),
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(target) = targets.get(self.focus) {
                    return self.activate(target.clone());
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Whether the last frame had the target's row in view.
    fn drew(&self, target: &Target) -> bool {
        self.spots
            .iter()
            .any(|(.., hit)| matches!(hit, Hit::Target(held) if held == target))
    }

    fn scroll(&mut self, by: isize) {
        self.top = self.top.saturating_add_signed(by).min(self.furthest);
    }

    fn turn_page(&mut self) {
        self.top = 0;
        self.outcome = None;
        self.hovered = None;
        self.whole.clear();
    }

    fn step_range(&mut self, by: isize) -> Vec<UsageEffect> {
        let at = RANGES
            .iter()
            .position(|range| *range == self.range)
            .unwrap_or(0);
        let next = at.saturating_add_signed(by).min(RANGES.len() - 1);
        self.choose(RANGES[next])
    }

    fn choose(&mut self, range: ActivityRange) -> Vec<UsageEffect> {
        if range == self.range {
            return Vec::new();
        }
        self.range = range;
        self.hovered = None;
        vec![UsageEffect::Ask(range)]
    }

    fn activate(&mut self, target: Target) -> Vec<UsageEffect> {
        match target {
            Target::Account(key) => {
                self.account = Some(key);
                self.came_from = self.focus;
                self.focus = 0;
                self.turn_page();
            }
            Target::Reset(at) => {
                let confirming = self
                    .shown_account()
                    .filter(|account| account.redeem_on.is_some() && !self.redeeming)
                    .and_then(|account| {
                        Some(Confirming {
                            account: account.key.clone(),
                            reset: account.resets.get(at)?.clone(),
                            // It cannot be undone, so Enter alone is not yes.
                            yes: false,
                        })
                    });
                self.confirming = confirming;
            }
            Target::Agent(agent) => return vec![UsageEffect::OpenAgent(agent)],
            Target::More(list) => {
                self.whole.insert(list);
            }
        }
        Vec::new()
    }

    fn confirm(&mut self, yes: bool) -> Vec<UsageEffect> {
        let Some(Confirming { account, reset, .. }) = self.confirming.take().filter(|_| yes) else {
            return Vec::new();
        };
        self.redeeming = true;
        self.outcome = None;
        vec![UsageEffect::Redeem {
            account,
            credit: reset.id,
        }]
    }

    pub fn mouse(&mut self, mouse: MouseEvent, fleet: &FleetState) -> Vec<UsageEffect> {
        let hit = self
            .spots
            .iter()
            .find(|(row, (from, to), _)| *row == mouse.row && (*from..*to).contains(&mouse.column))
            .map(|(.., hit)| hit.clone());
        match mouse.kind {
            MouseEventKind::ScrollUp if self.confirming.is_none() => self.scroll(-3),
            MouseEventKind::ScrollDown if self.confirming.is_none() => self.scroll(3),
            MouseEventKind::Moved => {
                self.hovered = match hit {
                    Some(Hit::Bar(at)) => Some(at),
                    _ => None,
                };
            }
            MouseEventKind::Down(MouseButton::Left) => match hit {
                Some(Hit::Key(key)) => return self.key(key, fleet),
                Some(Hit::Range(range)) => return self.choose(range),
                Some(Hit::Confirm(yes)) => return self.confirm(yes),
                Some(Hit::Target(target)) => {
                    if let Some(at) = self.targets(fleet).iter().position(|held| *held == target) {
                        self.focus = at;
                    }
                    return self.activate(target);
                }
                Some(Hit::Bar(_)) | None => {}
            },
            _ => {}
        }
        Vec::new()
    }

    fn hints(&self, focused: Option<&Target>) -> Vec<(&'static str, &'static str, KeyEvent)> {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let enter = match focused {
            Some(Target::Account(_)) => Some("open"),
            Some(Target::Reset(_)) => Some("redeem…"),
            Some(Target::Agent(_)) => Some("open the chat"),
            Some(Target::More(_)) => Some("show all"),
            None => None,
        };
        enter
            .map(|does| ("enter", does, key(KeyCode::Enter)))
            .into_iter()
            .chain([
                ("←→", "today, 7 or 30 days", key(KeyCode::Right)),
                ("esc", "back", key(KeyCode::Esc)),
            ])
            .collect()
    }

    pub fn draw(
        &mut self,
        paint: &mut Paint<'_>,
        area: Rect,
        fleet: &FleetState,
        footer: Option<Line<'static>>,
        now_ms: i64,
        theme: Theme,
    ) {
        let width = usize::from(area.width).min(WIDEST + 2 * MARGIN);
        let height = usize::from(area.height);
        self.spots.clear();
        if height < 4 || width < 2 * MARGIN + 8 {
            return;
        }
        let targets = self.targets(fleet);
        self.focus = self.focus.min(targets.len().saturating_sub(1));
        let focused = targets.get(self.focus);
        let page = Page {
            screen: self,
            fleet,
            focused,
            now_ms,
            width,
            theme,
        };
        let (title, body) = page.lines();

        // The title stays; the rest scrolls under it.
        let head = 3;
        let room = height - head - 2;
        self.furthest = body.len().saturating_sub(room);
        self.top = self.top.min(self.furthest);
        if std::mem::take(&mut self.reveal)
            && let Some(focused) = focused
        {
            let mut rows = body
                .iter()
                .enumerate()
                .filter(|(_, drawn)| drawn.target.as_ref() == Some(focused))
                .map(|(at, _)| at);
            if let Some(first) = rows.next() {
                let last = rows.next_back().unwrap_or(first);
                // The first highlight shows with everything above it.
                let first = if self.focus == 0 { 0 } else { first };
                self.top = self.top.max((last + 2).saturating_sub(room)).min(first);
            }
        }
        let mut lines = vec![Line::default(), title, Line::default()];
        let mut spots = Vec::new();
        for drawn in body.into_iter().skip(self.top).take(room) {
            let row = lines.len();
            spots.extend(drawn.spots.into_iter().map(|(at, hit)| (row, at, hit)));
            if let Some(target) = drawn.target {
                spots.push((row, (MARGIN, width - MARGIN), Hit::Target(target)));
            }
            lines.push(drawn.line);
        }
        lines.resize(height - 1, Line::default());
        let mut keys = Line::from(Span::raw(" ".repeat(MARGIN)));
        match footer {
            Some(footer) => keys.spans.extend(
                footer
                    .spans
                    .into_iter()
                    .skip_while(|span| span.content.trim().is_empty()),
            ),
            None if self.confirming.is_some() => {}
            None => {
                let hints = self.hints(focused);
                let pairs: Vec<(&str, &str)> =
                    hints.iter().map(|(key, word, _)| (*key, *word)).collect();
                for (at, columns) in text::push_hints(&mut keys, &pairs, width - 2 * MARGIN, theme)
                {
                    spots.push((height - 1, columns, Hit::Key(hints[at].2)));
                }
            }
        }
        lines.push(keys);
        paint.render_widget(Paragraph::new(lines), area);
        self.spots = spots
            .into_iter()
            .map(|(row, (from, to), hit)| {
                let (from, to) = (area.x + from as u16, area.x + to as u16);
                (area.y + row as u16, (from, to), hit)
            })
            .collect();
        self.draw_confirmation(paint, area, theme);
    }

    fn draw_confirmation(&mut self, paint: &mut Paint<'_>, area: Rect, theme: Theme) {
        let Some(confirming) = &self.confirming else {
            return;
        };
        let Some(account) = self.shown_account() else {
            self.confirming = None;
            return;
        };
        let (buttons, spots) = crate::panel::buttons(
            &[("Redeem", true), ("Cancel", false)],
            usize::from(!confirming.yes),
            theme,
        );
        let legend = crate::panel::legend(
            &[("←→", "choose"), ("enter", "press"), ("esc", "cancel")],
            theme,
        );
        let inner = 52.min(usize::from(area.width).saturating_sub(8));
        let mut rows = vec![Line::default()];
        let mut say = |words: &str, style: Style| {
            rows.extend(
                text::wrap(words, inner)
                    .into_iter()
                    .map(|words| Line::from(Span::styled(words, style))),
            );
        };
        say(reset_words(&confirming.reset), theme.bright());
        say(&redeem_warning(account), theme.text());
        rows.push(Line::default());
        let button_row = rows.len();
        rows.extend([buttons, legend]);
        let lines = crate::panel::bordered("Redeem this reset?", rows, inner, &[], None, theme);
        let rect = crate::panel::centre(paint, lines, area);
        let row = rect.y + 1 + button_row as u16;
        // Only its own buttons act while it asks.
        self.spots = spots
            .into_iter()
            .map(|(from, to, yes)| {
                let left = rect.x + 2;
                (
                    row,
                    (left + from as u16, left + to as u16),
                    Hit::Confirm(yes),
                )
            })
            .collect();
    }
}

fn opens(agent: &AgentUse, fleet: &FleetState) -> bool {
    !agent.deleted && fleet.agent(&agent.agent).is_some()
}

/// The screen while its lines are laid out.
struct Page<'a> {
    screen: &'a UsageScreen,
    fleet: &'a FleetState,
    focused: Option<&'a Target>,
    now_ms: i64,
    width: usize,
    theme: Theme,
}

impl Page<'_> {
    fn lines(&self) -> (Line<'static>, Vec<Drawn>) {
        let theme = self.theme;
        let mut title = Line::from(Span::raw(" ".repeat(MARGIN)));
        let mut body = Vec::new();
        match self.screen.shown_account() {
            Some(account) => {
                push(&mut title, "Usage", theme.muted(), self.width);
                push(&mut title, " › ", theme.faint(), self.width);
                push(
                    &mut title,
                    &account.provider_name,
                    theme.emphasis(),
                    self.width,
                );
                push(&mut title, "  ", theme.muted(), self.width);
                push(&mut title, detail(account), theme.muted(), self.width);
                if account.signed_in {
                    self.limits(account, &mut body);
                }
                self.resets(account, &mut body);
            }
            None => {
                push(&mut title, "Usage", theme.emphasis(), self.width);
                self.accounts(&mut body);
            }
        }
        self.activity(&mut body);
        (title, body)
    }

    fn margin(&self) -> Line<'static> {
        Line::from(Span::raw(" ".repeat(MARGIN)))
    }

    /// A section's name and a rule to the edge, with a word at its end.
    fn heading(&self, words: &str, trailing: Option<&str>) -> Line<'static> {
        let mut line = self.margin();
        push(&mut line, words, self.heading_ink(), self.width);
        self.rule(&mut line, trailing);
        line
    }

    fn heading_ink(&self) -> Style {
        self.theme.muted().add_modifier(Modifier::BOLD)
    }

    fn rule(&self, line: &mut Line<'static>, trailing: Option<&str>) {
        let end = self.width - MARGIN;
        let trailing =
            trailing.filter(|words| text::line_width(line) + 4 + text::str_width(words) <= end);
        let words = trailing.map_or(0, |words| text::str_width(words) + 1);
        push(line, " ", self.theme.muted(), self.width);
        let rule = end.saturating_sub(text::line_width(line) + words);
        push(line, "─".repeat(rule), self.theme.hairline(), self.width);
        if let Some(words) = trailing {
            push(line, format!(" {words}"), self.theme.faint(), self.width);
        }
    }

    /// A row's first cells, marked when it has the highlight.
    fn lead(&self, target: Option<&Target>) -> (Line<'static>, bool) {
        let chosen = target.is_some() && target == self.focused;
        let mut line = self.margin();
        push(
            &mut line,
            if chosen { "› " } else { "  " },
            self.theme.attention(),
            self.width,
        );
        (line, chosen)
    }

    fn said(&self, words: &str, style: Style, body: &mut Vec<Drawn>) {
        for words in text::wrap(words, self.width - LABEL_COL - MARGIN) {
            let mut line = Line::from(Span::raw(" ".repeat(LABEL_COL)));
            push(&mut line, words, style, self.width);
            body.push(line.into());
        }
    }

    // Limits.

    /// Each account by the window it is nearest running out of.
    fn accounts(&self, body: &mut Vec<Drawn>) {
        let accounts: Vec<&UsageAccount> = self
            .screen
            .usage
            .accounts
            .iter()
            .filter(|account| account.signed_in)
            .collect();
        if accounts.is_empty() {
            return;
        }
        body.push(self.heading("Limits", None).into());
        let column = Column::of(accounts.iter().filter_map(|account| account.tightest()));
        for (at, account) in accounts.into_iter().enumerate() {
            if at > 0 {
                body.push(Drawn::default());
            }
            let target = Target::Account(account.key.clone());
            let (mut line, chosen) = self.lead(Some(&target));
            let ink = if chosen {
                self.theme.emphasis()
            } else {
                self.theme.bright()
            };
            push(&mut line, &account.provider_name, ink, self.width);
            push(&mut line, "  ", self.theme.muted(), self.width);
            push(&mut line, detail(account), self.theme.muted(), self.width);
            let first = body.len();
            body.push(line.into());
            match account.tightest() {
                Some(limit) => self.limit(limit, column, body),
                None => self.said(no_limits(account), self.theme.faint(), body),
            }
            for drawn in &mut body[first..] {
                drawn.target = Some(target.clone());
            }
        }
        body.push(Drawn::default());
    }

    fn limits(&self, account: &UsageAccount, body: &mut Vec<Drawn>) {
        let read = account.read_at_ms.map(|read| match self.now_ms - read {
            ago if ago < MINUTE => "updated just now".to_owned(),
            ago => format!("updated {} ago", span(ago)),
        });
        body.push(self.heading("Limits", read.as_deref()).into());
        if account.limits.is_empty() {
            self.said(no_limits(account), self.theme.faint(), body);
        }
        let column = Column::of(account.limits.iter());
        for limit in &account.limits {
            self.limit(limit, column, body);
        }
        body.push(Drawn::default());
    }

    /// A window: how long it runs, what is left of it and when it resets,
    /// and under it when it runs out if that comes first.
    fn limit(&self, limit: &LimitView, column: Column, body: &mut Vec<Drawn>) {
        let theme = self.theme;
        let (mut line, _) = self.lead(None);
        push(&mut line, window_words(limit), theme.text(), self.width);
        text::pad_to(&mut line, LABEL_COL + column.window + 2);
        let words = LABEL_COL + column.window + 2 + 2 + column.left + 2 + RESETS_WIDTH + MARGIN;
        let room = self.width.saturating_sub(words).clamp(8, 40);
        self.meter(&mut line, limit, room);
        push(&mut line, "  ", theme.text(), self.width);
        let ink = match limit.standing {
            LimitStanding::Fine => theme.text(),
            standing => standing_ink(standing, theme),
        };
        let left = left_words(limit);
        push(
            &mut line,
            " ".repeat(column.left - text::str_width(&left)),
            ink,
            self.width,
        );
        push(&mut line, left, ink, self.width);
        if let Some(at) = limit.resets_at_ms {
            let resets = format!("  resets {}", moment(at, self.now_ms));
            if text::line_width(&line) + text::str_width(&resets) + MARGIN <= self.width {
                push(&mut line, resets, theme.faint(), self.width);
            }
        }
        body.push(line.into());
        if let Some(pace) = pace_words(limit, self.now_ms) {
            for words in text::wrap(&pace, self.width - LABEL_COL - column.window - 2 - MARGIN) {
                let mut line = Line::from(Span::raw(" ".repeat(LABEL_COL + column.window + 2)));
                push(&mut line, words, theme.faint(), self.width);
                body.push(line.into());
            }
        }
    }

    /// What is left, filled from the left, with a tick where an even use
    /// of the window would stand now.
    fn meter(&self, line: &mut Line<'static>, limit: &LimitView, width: usize) {
        let cells = |percent: u8| (usize::from(percent) * width + 50) / 100;
        // Something left never draws as nothing.
        let filled = cells(limit.left_percent).max(usize::from(limit.left_percent > 0));
        let tick = limit
            .pace
            .map(|pace| cells(pace.even_left_percent).min(width - 1));
        for at in 0..width {
            let (glyph, style) = match (Some(at) == tick, at < filled) {
                (true, _) => ("│", self.theme.text()),
                (false, true) => ("━", standing_ink(limit.standing, self.theme)),
                (false, false) => ("─", self.theme.hairline()),
            };
            match line.spans.last_mut() {
                Some(last) if last.style == style => last.content.to_mut().push_str(glyph),
                _ => line.spans.push(Span::styled(glyph, style)),
            }
        }
    }

    fn resets(&self, account: &UsageAccount, body: &mut Vec<Drawn>) {
        let screen = self.screen;
        if account.resets.is_empty() && screen.outcome.is_none() {
            return;
        }
        body.push(self.heading("Resets to redeem", None).into());
        for (at, reset) in account.resets.iter().enumerate() {
            let target = Target::Reset(at);
            let (mut line, chosen) = self.lead(Some(&target));
            let ink = if chosen {
                self.theme.bright()
            } else {
                self.theme.text()
            };
            push(&mut line, reset_words(reset), ink, self.width);
            if let Some(expires) = reset.expires_at_ms {
                let words = format!("  expires {}", moment(expires, self.now_ms));
                push(&mut line, words, self.theme.faint(), self.width);
            }
            if chosen && account.redeem_on.is_some() {
                push_right(
                    &mut line,
                    "[redeem…]",
                    self.theme.text(),
                    self.width - MARGIN,
                );
            }
            body.push(Drawn {
                line,
                target: Some(target),
                spots: Vec::new(),
            });
        }
        if screen.redeeming {
            self.said("Redeeming…", self.theme.muted(), body);
        } else if let Some(outcome) = &screen.outcome {
            self.said(outcome, self.theme.text(), body);
        } else if account.redeem_on.is_none() {
            let words = "No device signed in to this account is in reach.";
            self.said(words, self.theme.faint(), body);
        }
        body.push(Drawn::default());
    }

    // Activity.

    fn activity(&self, body: &mut Vec<Drawn>) {
        let theme = self.theme;
        let answer = self.screen.answers.get(&self.screen.range);
        let mut line = self.margin();
        push(&mut line, "Activity", self.heading_ink(), self.width);
        let mut spots = Vec::new();
        for range in RANGES {
            push(&mut line, "  ", theme.muted(), self.width);
            let from = text::line_width(&line);
            let ink = if range == self.screen.range {
                theme.emphasis().add_modifier(Modifier::UNDERLINED)
            } else {
                theme.muted()
            };
            push(&mut line, range_words(range), ink, self.width);
            spots.push(((from, text::line_width(&line)), Hit::Range(range)));
        }
        let missing = answer.and_then(missing_words);
        self.rule(&mut line, missing.as_deref());
        body.push(Drawn {
            line,
            target: None,
            spots,
        });
        let Some(summary) = self.screen.summary() else {
            self.said("Asking your devices…", theme.faint(), body);
            return;
        };
        if summary.used.tokens == 0 {
            let nobody =
                answer.is_some_and(|of| of.devices > 0 && of.missing.len() == of.devices as usize);
            let words = match self.screen.range {
                _ if nobody => "None of your devices answered",
                ActivityRange::Today => "Nothing used today",
                ActivityRange::Week => "Nothing used in the last 7 days",
                ActivityRange::Month => "Nothing used in the last 30 days",
            };
            self.said(words, theme.faint(), body);
            return;
        }
        self.figures(&summary, body);
        body.push(Drawn::default());
        self.chart(&summary, body);
        self.lists(&summary, body);
    }

    /// Side by side where they fit, else one to a line.
    fn figures(&self, summary: &ActivitySummary, body: &mut Vec<Drawn>) {
        let theme = self.theme;
        let used = &summary.used;
        let agents = summary.agents.len();
        let figures = [
            (
                "Tokens",
                text::tokens(used.tokens),
                used.cached_percent
                    .map(|percent| format!("{percent}% read from cache"))
                    .unwrap_or_default(),
            ),
            (
                "Time working",
                worked(used.work_ms as i64),
                match agents {
                    0 => String::new(),
                    1 => "by 1 agent".to_owned(),
                    many => format!("across {many} agents"),
                },
            ),
            (
                "Value at API prices",
                cost_words(used),
                match (used.unpriced, used.cost_micros) {
                    (false, _) => "not what you pay".to_owned(),
                    (true, Some(_)) => "some isn’t priced".to_owned(),
                    (true, None) => String::new(),
                },
            ),
        ];
        const COLUMN: usize = 24;
        if LABEL_COL + COLUMN * figures.len() > self.width {
            for (name, figure, note) in figures {
                let mut line = Line::from(Span::raw(" ".repeat(LABEL_COL)));
                push(&mut line, name, theme.muted(), self.width);
                text::pad_to(&mut line, LABEL_COL + 21);
                push(&mut line, figure, theme.emphasis(), self.width);
                if text::line_width(&line) + 2 + text::str_width(&note) + MARGIN <= self.width {
                    push(&mut line, format!("  {note}"), theme.faint(), self.width);
                }
                body.push(line.into());
            }
            return;
        }
        let row = |words: [&str; 3], style: Style| {
            let mut line = Line::default();
            for (at, words) in words.into_iter().enumerate() {
                text::pad_to(&mut line, LABEL_COL + COLUMN * at);
                push(&mut line, words, style, self.width);
            }
            line
        };
        let [tokens, time, value] = &figures;
        body.extend([
            row([tokens.0, time.0, value.0], theme.muted()).into(),
            row([&tokens.1, &time.1, &value.1], theme.emphasis()).into(),
            row([&tokens.2, &time.2, &value.2], theme.faint()).into(),
        ]);
    }

    /// Tokens by day, or by hour for today, stacked by provider, with the
    /// amounts at the right.
    fn chart(&self, summary: &ActivitySummary, body: &mut Vec<Drawn>) {
        let theme = self.theme;
        let bars = &summary.bars;
        let totals: Vec<u64> = bars.iter().map(total).collect();
        let Some(tallest) = totals.iter().copied().max().filter(|most| *most > 0) else {
            return;
        };
        // The legend, or what the bar under the pointer holds.
        let hovered = self.screen.hovered.and_then(|at| bars.get(at));
        let mut legend = Line::from(Span::raw(" ".repeat(LABEL_COL)));
        if let Some(bar) = hovered {
            let words = format!(
                "{}  {}  ",
                bar_title(bar.starts_at_ms, self.screen.range),
                text::tokens(total(bar))
            );
            push(&mut legend, words, theme.text(), self.width);
        }
        for part in hovered.map_or(&summary.providers, |bar| &bar.parts) {
            push(&mut legend, "■ ", theme.provider(part.colour), self.width);
            let mut words = part.provider_name.clone();
            if hovered.is_some() {
                words.push_str(&format!(" {}", text::tokens(part.used.tokens)));
            }
            push(
                &mut legend,
                format!("{words}   "),
                theme.muted(),
                self.width,
            );
        }
        body.push(legend.into());

        let step = tick_step(tallest);
        let steps = tallest.div_ceil(step);
        let top = step * steps;
        let between = CHART_ROWS.div_ceil(steps as usize);
        let rows = between * steps as usize;
        const MARKS_WIDTH: usize = 7;
        let room = self.width - LABEL_COL - MARGIN - MARKS_WIDTH;
        let slot = (room / bars.len().max(1)).clamp(1, 12);
        let bar_width = match slot {
            1 => 1,
            slot => (slot - 1).min(8),
        };
        let cells: Vec<Vec<Cell>> = bars
            .iter()
            .map(|bar| stack(&bar.parts, top, rows))
            .collect();
        let columns = |at: usize| (LABEL_COL + at * slot, LABEL_COL + at * slot + bar_width);
        for row in 0..rows {
            let mut drawn = Drawn::default();
            for (at, cells) in cells.iter().enumerate() {
                text::pad_to(&mut drawn.line, columns(at).0);
                let Cell { glyph, ink, behind } = cells[rows - 1 - row];
                let style = Style {
                    bg: behind.and_then(|colour| theme.provider(colour).fg),
                    ..theme.provider(ink)
                };
                let glyph = glyph.to_string().repeat(bar_width);
                drawn.line.spans.push(Span::styled(glyph, style));
            }
            // An amount is marked on the row whose upper edge it is.
            if row.is_multiple_of(between) {
                text::pad_to(&mut drawn.line, LABEL_COL + slot * bars.len() + 1);
                push(
                    &mut drawn.line,
                    text::tokens(step * (steps - (row / between) as u64)),
                    theme.faint(),
                    self.width,
                );
            }
            drawn.spots = self.bar_spots(bars.len(), columns);
            body.push(drawn);
        }
        let mut base = Line::from(Span::raw(" ".repeat(LABEL_COL)));
        let across = slot * bars.len() - (slot - bar_width);
        push(&mut base, "─".repeat(across), theme.hairline(), self.width);
        body.push(base.into());
        let mut labels = Line::default();
        for (at, bar) in bars.iter().enumerate() {
            let from = columns(at).0;
            let Some(label) = bar_label(bar.starts_at_ms, self.screen.range, at, bars.len(), slot)
            else {
                continue;
            };
            // The last one is drawn back from the edge rather than cut.
            let from = from
                .min((LABEL_COL + across + MARKS_WIDTH).saturating_sub(text::str_width(&label)));
            if at > 0 && from <= text::line_width(&labels) {
                continue;
            }
            text::pad_to(&mut labels, from);
            push(&mut labels, label, theme.faint(), self.width);
        }
        body.push(labels.into());
    }

    fn bar_spots(
        &self,
        bars: usize,
        columns: impl Fn(usize) -> (usize, usize),
    ) -> Vec<((usize, usize), Hit)> {
        (0..bars).map(|at| (columns(at), Hit::Bar(at))).collect()
    }

    fn lists(&self, summary: &ActivitySummary, body: &mut Vec<Drawn>) {
        self.list(
            "By model",
            List::Models,
            summary.models.iter().map(|model| Used {
                name: model.name.clone(),
                note: String::new(),
                used: model.used,
                target: None,
            }),
            body,
        );
        self.list(
            "By repository",
            List::Repositories,
            summary.repositories.iter().map(|of| Used {
                name: of.repository.name.clone(),
                note: match of.agents {
                    1 => "1 agent".to_owned(),
                    many => format!("{many} agents"),
                },
                used: of.used,
                target: None,
            }),
            body,
        );
        if self.screen.account.is_some() {
            self.list(
                "Agents",
                List::Agents,
                summary.agents.iter().map(|agent| Used {
                    name: agent.name.clone(),
                    note: place_words(agent),
                    used: agent.used,
                    target: opens(agent, self.fleet).then(|| Target::Agent(agent.agent.clone())),
                }),
                body,
            );
        }
    }

    /// What was used, told apart by one thing: most first, the first few
    /// until the rest are asked for.
    fn list(
        &self,
        title: &str,
        list: List,
        lines: impl ExactSizeIterator<Item = Used>,
        body: &mut Vec<Drawn>,
    ) {
        let count = lines.len();
        if count == 0 {
            return;
        }
        const TOKENS: usize = 8;
        const COST: usize = 12;
        let theme = self.theme;
        body.push(Drawn::default());
        body.push(self.heading(title, None).into());
        let names = self.width - MARGIN - TOKENS - COST - 2;
        let shown = self.screen.drawn(list, count);
        for used in lines.take(shown) {
            let (mut line, chosen) = self.lead(used.target.as_ref());
            let room = names.saturating_sub(LABEL_COL);
            let ink = if chosen { theme.bright() } else { theme.text() };
            push(
                &mut line,
                text::ellipsize(&used.name, room),
                ink,
                self.width,
            );
            let left = names.saturating_sub(text::line_width(&line) + 2);
            if !used.note.is_empty() && left >= 8 {
                let note = text::ellipsize(&used.note, left);
                push(&mut line, format!("  {note}"), theme.faint(), self.width);
            }
            let figure = |line: &mut Line<'static>, words: String, end: usize, ink| {
                text::pad_to(line, end.saturating_sub(text::str_width(&words)));
                push(line, words, ink, self.width);
            };
            figure(
                &mut line,
                text::tokens(used.used.tokens),
                names + 2 + TOKENS,
                theme.text(),
            );
            figure(
                &mut line,
                cost_words(&used.used),
                self.width - MARGIN,
                theme.muted(),
            );
            body.push(Drawn {
                line,
                target: used.target,
                spots: Vec::new(),
            });
        }
        if shown < count {
            let target = Target::More(list);
            let (mut line, chosen) = self.lead(Some(&target));
            let ink = if chosen {
                theme.bright()
            } else {
                theme.muted()
            };
            push(&mut line, format!("Show all {count}"), ink, self.width);
            body.push(Drawn {
                line,
                target: Some(target),
                spots: Vec::new(),
            });
        }
    }
}

/// One line of a list.
struct Used {
    name: String,
    note: String,
    used: UsedView,
    target: Option<Target>,
}

/// The columns that line a section's windows up.
#[derive(Clone, Copy)]
struct Column {
    window: usize,
    left: usize,
}

/// "  resets Sat 15:00", the longest there is.
const RESETS_WIDTH: usize = 16;

impl Column {
    fn of<'a>(limits: impl Iterator<Item = &'a LimitView>) -> Column {
        let mut column = Column { window: 0, left: 0 };
        for limit in limits {
            column.window = column.window.max(text::str_width(&window_words(limit)));
            column.left = column.left.max(text::str_width(&left_words(limit)));
        }
        column
    }
}

const RANGES: [ActivityRange; 3] = [
    ActivityRange::Today,
    ActivityRange::Week,
    ActivityRange::Month,
];

fn range_words(range: ActivityRange) -> &'static str {
    match range {
        ActivityRange::Today => "today",
        ActivityRange::Week => "7 days",
        ActivityRange::Month => "30 days",
    }
}

fn standing_ink(standing: LimitStanding, theme: Theme) -> Style {
    match standing {
        LimitStanding::Fine => theme.muted(),
        LimitStanding::NearlyOut => theme.warning(),
        LimitStanding::Blocked => theme.error(),
    }
}

/// Home's word on the account nearest running out, as the apps' glyph
/// shows it: "Codex 9% left"; "usage" alone where no account has limits,
/// and nothing before any account is known.
pub(crate) fn status(usage: &UsageView, theme: Theme) -> Option<(String, Style)> {
    if usage.accounts.is_empty() {
        return None;
    }
    let shown = usage.ring.as_ref().and_then(|ring| {
        let account = usage.accounts.get(ring.account as usize)?;
        let words = match ring.standing {
            LimitStanding::Blocked => "used up".to_owned(),
            _ => format!("{}% left", ring.left_percent),
        };
        Some((
            format!("{} {words}", account.provider_name),
            standing_ink(ring.standing, theme),
        ))
    });
    Some(shown.unwrap_or_else(|| ("usage".to_owned(), theme.muted())))
}

/// "5-hour", "Weekly", "Opus weekly".
fn window_words(limit: &LimitView) -> String {
    let length = match limit.minutes {
        0 => "Limit".to_owned(),
        1_440 => "Daily".to_owned(),
        10_080 => "Weekly".to_owned(),
        days if days % 1_440 == 0 => format!("{}-day", days / 1_440),
        hours if hours % 60 == 0 => format!("{}-hour", hours / 60),
        minutes => format!("{minutes}-minute"),
    };
    match (limit.scope.as_str(), limit.minutes) {
        ("", _) => length,
        (scope, 0) => scope.to_owned(),
        (scope, _) => format!("{scope} {}", length.to_lowercase()),
    }
}

fn left_words(limit: &LimitView) -> String {
    match limit.standing {
        LimitStanding::Blocked => "used up".to_owned(),
        _ => format!("{}% left", limit.left_percent),
    }
}

/// "Empty around 16:10 at this pace, 50 min before it resets"; None when it
/// lasts until then.
fn pace_words(limit: &LimitView, now_ms: i64) -> Option<String> {
    let empties = limit.pace?.empties_at_ms?;
    let resets = limit.resets_at_ms?;
    Some(format!(
        "empty around {} at this pace, {} before it resets",
        moment(empties, now_ms),
        span(resets - empties)
    ))
}

/// The clock within half a day, which leaves no doubt which day's; the
/// weekday with it this week, the date later on.
fn moment(at_ms: i64, now_ms: i64) -> String {
    let (Some(at), Some(now)) = (local_time(at_ms), local_time(now_ms)) else {
        return String::new();
    };
    let format = if at_ms - now_ms < 12 * HOUR || at.date() == now.date() {
        "%H:%M"
    } else if at_ms - now_ms < 7 * DAY {
        "%a %H:%M"
    } else {
        "%-d %b"
    };
    at.strftime(format).to_string()
}

/// "50 min", "3 hours", "2 days": the nearest of the largest unit that fits.
fn span(ms: i64) -> String {
    let nearest = |unit: i64| (ms + unit / 2) / unit;
    match ms {
        ms if ms < 90 * MINUTE => format!("{} min", nearest(MINUTE).max(1)),
        ms if ms < 36 * HOUR => format!("{} hours", nearest(HOUR)),
        _ => format!("{} days", nearest(DAY)),
    }
}

/// Who the account is and its plan: "ada@example.com · Max".
fn detail(account: &UsageAccount) -> String {
    let who = match &account.on {
        AccountOn::AnyDevice => account.email.clone(),
        AccountOn::ThisDevice => "this device".to_owned(),
        AccountOn::Device { name } => name.clone(),
    };
    let signed_out = (!account.signed_in).then(|| "signed out".to_owned());
    [
        Some(who),
        account.workspace.clone(),
        Some(account.plan.clone()),
        signed_out,
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

/// Why an account shows no windows: an ordinary way to sign in, not
/// something gone wrong.
fn no_limits(account: &UsageAccount) -> &'static str {
    match account.on {
        AccountOn::AnyDevice => "No limits reported",
        _ => "Paid by use, so no limits",
    }
}

fn reset_words(reset: &ResetView) -> &str {
    if reset.kind.is_empty() {
        "Limit reset"
    } else {
        &reset.kind
    }
}

fn redeem_warning(account: &UsageAccount) -> String {
    let left = account.tightest().map_or_else(String::new, |limit| {
        format!(
            " Your {} limit has {}% left.",
            window_words(limit).to_lowercase(),
            limit.left_percent
        )
    });
    format!(
        "{} resets your limits now.{left} This can’t be undone.",
        account.provider_name
    )
}

/// Time worked to the minute, and to the second under one.
fn worked(ms: i64) -> String {
    text::duration(if ms < MINUTE {
        ms
    } else {
        ms / MINUTE * MINUTE
    })
}

/// "$412", "$3.20", "not priced" where no model in it has a price, and "—"
/// where nothing was used.
fn cost_words(used: &UsedView) -> String {
    let Some(micros) = used.cost_micros else {
        return if used.unpriced { "not priced" } else { "—" }.to_owned();
    };
    match micros as f64 / 1e6 {
        0.0 => "$0".to_owned(),
        cents if cents < 0.01 => "<$0.01".to_owned(),
        dollars if dollars < 99.995 => format!("${dollars:.2}"),
        dollars => format!("${}", text::thousands(dollars.round() as usize)),
    }
}

/// Where an agent ran, and that it is gone: "amux · build-box · deleted".
fn place_words(agent: &AgentUse) -> String {
    [
        agent.repository.as_ref().map(|of| of.name.as_str()),
        agent.device.as_deref(),
        agent.deleted.then_some("deleted"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// "2 of 3 devices, not build-box"; None when every device answered.
fn missing_words(activity: &ActivityView) -> Option<String> {
    let missing = &activity.missing;
    let answered = (activity.devices as usize).checked_sub(missing.len())?;
    match missing.as_slice() {
        [] => None,
        [one] => Some(format!(
            "{answered} of {} devices, not {one}",
            activity.devices
        )),
        _ => Some(format!("{answered} of {} devices", activity.devices)),
    }
}

fn total(bar: &ActivityBar) -> u64 {
    bar.parts.iter().map(|part| part.used.tokens).sum()
}

/// A round step that puts the tallest bar about four steps up.
fn tick_step(tallest: u64) -> u64 {
    let rough = (tallest / 4).max(1);
    let magnitude = 10u64.pow(rough.ilog10());
    [1, 2, 5, 10]
        .into_iter()
        .map(|times| times * magnitude)
        .find(|step| *step >= rough)
        .unwrap_or(10 * magnitude)
}

/// One character of a bar.
#[derive(Clone, Copy, Default)]
struct Cell {
    glyph: char,
    ink: u32,
    /// The next provider's colour, where its part starts within the cell.
    behind: Option<u32>,
}

/// A bar's cells from the bottom up.
fn stack(parts: &[ProviderPart], top: u64, rows: usize) -> Vec<Cell> {
    const EIGHTHS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let units = rows * 8;
    let height = |tokens: u64| (tokens as f64 / top as f64 * units as f64).round() as usize;
    // The colour at each eighth of a row, from the bottom.
    let mut column: Vec<u32> = Vec::new();
    let mut tokens = 0;
    for part in parts.iter().filter(|part| part.used.tokens > 0) {
        tokens += part.used.tokens;
        // Something used never draws as nothing.
        let up = height(tokens).clamp(column.len() + 1, units.max(column.len() + 1));
        column.resize(up, part.colour);
    }
    column.truncate(units);
    let drawn = |eighths: usize, ink, behind| Cell {
        glyph: EIGHTHS[eighths],
        ink,
        behind,
    };
    (0..rows)
        .map(|row| {
            let cell = column.get(row * 8..).unwrap_or_default();
            let cell = &cell[..cell.len().min(8)];
            let Some(&lower) = cell.first() else {
                return Cell {
                    glyph: ' ',
                    ..Default::default()
                };
            };
            let upper = cell[cell.len() - 1];
            let split = cell.iter().filter(|colour| **colour == lower).count();
            if upper == lower {
                drawn(cell.len(), lower, None)
            } else if cell.len() == 8 {
                drawn(split, lower, Some(upper))
            } else {
                // A cell has two colours at most and its top is blank, so
                // the larger part stands for both.
                let most = if split * 2 >= cell.len() {
                    lower
                } else {
                    upper
                };
                drawn(cell.len(), most, None)
            }
        })
        .collect()
}

/// "Mon 7 Dec", or the hour for a bar of today.
fn bar_title(at_ms: i64, range: ActivityRange) -> String {
    let format = match range {
        ActivityRange::Today => "%H:%M",
        ActivityRange::Week | ActivityRange::Month => "%a %-d %b",
    };
    local_time(at_ms)
        .map(|at| at.strftime(format).to_string())
        .unwrap_or_default()
}

/// Under a bar: every sixth hour, each day of a week, and a month's days a
/// week apart, counted back from today so the last always has its date.
fn bar_label(
    at_ms: i64,
    range: ActivityRange,
    index: usize,
    count: usize,
    slot: usize,
) -> Option<String> {
    let format = match range {
        ActivityRange::Today if index.is_multiple_of(6) => "%H:%M",
        ActivityRange::Week if slot >= 7 => "%a %-d",
        ActivityRange::Week => "%a",
        ActivityRange::Month if (count - 1 - index).is_multiple_of(7) => "%-d %b",
        _ => return None,
    };
    Some(local_time(at_ms)?.strftime(format).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_days_work_is_not_called_none() {
        assert_eq!(worked(7_511), "8s");
        assert_eq!(worked(59_999), "1m");
        assert_eq!(worked(125_000), "2m");
        assert_eq!(worked(34 * 60 * MINUTE + 12 * MINUTE + 9_000), "34h 12m");
    }
}
