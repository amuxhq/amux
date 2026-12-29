//! The usage page: each account's limits, its resets to redeem, and what
//! agents used over a range, as the core holds them.

use app_core::usage::{ActivityPage, Charged, RedeemStanding, SandboxCharges, Summed, UsagePage};
use app_core::{
    AccountOn, ActivityBar, ActivityRange, AgentUse, LimitStanding, LimitView, ProviderPart,
    ResetRedeemed, ResetView, UsageAccount, UsedView,
};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::doc::{Doc, MARGIN};
use crate::chat::feed::local_time;
use crate::text::{self, push};
use crate::theme::Theme;

/// Where a row's words start: after the mark of the one walked to.
const LABEL_COL: usize = MARGIN + 2;
const CHART_ROWS: usize = 8;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

pub(super) fn draw(doc: &mut Doc, page: &UsagePage, now_ms: i64) {
    let theme = doc.theme;
    doc.blank().line();
    match &page.open {
        Some(open) => {
            let account = &open.account;
            doc.put("Usage", theme.muted())
                .put(" › ", theme.faint())
                .put(&account.provider_name, theme.emphasis())
                .put(format!("  {}", detail(account)), theme.muted());
            doc.put("  ", theme.muted())
                .offer("all accounts", &open.close);
            if account.signed_in {
                limits(doc, account, now_ms);
            }
            resets(doc, page, now_ms);
        }
        None => {
            doc.put("Usage", theme.emphasis());
            accounts(doc, page);
            if let Some(charges) = &page.sandboxes {
                sandboxes(doc, charges, now_ms);
            }
        }
    }
    activity(doc, page);
    if let Some(question) = &page.question {
        doc.heading("Redeem this reset?");
        if let Some(reset) = &question.reset {
            doc.para(reset_words(reset), LABEL_COL, theme.bright());
        }
        doc.para(&redeem_warning(&question.account), LABEL_COL, theme.text());
        doc.line()
            .put("  ", theme.muted())
            .offer("redeem", &question.yes)
            .offer("cancel", &question.no)
            .asks();
    }
}

/// A section's name and a rule to the edge, with a word at its end.
fn heading(doc: &mut Doc, words: &str, trailing: Option<&str>) {
    let theme = doc.theme;
    doc.blank().line();
    doc.put(words, theme.muted().add_modifier(Modifier::BOLD));
    rule(doc, trailing);
}

fn rule(doc: &mut Doc, trailing: Option<&str>) {
    let theme = doc.theme;
    let end = doc.width.saturating_sub(MARGIN);
    let trailing = trailing.filter(|words| doc.at() + 4 + text::str_width(words) <= end);
    let words = trailing.map_or(0, |words| text::str_width(words) + 1);
    doc.put(" ", theme.muted());
    let rule = end.saturating_sub(doc.at() + words);
    doc.put("─".repeat(rule), theme.hairline());
    if let Some(words) = trailing {
        doc.put(format!(" {words}"), theme.faint());
    }
}

/// Each account by the window it is nearest running out of.
fn accounts(doc: &mut Doc, page: &UsagePage) {
    let theme = doc.theme;
    if page.loading {
        doc.blank()
            .para("Asking your devices…", LABEL_COL, theme.faint());
    }
    let lines: Vec<_> = page
        .accounts
        .iter()
        .filter(|line| line.account.signed_in)
        .collect();
    if lines.is_empty() {
        return;
    }
    heading(doc, "Subscriptions", None);
    let column = Column::of(lines.iter().filter_map(|line| line.account.tightest()));
    for (at, line) in lines.into_iter().enumerate() {
        if at > 0 {
            doc.blank();
        }
        let account = &line.account;
        doc.line().put("  ", theme.muted());
        match line.open.ready() {
            Some(act) => {
                doc.press(
                    &account.provider_name,
                    theme.bright(),
                    app_term::TermIntent::Act(act.clone()),
                );
            }
            None => {
                doc.put(&account.provider_name, theme.bright());
            }
        }
        doc.put(format!("  {}", detail(account)), theme.muted());
        match account.tightest() {
            Some(limit) => self::limit(doc, limit, column, 0),
            None => {
                doc.para(no_limits(account), LABEL_COL, theme.faint());
            }
        }
    }
}

/// What each company sandboxes run at charges, or has left.
fn sandboxes(doc: &mut Doc, charges: &SandboxCharges, now_ms: i64) {
    const MONEY: usize = 9;
    let theme = doc.theme;
    heading(doc, "Sandboxes", None);
    let has_month = LABEL_COL + 40 + 3 * MONEY + MARGIN <= doc.width;
    let columns = 2 + usize::from(has_month);
    let edge = doc.width - MARGIN;
    let put = |doc: &mut Doc, words: [&str; 3], styles: [Style; 3]| {
        for (at, (words, style)) in words.into_iter().zip(styles).take(columns).enumerate() {
            let end = edge - MONEY * (columns - 1 - at);
            doc.pad_to(end.saturating_sub(text::str_width(words)))
                .put(words, style);
        }
    };
    let has_money = |figures: &Charged| matches!(figures, Charged::Spent { .. });
    if charges.companies.iter().any(|it| has_money(&it.figures)) {
        doc.lines.push(Line::default());
        put(doc, ["today", "7 days", "30 days"], [theme.faint(); 3]);
    }
    for company in &charges.companies {
        doc.line().put("  ", theme.muted());
        match company.open.ready() {
            Some(act) => {
                let act = app_term::TermIntent::Act(act.clone());
                doc.press(&company.name, theme.bright(), act);
            }
            None => {
                doc.put(&company.name, theme.bright());
            }
        }
        if !company.about.is_empty() {
            doc.put(format!("  {}", company.about), theme.muted());
        }
        match &company.figures {
            Charged::Nothing => {}
            Charged::Spent { today, week, month } => {
                let words = [today, week, month].map(|it| it.as_deref().unwrap_or(""));
                put(doc, words, [theme.text(), theme.muted(), theme.muted()]);
            }
            Charged::Hours(hours) => {
                let words = Words {
                    window: "This month".to_owned(),
                    left: format!("{} left", hours.left),
                    resets: local_time(hours.renews_at_ms)
                        .map(|at| format!("resets {}", at.strftime("%-d %b"))),
                    under: pace_words(&hours.window, now_ms).or(Some(hours.of.clone())),
                };
                let column = Column {
                    window: text::str_width(&words.window),
                    left: text::str_width(&words.left),
                };
                metered(doc, &hours.window, words, column);
            }
        }
    }
    doc.para(&charges.note, LABEL_COL, theme.faint());
}

fn limits(doc: &mut Doc, account: &UsageAccount, now_ms: i64) {
    let theme = doc.theme;
    let read = account.read_at_ms.map(|read| match now_ms - read {
        ago if ago < MINUTE => "updated just now".to_owned(),
        ago => format!("updated {} ago", span(ago)),
    });
    heading(doc, "Limits", read.as_deref());
    if account.limits.is_empty() {
        doc.para(no_limits(account), LABEL_COL, theme.faint());
    }
    let column = Column::of(account.limits.iter());
    for limit in &account.limits {
        self::limit(doc, limit, column, now_ms);
    }
}

/// A window: how long it runs, what is left of it and when it resets,
/// and under it when it runs out if that comes first.
fn limit(doc: &mut Doc, limit: &LimitView, column: Column, now_ms: i64) {
    let resets = limit.resets_at_ms.filter(|_| now_ms > 0);
    let words = Words {
        window: window_words(limit),
        left: left_words(limit),
        resets: resets.map(|at| format!("resets {}", moment(at, now_ms))),
        under: pace_words(limit, now_ms),
    };
    metered(doc, limit, words, column);
}

/// What is said around a meter.
struct Words {
    window: String,
    left: String,
    resets: Option<String>,
    under: Option<String>,
}

fn metered(doc: &mut Doc, limit: &LimitView, words: Words, column: Column) {
    let theme = doc.theme;
    let width = doc.width;
    let left = words.left;
    doc.line().put("  ", theme.muted());
    doc.put(words.window, theme.text());
    doc.pad_to(LABEL_COL + column.window + 2);
    let resets = words.resets.as_deref().map_or(0, text::str_width);
    let resets = RESETS_WIDTH.max(resets);
    let taken = LABEL_COL + column.window + 2 + 2 + column.left + 2 + resets + MARGIN;
    let room = width.saturating_sub(taken).clamp(8, 40);
    let line = doc.lines.last_mut().expect("a line was just made");
    meter(line, limit, room, theme);
    let ink = match limit.standing {
        LimitStanding::Fine => theme.text(),
        standing => standing_ink(standing, theme),
    };
    doc.put("  ", theme.text());
    doc.put(" ".repeat(column.left - text::str_width(&left)), ink);
    doc.put(left, ink);
    if let Some(resets) = words.resets {
        let resets = format!("  {resets}");
        if doc.at() + text::str_width(&resets) + MARGIN <= width {
            doc.put(resets, theme.faint());
        }
    }
    if let Some(under) = words.under {
        doc.para(&under, LABEL_COL + column.window + 2, theme.faint());
    }
}

/// What is left, filled from the left, with a tick where an even use
/// of the window would stand now.
fn meter(line: &mut Line<'static>, limit: &LimitView, width: usize, theme: Theme) {
    let cells = |percent: u8| (usize::from(percent) * width + 50) / 100;
    // Something left never draws as nothing.
    let filled = cells(limit.left_percent).max(usize::from(limit.left_percent > 0));
    let tick = limit
        .pace
        .map(|pace| cells(pace.even_left_percent).min(width - 1));
    for at in 0..width {
        let (glyph, style) = match (Some(at) == tick, at < filled) {
            (true, _) => ("│", theme.text()),
            (false, true) => ("━", standing_ink(limit.standing, theme)),
            (false, false) => ("─", theme.hairline()),
        };
        match line.spans.last_mut() {
            Some(last) if last.style == style => last.content.to_mut().push_str(glyph),
            _ => line.spans.push(Span::styled(glyph, style)),
        }
    }
}

fn resets(doc: &mut Doc, page: &UsagePage, now_ms: i64) {
    let theme = doc.theme;
    let Some(open) = &page.open else {
        return;
    };
    if open.resets.is_empty() && open.redeem.is_none() {
        return;
    }
    heading(doc, "Resets to redeem", None);
    for line in &open.resets {
        doc.line().put("  ", theme.muted());
        doc.put(reset_words(&line.reset), theme.text());
        if let Some(expires) = line.reset.expires_at_ms {
            doc.put(
                format!("  expires {}", moment(expires, now_ms)),
                theme.faint(),
            );
        }
        doc.put("  ", theme.muted()).offer("redeem…", &line.redeem);
    }
    let said = match &open.redeem {
        Some(RedeemStanding::UnderWay) => Some(("Redeeming…".to_owned(), theme.muted())),
        Some(RedeemStanding::Came(came)) => Some((
            match came {
                ResetRedeemed::Reset => "Your limits were reset.",
                ResetRedeemed::NothingToReset => "Nothing needed resetting, so the reset is kept.",
                ResetRedeemed::NoCredit => "That reset was already used, or has expired.",
            }
            .to_owned(),
            theme.text(),
        )),
        Some(RedeemStanding::MayHave) => Some((
            "Its device was not heard from, so the reset may have been redeemed.".to_owned(),
            theme.warning(),
        )),
        Some(RedeemStanding::Failed(why)) => Some((
            format!("Could not redeem the reset: {why}"),
            theme.warning(),
        )),
        None if open.account.redeem_on.is_none() => Some((
            "No device signed in to this account is in reach.".to_owned(),
            theme.faint(),
        )),
        None => None,
    };
    if let Some((words, style)) = said {
        doc.para(&words, LABEL_COL, style);
    }
}

fn activity(doc: &mut Doc, page: &UsagePage) {
    let theme = doc.theme;
    doc.blank().line();
    doc.put("Activity", theme.muted().add_modifier(Modifier::BOLD));
    for range in &page.ranges {
        doc.put("  ", theme.muted());
        let ink = match range.picked {
            true => theme.emphasis().add_modifier(Modifier::UNDERLINED),
            false => theme.muted(),
        };
        match range.pick.ready() {
            Some(act) if !range.picked => {
                doc.press(
                    range_words(range.range),
                    ink,
                    app_term::TermIntent::Act(act.clone()),
                );
            }
            _ => {
                doc.put(range_words(range.range), ink);
            }
        }
    }
    let Some(activity) = page.shown_activity() else {
        rule(doc, None);
        doc.para("Asking your devices…", LABEL_COL, theme.faint());
        return;
    };
    let whose = missing_words(activity).or_else(|| activity.whose());
    rule(doc, whose.as_deref());
    match activity.summed {
        Summed::Unanswered => {
            doc.para("None of your devices answered", LABEL_COL, theme.faint());
            return;
        }
        Summed::Nothing => {
            let words = match activity.range {
                ActivityRange::Today => "Nothing used today",
                ActivityRange::Week => "Nothing used in the last 7 days",
                ActivityRange::Month => "Nothing used in the last 30 days",
            };
            doc.para(words, LABEL_COL, theme.faint());
            return;
        }
        Summed::Some => {}
    }
    figures(doc, activity);
    doc.blank();
    chart(doc, activity);
    lists(doc, activity, page.open.is_some());
}

/// Side by side where they fit, else one to a line.
fn figures(doc: &mut Doc, activity: &ActivityPage) {
    let theme = doc.theme;
    let used = &activity.used;
    let agents = activity.agents.len();
    let figures = [
        (
            "Tokens",
            text::total(used.tokens),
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
                (false, _) => "what it would have cost".to_owned(),
                (true, Some(_)) => "some isn’t priced".to_owned(),
                (true, None) => String::new(),
            },
        ),
    ];
    const COLUMN: usize = 24;
    if LABEL_COL + COLUMN * figures.len() > doc.width {
        for (name, figure, note) in figures {
            doc.lines.push(Line::from(" ".repeat(LABEL_COL)));
            doc.put(name, theme.muted()).pad_to(LABEL_COL + 21);
            doc.put(figure, theme.emphasis());
            if doc.at() + 2 + text::str_width(&note) + MARGIN <= doc.width {
                doc.put(format!("  {note}"), theme.faint());
            }
        }
        return;
    }
    let [tokens, time, value] = &figures;
    for (words, style) in [
        ([tokens.0, time.0, value.0], theme.muted()),
        ([&tokens.1, &time.1, &value.1], theme.emphasis()),
        ([&tokens.2, &time.2, &value.2], theme.faint()),
    ] {
        doc.lines.push(Line::default());
        for (at, words) in words.into_iter().enumerate() {
            doc.pad_to(LABEL_COL + COLUMN * at).put(words, style);
        }
    }
}

/// Tokens by day, or by hour for today, stacked by provider, with the
/// amounts at the right.
fn chart(doc: &mut Doc, activity: &ActivityPage) {
    let theme = doc.theme;
    let width = doc.width;
    let bars = &activity.bars;
    let totals: Vec<u64> = bars.iter().map(total).collect();
    let Some(tallest) = totals.iter().copied().max().filter(|most| *most > 0) else {
        return;
    };
    doc.lines.push(Line::from(" ".repeat(LABEL_COL)));
    for part in &activity.providers {
        doc.put("■ ", theme.provider(part.colour));
        doc.put(format!("{}   ", part.provider_name), theme.muted());
    }
    let step = tick_step(tallest);
    let steps = tallest.div_ceil(step);
    let top = step * steps;
    let between = CHART_ROWS.div_ceil(steps as usize);
    let rows = between * steps as usize;
    const MARKS_WIDTH: usize = 7;
    let room = width.saturating_sub(LABEL_COL + MARGIN + MARKS_WIDTH);
    let slot = (room / bars.len().max(1)).clamp(1, 12);
    let bar_width = match slot {
        1 => 1,
        slot => (slot - 1).min(8),
    };
    let cells: Vec<Vec<Cell>> = bars
        .iter()
        .map(|bar| stack(&bar.parts, top, rows))
        .collect();
    let columns = |at: usize| LABEL_COL + at * slot;
    for row in 0..rows {
        doc.lines.push(Line::default());
        for (at, cells) in cells.iter().enumerate() {
            doc.pad_to(columns(at));
            let Cell { glyph, ink, behind } = cells[rows - 1 - row];
            let style = Style {
                bg: behind.and_then(|colour| theme.provider(colour).fg),
                ..theme.provider(ink)
            };
            doc.put(glyph.to_string().repeat(bar_width), style);
        }
        // An amount is marked on the row whose upper edge it is.
        if row.is_multiple_of(between) {
            doc.pad_to(LABEL_COL + slot * bars.len() + 1);
            doc.put(
                text::total(step * (steps - (row / between) as u64)),
                theme.faint(),
            );
        }
    }
    let across = slot * bars.len() - (slot - bar_width);
    doc.lines.push(Line::from(" ".repeat(LABEL_COL)));
    doc.put("─".repeat(across), theme.hairline());
    let mut labels = Line::default();
    for (at, bar) in bars.iter().enumerate() {
        let Some(label) = bar_label(bar.starts_at_ms, activity.range, at, bars.len(), slot) else {
            continue;
        };
        // The last one is drawn back from the edge rather than cut.
        let from = columns(at)
            .min((LABEL_COL + across + MARKS_WIDTH).saturating_sub(text::str_width(&label)));
        if at > 0 && from <= text::line_width(&labels) {
            continue;
        }
        text::pad_to(&mut labels, from);
        push(&mut labels, label, theme.faint(), width);
    }
    doc.lines.push(labels);
}

fn lists(doc: &mut Doc, activity: &ActivityPage, one_account: bool) {
    list(
        doc,
        "By model",
        activity
            .models
            .iter()
            .map(|model| (model.name.clone(), String::new(), model.used, None)),
    );
    list(
        doc,
        "By repository",
        activity.repositories.iter().map(|of| {
            let note = match of.agents {
                1 => "1 agent".to_owned(),
                many => format!("{many} agents"),
            };
            (of.repository.name.clone(), note, of.used, None)
        }),
    );
    if one_account {
        list(
            doc,
            "Agents",
            activity.agents.iter().map(|agent| {
                let open = agent.open.ready().cloned().map(app_term::TermIntent::Act);
                (
                    agent.used.name.clone(),
                    place_words(&agent.used),
                    agent.used.used,
                    open,
                )
            }),
        );
    }
}

/// What was used, told apart by one thing: most first.
fn list(
    doc: &mut Doc,
    title: &str,
    lines: impl ExactSizeIterator<Item = (String, String, UsedView, Option<app_term::TermIntent>)>,
) {
    if lines.len() == 0 {
        return;
    }
    const TOKENS: usize = 8;
    const COST: usize = 12;
    let theme = doc.theme;
    let width = doc.width;
    heading(doc, title, None);
    let names = width.saturating_sub(MARGIN + TOKENS + COST + 2);
    for (name, note, used, open) in lines {
        doc.line().put("  ", theme.muted());
        let room = names.saturating_sub(LABEL_COL);
        let name = text::ellipsize(&name, room);
        match open {
            Some(intent) => {
                doc.press(&name, theme.text(), intent);
            }
            None => {
                doc.put(name, theme.text());
            }
        }
        let left = names.saturating_sub(doc.at() + 2);
        if !note.is_empty() && left >= 8 {
            doc.put(format!("  {}", text::ellipsize(&note, left)), theme.faint());
        }
        let tokens = text::total(used.tokens);
        doc.pad_to((names + 2 + TOKENS).saturating_sub(text::str_width(&tokens)));
        doc.put(tokens, theme.text());
        let cost = cost_words(&used);
        doc.pad_to((width - MARGIN).saturating_sub(text::str_width(&cost)));
        doc.put(cost, theme.muted());
    }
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
        AccountOn::Sandboxes => "in sandboxes".to_owned(),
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
        AccountOn::AnyDevice | AccountOn::Sandboxes => "No limits reported",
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
fn missing_words(activity: &ActivityPage) -> Option<String> {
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
