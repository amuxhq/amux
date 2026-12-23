//! The Usage part: the accounts beside the middle, and in the middle what is
//! left of them and what the agents used.

use std::time::Duration;

use app_core::usage::{
    AccountLine, AccountPage, ActivityPage, ListLine, RedeemQuestion, RedeemStanding, ResetLine,
    Summed, UsageList, UsagePage,
};
use app_core::{ActivityRange, LimitStanding, LimitView, ProviderPart, UsageAccount, UsedView};
use app_desk::DeskScreen;
use gui::color::Shade;
use gui::el::{
    Align, El, Offer, Opens, by_hand, column, layers, mark, maybe, nothing, row, scroll, space,
    words,
};
use gui::geom::rect;
use gui::text::span;
use gui::window::accesskit::Role;

use crate::controls::{
    Controls, Tone, button, harmless, line_across, listed, segmented, small_button, spinner,
    waiting,
};
use crate::forms::{card, group, line, wide_page};
use crate::marks::provider_mark;
use crate::theme::*;
use crate::tile::{provider_tile, tile};
use crate::words::{Now, keys_said, offer, usage as said};
use crate::{Do, icons, middle};

/// The widest the page is: its chart and figures take more than a page of
/// settings does.
const WIDEST: f32 = 760.0;
const PLOT: f32 = 170.0;
/// From the plot to the dates under it, and their height.
const UNDER: f32 = 20.0;
const AXIS: f32 = 40.0;
/// How many of a list show before the rest are asked for.
const FEW: usize = 6;

/// The list beside the middle: the whole, then each account, those signed in
/// to first.
pub fn accounts(desk: &DeskScreen) -> El<Do> {
    let Some(page) = &desk.pages.usage else {
        return waiting("Loading usage");
    };
    let open = page.open.as_ref().map(|open| &open.account.key);
    let close = page.open.as_ref().map(|open| offer(&open.close));
    let shown = row([
        middle(mark(icons::USAGE, 17.0, SECONDARY)).size(28.0, 28.0),
        words(span("Overview", ROW.weight(MEDIUM), TEXT)).lines(1),
    ])
    .gap(10.0)
    .height(44.0)
    .pad_xy(10.0, 0.0);
    let overview = listed(shown, open.is_none()).name("Overview");
    let overview = match close {
        Some(close) => overview.press(close),
        None => overview,
    };
    let section = |title: &'static str, signed_in: bool| {
        let rows: Vec<_> = page
            .accounts
            .iter()
            .filter(|line| line.account.signed_in == signed_in)
            .map(|line| account_row(line, open == Some(&line.account.key)))
            .collect();
        maybe((!rows.is_empty()).then_some(rows), |rows| {
            let title = words(span(title, CAPTION.weight(SEMIBOLD), TERTIARY)).lines(1);
            let title = column([title]).pads([16.0, 6.0, 6.0, 6.0]);
            column([title, column(rows).gap(2.0)])
        })
    };
    let top = row([words(span("Usage", ROW.weight(MEDIUM), SECONDARY)).lines(1)])
        .height(BAR)
        .pads([0.0, 8.0, 0.0, 14.0]);
    let list = column([
        column([overview]).pads([6.0, 0.0, 0.0, 0.0]),
        section("Accounts", true),
        section("Signed out", false),
    ])
    .gap(2.0)
    .pads([0.0, 8.0, 8.0, 8.0]);
    column([top, scroll("usage accounts", list)])
        .grow_down()
        .name("Usage")
}

fn account_row(line: &AccountLine, lit: bool) -> El<Do> {
    let account = &line.account;
    let left = account.tightest();
    let name = words(span(
        account.provider_name.clone(),
        ROW.weight(MEDIUM),
        TEXT,
    ))
    .lines(1);
    let end = maybe(left, |limit| {
        let ink = ink(limit.standing, SECONDARY);
        words(span(said::left(limit), SMALL.even_digits(), ink))
            .lines(1)
            .stiff()
    });
    let detail = said::detail(account);
    let shown = row([
        provider_tile(&account.provider, &account.provider_name, 28.0),
        column([
            row([name, space().least(4.0, 0.0), end]).gap(6.0),
            words(span(detail.clone(), SMALL, SECONDARY)).lines(1),
        ])
        .gap(3.0)
        .grow(),
    ])
    .gap(10.0)
    .height(54.0)
    .pad_xy(10.0, 0.0);
    let spoken = [
        Some(account.provider_name.clone()),
        left.map(said::left),
        Some(detail),
    ];
    let spoken: Vec<_> = spoken.into_iter().flatten().collect();
    listed(shown, lit)
        .id(&account.key.0)
        .name(spoken.join(", "))
        .press(offer(&line.open))
}

/// Every account signed in to and every window of it, to look at beside the
/// rail. None while there is none.
pub fn glance(desk: &DeskScreen, mac: bool, tall: f32, now: &Now) -> Option<El<Do>> {
    let usage = desk.frame.usage.as_deref()?;
    let accounts: Vec<_> = usage.accounts.iter().filter(|it| it.signed_in).collect();
    if accounts.is_empty() {
        return None;
    }
    let mut rows = Vec::new();
    for account in accounts {
        if !rows.is_empty() {
            rows.push(line_across());
        }
        let at = desk
            .frame
            .usage_at
            .iter()
            .find(|at| at.account == account.key);
        let open = at.map_or(Offer::Hidden, |at| offer(&at.open));
        rows.push(glanced(account, now).press(open));
    }
    let keys = keys_said("⌘3", mac);
    let all = row([
        words(span("Open Usage", BODY, TEXT)),
        space(),
        words(span(keys, BODY, TERTIARY)),
    ])
    .height(30.0)
    .pad_xy(10.0, 0.0)
    .lights()
    .round(CONTROL)
    .name("Open Usage")
    .press(offer(&desk.frame.menu.usage));
    let most = (tall - 80.0).max(220.0);
    Some(
        column([
            scroll("usage glance", column(rows)).most_height(most),
            line_across(),
            column([all]).pad(4.0),
        ])
        .width(340.0)
        .fill(CARD)
        .border(1.0, LINE)
        .round(CARD_CORNER)
        .shadow(FLOATING)
        .clip(),
    )
}

fn glanced(account: &UsageAccount, now: &Now) -> El<Do> {
    let badge = provider_mark(&account.provider, 14.0, TEXT);
    let head = row([
        maybe(badge, |it| it),
        words(span(
            account.provider_name.clone(),
            BODY.weight(MEDIUM),
            TEXT,
        ))
        .lines(1)
        .stiff(),
        words(span(said::detail(account), SMALL, SECONDARY)).lines(1),
    ])
    .gap(8.0)
    .cross(Align::Middle);
    let limits = match account.limits.is_empty() {
        true => vec![words(span(said::no_limits(account), SMALL, SECONDARY))],
        false => account
            .limits
            .iter()
            .map(|limit| limit_line(limit, now))
            .collect(),
    };
    let resets = maybe(said::to_redeem(account), |resets| {
        row([
            mark(icons::REFRESH_CW, 12.0, SECONDARY),
            words(span(resets, SMALL, SECONDARY)),
        ])
        .gap(6.0)
        .cross(Align::Middle)
    });
    column([head].into_iter().chain(limits).chain([resets]))
        .gap(10.0)
        .pad(14.0)
        .lights()
        .id(&account.key.0)
        .name(format!(
            "{}, {}",
            account.provider_name,
            said::detail(account)
        ))
}

/// What is in the middle beside the accounts.
pub fn usage_middle(desk: &DeskScreen, now: &Now) -> El<Do> {
    let Some(page) = &desk.pages.usage else {
        return nothing();
    };
    if page.loading {
        return waiting("Loading usage").grow();
    }
    let top = match &page.open {
        Some(open) => account(open, now),
        None => vec![overview(page, now)],
    };
    let parts = top.into_iter().chain([activity(page, now)]);
    let key = page.open.as_ref().map(|open| open.account.key.0.clone());
    column([wide_page(("usage", key), WIDEST, parts)])
        .grow_down()
        .grow()
}

/// Every account signed in to, by the window it is nearest running out of.
fn overview(page: &UsagePage, now: &Now) -> El<Do> {
    let rows = page.accounts.iter().filter(|line| line.account.signed_in);
    let rows: Vec<_> = rows.map(|line| overview_row(line, now)).collect();
    match rows.is_empty() {
        true => nothing(),
        false => group("Limits", rows, ""),
    }
}

fn overview_row(line: &AccountLine, now: &Now) -> El<Do> {
    let account = &line.account;
    let detail = said::detail(account);
    let named = column([
        words(span(
            account.provider_name.clone(),
            BODY.weight(MEDIUM),
            TEXT,
        ))
        .lines(1),
        words(span(detail.clone(), SMALL, SECONDARY)).lines(1),
    ])
    .gap(2.0);
    let meter = match account.tightest() {
        Some(limit) => limit_line(limit, now),
        None => words(span(said::no_limits(account), BODY, TERTIARY)).lines(1),
    };
    let metered = account.tightest().is_some();
    let kids = [
        provider_tile(&account.provider, &account.provider_name, 28.0),
        named,
        meter,
        mark(icons::CHEVRON_RIGHT, 14.0, QUATERNARY),
    ];
    // The meter is half the row whatever the words beside it take, so that
    // the meters line up.
    by_hand(kids, move |room| {
        const APART: f32 = 12.0;
        // Half of the row with its padding.
        let meter = match metered {
            true => ((room.width + 24.0) * 0.5).clamp(250.0, 340.0),
            false => room.natural(2),
        };
        let named = (room.width - 28.0 - 14.0 - meter - 3.0 * APART).max(0.0);
        let widths = [28.0, named, meter, 14.0];
        let heights: [f32; 4] = std::array::from_fn(|kid| room.height_at(kid, widths[kid]));
        let tall = heights.into_iter().fold(0.0, f32::max);
        let mut x = 0.0;
        for kid in 0..4 {
            let y = (tall - heights[kid]) / 2.0;
            room.put(kid, rect(x, y, widths[kid], heights[kid]));
            x += widths[kid] + APART;
        }
        tall
    })
    .pads([12.0, 10.0, 12.0, 14.0])
    .lights()
    .id(&account.key.0)
    .name(format!("{}, {detail}", account.provider_name))
    .press(offer(&line.open))
}

/// The open account: who it is, every window, and the resets it can redeem.
fn account(open: &AccountPage, now: &Now) -> Vec<El<Do>> {
    let account = &open.account;
    let updated = said::updated(account, now).filter(|_| account.signed_in);
    let head = row([
        maybe(provider_mark(&account.provider, 14.0, SECONDARY), |shown| {
            shown
        }),
        words(span(said::detail(account), BODY, SECONDARY))
            .lines(1)
            .selects(),
        space().least(12.0, 0.0),
        maybe(updated, |updated| {
            words(span(updated, SMALL, TERTIARY)).lines(1)
        }),
    ])
    .gap(8.0);
    let mut parts = vec![head];
    if account.signed_in {
        parts.push(limits(account, now));
    }
    if !open.resets.is_empty() || open.redeem.is_some() {
        let resets = open.resets.iter().map(|line| reset_row(line, now));
        let resets: Vec<_> = resets.collect();
        parts.push(
            column([
                match resets.is_empty() {
                    true => nothing(),
                    false => group("Resets to redeem", resets, ""),
                },
                maybe(open.redeem.as_ref(), standing),
            ])
            .gap(8.0),
        );
    }
    parts
}

fn limits(account: &UsageAccount, now: &Now) -> El<Do> {
    let rows: Vec<_> = match account.limits.is_empty() {
        true => vec![
            column([words(span(said::no_limits(account), BODY, SECONDARY))]).pad_xy(14.0, 12.0),
        ],
        false => account
            .limits
            .iter()
            .map(|limit| column([limit_line(limit, now)]).pad_xy(14.0, 12.0))
            .collect(),
    };
    group("Limits", rows, "")
}

fn reset_row(line_of: &ResetLine, now: &Now) -> El<Do> {
    let expires = said::expires(&line_of.reset, now);
    let name = said::reset(&line_of.reset).to_owned();
    let said_of = column([
        words(span(name, BODY, TEXT)).lines(1),
        maybe(expires, |expires| {
            words(span(expires, SMALL, SECONDARY)).lines(1)
        }),
    ])
    .gap(2.0);
    let redeem = small_button("Redeem…", Tone::Quiet, offer(&line_of.redeem));
    line(said_of, [redeem])
        .pad_xy(14.0, 10.0)
        .id(&line_of.reset.id)
}

fn standing(standing: &RedeemStanding) -> El<Do> {
    let plain = |said: &str, ink| words(span(said.to_owned(), BODY, ink)).selects().grow();
    let shown = match standing {
        RedeemStanding::UnderWay => {
            row([spinner("Redeeming"), plain("Redeeming…", SECONDARY)]).gap(8.0)
        }
        RedeemStanding::Came(outcome) => plain(said::redeemed(*outcome), SECONDARY),
        RedeemStanding::MayHave => plain(
            "Its device didn’t answer, so it may have been redeemed. You can redeem again once \
             what’s left has been read.",
            SECONDARY,
        ),
        RedeemStanding::Failed(why) => plain(why, FAILURE),
    };
    column([shown]).pad_xy(2.0, 0.0)
}

/// Whether to redeem, which the key that asked must not answer.
pub fn redeems(question: &RedeemQuestion) -> El<Do> {
    crate::controls::alert(
        "Redeem this reset?".to_owned(),
        said::redeem_warning(&question.account),
        vec![
            harmless("Cancel", offer(&question.no)),
            button("Redeem", Tone::Primary, offer(&question.yes)),
        ],
    )
}

/// How what is left is coloured in words: `plain` while there is room.
pub fn ink(standing: LimitStanding, plain: Shade) -> Shade {
    match standing {
        LimitStanding::Fine => plain,
        LimitStanding::NearlyOut => NEARLY_OUT,
        LimitStanding::Blocked => FAILURE,
    }
}

/// One window: its name, what is left of it, and when it starts again or
/// runs out first.
pub fn limit_line(limit: &LimitView, now: &Now) -> El<Do> {
    let window = said::window(limit);
    let resets = said::resets(limit, now);
    let left = said::left(limit);
    let pace = said::pace(limit, now);
    let spoken = [
        Some(window.clone()),
        Some(left.clone()),
        resets.clone(),
        pace.clone(),
    ];
    let spoken: Vec<_> = spoken.into_iter().flatten().collect();
    let head = row([
        words(span(window, BODY, TEXT)).lines(1),
        space().least(8.0, 0.0),
        maybe(resets, |resets| {
            words(span(resets, SMALL, SECONDARY)).lines(1)
        }),
        words(span(left, BODY.even_digits(), ink(limit.standing, TEXT)))
            .lines(1)
            .stiff(),
    ])
    .gap(8.0);
    let pace = maybe(pace, |pace| words(span(pace, SMALL, SECONDARY)));
    column([head, meter(limit), pace])
        .gap(5.0)
        .name(spoken.join(", "))
        .role(Role::Group)
}

/// What is left of a window, filled from the left, with a tick where it would
/// stand had it been used evenly since it started.
fn meter(limit: &LimitView) -> El<Do> {
    let tint = match limit.standing {
        LimitStanding::Fine => SECONDARY,
        LimitStanding::NearlyOut => NEARLY_OUT_FILL,
        LimitStanding::Blocked => FAILURE,
    };
    let track = match limit.standing {
        LimitStanding::Blocked => tint.alpha(89, 89),
        _ => TEXT.alpha(26, 26),
    };
    let left = f32::from(limit.left_percent) / 100.0;
    let even = limit
        .pace
        .map(|pace| f32::from(pace.even_left_percent) / 100.0);
    let bar = |shade| column([]).round(2.5).fill(shade);
    let kids = [
        bar(track),
        bar(tint),
        maybe(even, |_| column([]).round(1.0).fill(TEXT)),
    ];
    let meter = by_hand(kids, move |room| {
        let width = room.width;
        room.put(0, rect(0.0, 3.0, width, 5.0));
        if left > 0.0 {
            room.put(1, rect(0.0, 3.0, (width * left).max(5.0).min(width), 5.0));
        }
        if let Some(even) = even {
            let x = (width * even - 1.0).clamp(0.0, (width - 2.0).max(0.0));
            room.put(2, rect(x, 0.0, 2.0, 11.0));
        }
        11.0
    });
    match even {
        Some(_) => meter.help("The mark is where an even pace would be"),
        None => meter,
    }
}

/// What the agents used over the range picked.
fn activity(page: &UsagePage, now: &Now) -> El<Do> {
    let activity = page.shown_activity().map(|it| &**it);
    let missing = activity.and_then(said::missing);
    let ranges = page.ranges.iter().map(|line| {
        let name = said::range(line.range);
        (name, line.picked, offer(&line.pick))
    });
    let head = row([
        words(span("Activity", READING.weight(SEMIBOLD), TEXT))
            .lines(1)
            .stiff(),
        maybe(missing, |missing| {
            let names = activity.map(|it| it.missing.join(", "));
            words(span(missing, SMALL, SECONDARY))
                .lines(1)
                .help(names.unwrap_or_default())
        }),
        space(),
        segmented("Range", ranges, 72.0),
    ])
    .gap(10.0);
    let shown = match activity {
        None => vec![middle(words(span("Asking your devices…", BODY, SECONDARY))).height(240.0)],
        Some(activity) if activity.summed != Summed::Some => vec![card([middle(words(span(
            said::nothing_used(activity),
            BODY,
            SECONDARY,
        )))
        .height(120.0)
        .pad_xy(16.0, 0.0)])],
        Some(activity) => vec![
            figures(&activity.used, activity.agents.len()),
            chart(activity, now),
            column(lists(page, activity))
                .gap(26.0)
                .pads([14.0, 0.0, 0.0, 0.0]),
        ],
    };
    column([head].into_iter().chain(shown)).gap(12.0)
}

/// Three figures of the whole, each as wide as the others.
fn figures(used: &UsedView, agents: usize) -> El<Do> {
    let figure = |name: &str, figure: String, note: Option<String>| {
        let note = note.unwrap_or_default();
        let spoken = [name, &figure, &note];
        let spoken: Vec<_> = spoken.into_iter().filter(|it| !it.is_empty()).collect();
        let spoken = spoken.join(", ");
        column([
            words(span(name.to_owned(), SMALL, SECONDARY)),
            words(span(figure, HEADING.weight(SEMIBOLD), TEXT)).lines(1),
            // Its room is kept where there is nothing to say, so the three
            // stand level.
            words(span(
                if note.is_empty() {
                    " ".to_owned()
                } else {
                    note
                },
                SMALL,
                TERTIARY,
            ))
            .lines(1),
        ])
        .gap(4.0)
        .pad(14.0)
        .fill(CARD)
        .border(1.0, LINE)
        .round(CARD_CORNER)
        .name(spoken)
        .role(Role::Group)
    };
    let kids = [
        figure("Tokens", said::tokens(used.tokens), said::cached(used)),
        figure(
            "Time working",
            said::working(used.work_ms),
            (agents > 0).then(|| said::across(agents)),
        ),
        figure(
            "Value at API prices",
            said::cost(used),
            said::cost_note(used).map(str::to_owned),
        ),
    ];
    by_hand(kids, |room| {
        const APART: f32 = 10.0;
        let count = room.count();
        let width = (room.width - APART * (count - 1) as f32) / count as f32;
        let tall = (0..count)
            .map(|kid| room.height_at(kid, width))
            .fold(0.0, f32::max);
        for kid in 0..count {
            let x = kid as f32 * (width + APART);
            room.put(kid, rect(x, 0.0, width, tall));
        }
        tall
    })
}

fn colour(rgb: u32) -> Shade {
    Shade::hex(rgb, rgb)
}

fn swatch(part: &ProviderPart) -> El<Do> {
    column([])
        .size(9.0, 9.0)
        .round(2.5)
        .fill(colour(part.colour))
        .stiff()
}

/// Tokens by day, or by hour for today, stacked by provider.
fn chart(activity: &ActivityPage, now: &Now) -> El<Do> {
    let total = |parts: &[ProviderPart]| parts.iter().map(|it| it.used.tokens).sum::<u64>();
    let tallest = activity.bars.iter().map(|bar| total(&bar.parts)).max();
    let tallest = tallest.unwrap_or(0) as f64;
    let step = said::step(tallest);
    let steps = match tallest > 0.0 {
        true => (tallest / step - 1e-9).ceil() as usize,
        false => 0,
    };
    let top = step * steps.max(1) as f64;

    let used = activity.providers.iter().filter(|it| it.used.tokens > 0);
    let legend: Vec<_> = used.collect();
    let legend = match legend.len() > 1 {
        true => row(legend.iter().map(|part| {
            let name = words(span(part.provider_name.clone(), SMALL, SECONDARY)).lines(1);
            row([swatch(part), name]).gap(5.0)
        }))
        .gap(14.0),
        false => nothing(),
    };
    let head = row([
        words(span("Tokens", SMALL, SECONDARY)).lines(1),
        space(),
        legend,
    ]);

    let count = activity.bars.len();
    let mut kids = Vec::new();
    // The lines across, then the bars over them, then what is written beside
    // and under.
    for at in 0..=steps {
        let shade = if at == 0 { TEXT.alpha(46, 46) } else { LINE };
        kids.push(column([]).fill(shade));
    }
    let shares: Vec<f32> = (0..=steps)
        .map(|at| (step * at as f64 / top) as f32)
        .collect();
    for bar in &activity.bars {
        let parts: Vec<(u32, f32)> = bar
            .parts
            .iter()
            .filter(|part| part.used.tokens > 0)
            .map(|part| (part.colour, (part.used.tokens as f64 / top) as f32))
            .collect();
        let spoken = bar_spoken(bar, activity.range, now);
        let column = stack(parts).name(spoken).role(Role::Image);
        kids.push(match bar.parts.is_empty() {
            true => column,
            false => column.hover(HOVER).glances(
                Opens::After(Align::Start),
                Duration::ZERO,
                bar_card(bar, activity.range, now),
            ),
        });
    }
    for at in 0..=steps {
        let label = said::short(step * at as f64);
        kids.push(words(span(label, CAPTION.even_digits(), TERTIARY)).lines(1));
    }
    let mut labelled = Vec::new();
    for (at, bar) in activity.bars.iter().enumerate() {
        if let Some(label) = said::bar_label(bar, activity.range, at, count, now) {
            labelled.push(at);
            kids.push(words(span(label, CAPTION, TERTIARY)).lines(1));
        }
    }
    let plot = by_hand(kids, move |room| {
        let width = (room.width - AXIS - 8.0).max(0.0);
        let slot = width / count.max(1) as f32;
        let mut kid = 0;
        for share in &shares {
            let y = (PLOT - PLOT * share - 1.0).max(0.0);
            room.put(kid, rect(0.0, y, width, 1.0));
            kid += 1;
        }
        for bar in 0..count {
            room.put(kid, rect(slot * bar as f32, 0.0, slot, PLOT));
            kid += 1;
        }
        for share in &shares {
            let (wide, tall) = (room.natural(kid), room.height_at(kid, AXIS));
            let y = PLOT - PLOT * share - tall / 2.0;
            room.put(kid, rect(width + 8.0, y, wide.min(AXIS), tall));
            kid += 1;
        }
        for bar in &labelled {
            let (wide, tall) = (room.natural(kid), room.height_at(kid, room.width));
            // Under its bar, but not past either end of the plot.
            let x = slot * (*bar as f32 + 0.5) - wide / 2.0;
            let x = x.min(width - wide).max(0.0);
            room.put(kid, rect(x, PLOT + 6.0, wide, tall));
            kid += 1;
        }
        PLOT + UNDER
    });
    column([head, plot])
        .gap(12.0)
        .pad(14.0)
        .fill(CARD)
        .border(1.0, LINE)
        .round(CARD_CORNER)
}

/// What one bar is, while the pointer is on it: all of its tokens, and each
/// provider's, the topmost first as they are stacked.
fn bar_card(bar: &app_core::ActivityBar, range: ActivityRange, now: &Now) -> El<Do> {
    let tokens: u64 = bar.parts.iter().map(|it| it.used.tokens).sum();
    let counted = |tokens: u64, ink: Shade| {
        words(span(said::tokens(tokens), SMALL.even_digits(), ink))
            .lines(1)
            .stiff()
    };
    let head = row([
        words(span(
            said::bar_title(bar, range, now),
            SMALL.weight(MEDIUM),
            TEXT,
        ))
        .lines(1),
        space().least(8.0, 0.0),
        counted(tokens, TEXT),
    ]);
    let parts: Vec<_> = match bar.parts.len() {
        1 => vec![words(span(bar.parts[0].provider_name.clone(), SMALL, SECONDARY)).lines(1)],
        _ => bar
            .parts
            .iter()
            .rev()
            .map(|part| {
                let name = words(span(part.provider_name.clone(), SMALL, SECONDARY)).lines(1);
                row([
                    swatch(part),
                    name,
                    space().least(8.0, 0.0),
                    counted(part.used.tokens, SECONDARY),
                ])
                .gap(6.0)
                .cross(Align::Middle)
            })
            .collect(),
    };
    column([head].into_iter().chain(parts))
        .gap(5.0)
        .pad(10.0)
        .width(168.0)
        .fill(CARD)
        .border(1.0, LINE)
        .round(CONTROL)
        .shadow(FLOATING)
}

fn bar_spoken(bar: &app_core::ActivityBar, range: ActivityRange, now: &Now) -> String {
    let tokens: u64 = bar.parts.iter().map(|it| it.used.tokens).sum();
    let title = said::bar_title(bar, range, now);
    let mut spoken = format!("{title}: {} tokens", said::tokens(tokens));
    if bar.parts.len() > 1 {
        let parts = bar.parts.iter();
        let parts =
            parts.map(|it| format!("{} {}", it.provider_name, said::tokens(it.used.tokens)));
        spoken = format!("{spoken}. {}", parts.collect::<Vec<_>>().join(", "));
    }
    spoken
}

/// One bar: each provider's part on the last, the topmost with round
/// corners.
fn stack(parts: Vec<(u32, f32)>) -> El<Do> {
    let count = parts.len();
    let kids: Vec<_> = parts
        .iter()
        .enumerate()
        .map(|(at, (rgb, _))| {
            let bar = column([]).fill(colour(*rgb));
            match at + 1 == count {
                true => bar.rounds([3.0, 3.0, 0.0, 0.0]),
                false => bar,
            }
        })
        .collect();
    by_hand(kids, move |room| {
        let wide = (room.width * 0.62).clamp(3.0, 28.0);
        let x = (room.width - wide) / 2.0;
        let mut bottom = PLOT;
        for (at, (_, share)) in parts.iter().enumerate() {
            let apart = if at + 1 == count { 0.0 } else { 2.0 };
            let tall = (PLOT * share - apart).max(1.5);
            room.put(at, rect(x, bottom - tall, wide, tall));
            bottom -= tall + 2.0;
        }
        PLOT
    })
}

/// The same work told apart by model, repository and, on an account's page,
/// agent: most first.
fn lists(page: &UsagePage, activity: &ActivityPage) -> Vec<El<Do>> {
    let models = activity.models.iter().map(|model| {
        let mark = provider_mark(&model.provider, 14.0, TEXT);
        let mark = maybe(mark, |mark| mark);
        used_row(mark, &model.name, "", &model.used, false, Offer::Hidden)
    });
    let repositories = activity.repositories.iter().map(|of| {
        let mark = tile(Some(&of.repository), false, 16.0);
        let note = said::agents(of.agents);
        used_row(
            mark,
            &of.repository.name,
            &note,
            &of.used,
            false,
            Offer::Hidden,
        )
    });
    let agents = activity.agents.iter().map(|line| {
        let agent = &line.used;
        let mark = tile(agent.repository.as_ref(), false, 16.0);
        let mark = mark.fade(if agent.deleted { 0.5 } else { 1.0 });
        let note = said::place(agent);
        let open = offer(&line.open);
        used_row(mark, &agent.name, &note, &agent.used, agent.deleted, open)
    });
    let agents: Vec<_> = match page.open {
        Some(_) => agents.collect(),
        None => Vec::new(),
    };
    [
        (UsageList::Models, "By model", models.collect()),
        (
            UsageList::Repositories,
            "By repository",
            repositories.collect(),
        ),
        (UsageList::Agents, "Agents", agents),
    ]
    .into_iter()
    .filter(|(_, _, rows): &(_, _, Vec<_>)| !rows.is_empty())
    .map(|(list, title, rows)| {
        let line = page.lists.iter().find(|line| line.list == list);
        group(title, few(rows, line), "")
    })
    .collect()
}

/// The first few of a list, and the rest behind a press.
fn few(mut rows: Vec<El<Do>>, line: Option<&ListLine>) -> Vec<El<Do>> {
    let count = rows.len();
    let Some(line) = line.filter(|line| !line.whole && count > FEW) else {
        return rows;
    };
    rows.truncate(FEW);
    let name = format!("Show all {count}");
    let shown = row([words(span(name.clone(), BODY, SECONDARY)).lines(1)])
        .height(34.0)
        .pad_xy(14.0, 0.0)
        .lights()
        .name(name)
        .press(offer(&line.show_all));
    rows.push(shown);
    rows
}

fn used_row(
    shown: El<Do>,
    name: &str,
    note: &str,
    used: &UsedView,
    quiet: bool,
    open: Offer<Do>,
) -> El<Do> {
    let tokens = said::tokens(used.tokens);
    let cost = said::cost(used);
    let spoken = [name, note, &tokens, &cost];
    let spoken: Vec<_> = spoken.into_iter().filter(|it| !it.is_empty()).collect();
    let spoken = spoken.join(", ");
    let ink = if quiet { SECONDARY } else { TEXT };
    let cost_ink = match used.cost_micros {
        Some(_) => SECONDARY,
        None => TERTIARY,
    };
    let row_of = row([
        layers([shown]).size(16.0, 16.0).stiff(),
        words(span(name.to_owned(), BODY, ink)).lines(1),
        maybe((!note.is_empty()).then_some(note), |note| {
            words(span(note.to_owned(), SMALL, TERTIARY)).lines(1)
        }),
        space().least(12.0, 0.0),
        words(span(tokens, BODY.even_digits(), TEXT))
            .lines(1)
            .stiff(),
        row([
            space(),
            words(span(cost, BODY.even_digits(), cost_ink)).lines(1),
        ])
        .width(76.0)
        .stiff(),
    ])
    .gap(10.0)
    .height(36.0)
    .pad_xy(14.0, 0.0)
    .name(spoken);
    match open {
        Offer::Hidden => row_of.role(Role::Group),
        open => row_of.lights().press(open),
    }
}
