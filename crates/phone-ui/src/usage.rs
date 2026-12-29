//! What is left of each provider account, and what the agents used.

use app_core::usage::{
    AccountLine, AccountPage, ActivityPage, Charged, CompanyCharges, HoursLeft, RedeemQuestion,
    RedeemStanding, SandboxCharges, Summed, UsagePage,
};
use app_core::{ActivityRange, LimitStanding, LimitView, UsageAccount, UsedView};
use gui::color::Shade;
use gui::el::{El, Offer, Opens, column, mark, maybe, nothing, row, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::chart::{self, Meter, Plot, meter, swatch_colour};
use ui_parts::look::{MEDIUM, SEMIBOLD};
use ui_parts::marks::provider_mark;
use ui_parts::said::offer;
use ui_parts::tile::{initial, tile};
use ui_parts::{icons, usage as said};

use crate::FromApp;
use crate::controls::{Tone, button, segmented};
use crate::does::Do;
use crate::look::*;
use crate::rows::*;

/// How many of a list show before the rest are asked for.
const FEW: usize = 5;

/// The accounts and what was used on all of them.
pub fn usage(view: &UsagePage, app: &FromApp) -> El<Do> {
    let look = app.look;
    let accounts = (!view.accounts.is_empty()).then(|| {
        let rows = view.accounts.iter().map(|line| summary(line, app));
        column([section(look, "Subscriptions", None), group(look, 0.0, rows)]).gap(8.0)
    });
    let mut parts = vec![
        heading(look, "Usage", None),
        maybe(accounts, |accounts| accounts),
        maybe(view.sandboxes.as_ref(), |it| sandboxes(it, app)),
    ];
    let shown = view.activity.as_deref();
    parts.extend(activity(view, shown, app));
    page(app, "usage", parts)
}

/// One account's own page.
pub fn account(view: &UsagePage, open: &AccountPage, app: &FromApp) -> El<Do> {
    let look = app.look;
    let account = &open.account;
    let updated = said::updated(account, app.now);
    let limits = account.limits.iter();
    let limits: Vec<_> = limits.map(|limit| window(look, limit, app)).collect();
    let limits = match limits.is_empty() {
        true => vec![words(span(said::no_limits(account), look.detail, MUTED))],
        false => limits,
    };
    let resets = open.resets.iter().map(|line_of| {
        let name = said::reset(&line_of.reset);
        let expires = said::expires(&line_of.reset, app.now);
        let what = self::named(look, name, expires.as_deref());
        let redeem = match offer(&line_of.redeem) {
            Offer::Hidden => nothing(),
            does => pill(look, "Redeem…")
                .name(format!("Redeem {name}"))
                .press(does),
        };
        line_in(look, 0.0, nothing(), what, redeem)
    });
    let resets: Vec<_> = resets.collect();
    let resets = (!resets.is_empty()).then(|| {
        column([
            section(look, "Resets to redeem", None),
            group(look, 0.0, resets),
        ])
        .gap(8.0)
    });
    let out_of_reach = !open.resets.is_empty() && account.redeem_on.is_none();
    let mut parts = vec![
        heading(look, &account.provider_name, Some(&said::detail(account))),
        column([
            section(look, "Limits", updated),
            margin([column(limits).gap(14.0)]),
        ])
        .gap(8.0),
        maybe(resets, |resets| resets),
        maybe(out_of_reach.then_some(()), |()| {
            let why = "No device signed in to this account is in reach.";
            margin([words(span(why, look.caption, FAINT))])
        }),
        maybe(open.redeem.as_ref(), |standing| redeeming(look, standing)),
    ];
    let shown = open.activity.as_deref();
    parts.extend(activity(view, shown, app));
    page(app, "account", parts)
}

/// Asked before a reset is spent: it cannot be had back.
pub fn redeem(question: &RedeemQuestion, app: &FromApp) -> El<Do> {
    let look = app.look;
    let content = vec![
        words(span("Redeem this reset?", look.title, INK)).role(Role::Heading),
        words(span(
            said::redeem_warning(&question.account),
            look.body,
            MUTED,
        )),
    ];
    let foot = vec![
        button(look, "Redeem", Tone::First, offer(&question.yes)),
        button(look, "Cancel", Tone::Beside, offer(&question.no)),
    ];
    asking(app, "redeem", content, foot)
}

fn named(look: &Look, name: &str, under: Option<&str>) -> El<Do> {
    crate::rows::said(look, name, look.body, INK, under)
}

/// What each company sandboxes run at charges, or has left.
fn sandboxes(of: &SandboxCharges, app: &FromApp) -> El<Do> {
    let look = app.look;
    let rows = of.companies.iter().map(|it| company(it, app));
    let note = words(span(of.note.clone(), look.caption, FAINT));
    column([
        section(look, "Sandboxes", None),
        group(look, 0.0, rows),
        margin([note]),
    ])
    .gap(8.0)
}

fn company(it: &CompanyCharges, app: &FromApp) -> El<Do> {
    let look = app.look;
    let mark_of = mark(icons::CLOUD, look.grown(18.0), MUTED);
    let name = column([
        words(span(it.name.clone(), look.body.weight(SEMIBOLD), INK)),
        maybe((!it.about.is_empty()).then_some(&it.about), |about| {
            words(span(about.clone(), look.caption, MUTED))
        }),
    ])
    .gap(1.0);
    let opens = match offer::<_, Do>(&it.open) {
        Offer::Hidden => nothing(),
        _ => mark(icons::EXTERNAL_LINK, look.grown(14.0), FAINT).stiff(),
    };
    let head = row([mark_of.stiff(), name.grow(), opens]).gap(10.0);
    let under = match &it.figures {
        Charged::Nothing => nothing(),
        Charged::Spent { today, week, .. } => {
            let figure = |name: &str, spent: &Option<String>, ink| {
                let spent = spent.clone().unwrap_or_default();
                row([
                    words(span(name.to_owned(), look.caption, MUTED)).lines(1),
                    words(span(spent, look.body.even_digits(), ink)).lines(1),
                ])
                .gap(8.0)
            };
            row([figure("Today", today, INK), figure("7 days", week, INK)]).gap(24.0)
        }
        Charged::Hours(hours) => hours_window(look, hours, app),
    };
    let whole = column([head, under]).gap(10.0).pad_xy(0.0, 12.0);
    match offer(&it.open) {
        Offer::Hidden => whole,
        does => {
            let spoken = [it.name.clone(), it.about.clone()];
            let spoken = spoken.into_iter().filter(|it| !it.is_empty());
            let spoken = ui_parts::said::facts(spoken);
            whole.held(HELD).name(spoken).press(does)
        }
    }
}

/// An account on the overview: who it is, and its tightest window.
fn summary(line_of: &AccountLine, app: &FromApp) -> El<Do> {
    let look = app.look;
    let account = &line_of.account;
    let mark = provider_mark(&account.provider, look.grown(18.0), INK)
        .unwrap_or_else(|| initial(&look.parts, &account.provider_name, look.grown(18.0), INK));
    let name = column([
        words(span(
            account.provider_name.clone(),
            look.body.weight(SEMIBOLD),
            INK,
        )),
        words(span(said::detail(account), look.caption, MUTED)),
    ])
    .gap(1.0);
    let head = row([mark.stiff(), name.grow(), chevron(look).stiff()]).gap(10.0);
    let under = match account.tightest() {
        Some(limit) => window(look, limit, app),
        None => words(span(said::no_limits(account), look.detail, MUTED)),
    };
    let whole = column([head, under]).gap(10.0).pad_xy(0.0, 12.0);
    let spoken = spoken(account);
    match offer(&line_of.open) {
        Offer::Hidden => whole,
        does => whole.held(HELD).name(spoken).press(does),
    }
}

fn spoken(account: &UsageAccount) -> String {
    let left = account.tightest().map(said::left);
    let parts = [
        Some(account.provider_name.clone()),
        Some(said::detail(account)),
        left,
    ];
    ui_parts::said::facts(parts.into_iter().flatten())
}

fn standing_ink(standing: LimitStanding, plain: Shade) -> Shade {
    match standing {
        LimitStanding::Fine => plain,
        LimitStanding::NearlyOut => NEARLY_OUT,
        LimitStanding::Blocked => REMOVED,
    }
}

/// One window of a limit: its name, when it resets, what is left, and where
/// it is headed.
fn window(look: &Look, limit: &LimitView, app: &FromApp) -> El<Do> {
    let words = [said::window(limit), said::left(limit)];
    let resets = said::resets(limit, app.now);
    metered(look, limit, words, resets, said::pace(limit, app.now))
}

/// The hours a plan has, as a limit is drawn.
fn hours_window(look: &Look, hours: &HoursLeft, app: &FromApp) -> El<Do> {
    let words = ["This month".to_owned(), format!("{} left", hours.left)];
    let resets = Some(said::renews(hours, app.now));
    let under = Some(said::of_hours(hours, app.now));
    metered(look, &hours.window, words, resets, under)
}

fn metered(
    look: &Look,
    limit: &LimitView,
    [name, left]: [String; 2],
    resets: Option<String>,
    under: Option<String>,
) -> El<Do> {
    let name = words(span(name, look.body, INK));
    let resets = resets.map(|resets| words(span(resets, look.caption, MUTED)).lines(1));
    let left = words(span(
        left,
        look.body.even_digits(),
        standing_ink(limit.standing, INK),
    ))
    .lines(1);
    let resets = maybe(resets, |resets| resets);
    let head = match look.stacks() {
        true => column([name, left, resets]).gap(2.0),
        false => row([name.lines(1).grow(), resets.stiff(), left.stiff()]).gap(8.0),
    };
    let meter: El<Do> = meter(
        limit,
        &Meter {
            fine: MUTED,
            nearly_out: NEARLY_OUT_FILL,
            blocked: REMOVED,
            track: INK.alpha(26, 40),
            mark: INK,
            tall: 6.0,
        },
    );
    column([
        head,
        meter,
        maybe(under, |pace| words(span(pace, look.caption, MUTED))),
    ])
    .gap(6.0)
}

fn redeeming(look: &Look, standing: &RedeemStanding) -> El<Do> {
    let (said, ink) = match standing {
        RedeemStanding::UnderWay => return waiting(look, "Redeeming…"),
        RedeemStanding::Came(outcome) => (said::redeemed(*outcome).to_owned(), INK),
        RedeemStanding::MayHave => (
            "No answer came, so it may have been redeemed.".to_owned(),
            MUTED,
        ),
        RedeemStanding::Failed(why) => (why.clone(), REMOVED),
    };
    margin([words(span(said, look.detail, ink))])
}

/// What the agents used over the range picked.
fn activity(view: &UsagePage, shown: Option<&ActivityPage>, app: &FromApp) -> Vec<El<Do>> {
    let look = app.look;
    let ranges = view.ranges.iter().map(|line| {
        let name = said::range(line.range);
        (name, line.picked, offer(&line.pick))
    });
    let whose = shown.and_then(said::whose);
    let head = column([
        section(look, "Activity", whose),
        column([segmented(look, "Range", ranges)]).pad_xy(MARGIN, 0.0),
    ])
    .gap(8.0);
    let mut parts = vec![head];
    let Some(activity) = shown else {
        parts.push(margin([words(span(
            "Asking your devices…",
            look.detail,
            MUTED,
        ))]));
        return parts;
    };
    // An agent that only started has worked, and used nothing.
    if activity.summed != Summed::Some || activity.used.tokens == 0 {
        parts.push(margin([words(span(
            said::nothing_used(activity),
            look.detail,
            MUTED,
        ))]));
        return parts;
    }
    parts.push(figures(look, &activity.used, activity.agents.len()));
    parts.push(chart_of(look, activity, app));
    parts.extend(lists(view, activity, look));
    parts
}

/// The totals, two side by side.
fn figures(look: &Look, used: &UsedView, agents: usize) -> El<Do> {
    let figure = |name: &str, value: String, note: Option<String>| {
        column([
            words(span(name.to_owned(), look.caption, MUTED)),
            words(span(value, look.title.even_digits(), INK)),
            maybe(note, |note| words(span(note, look.caption, FAINT))),
        ])
        .gap(1.0)
        .grow()
    };
    let tokens = figure("Tokens", said::tokens(used.tokens), said::cached(used));
    let working = figure(
        "Time working",
        said::working(used.work_ms),
        Some(said::across(agents)),
    );
    let cost = figure(
        "Value at API prices",
        said::cost(used),
        said::cost_note(used).map(str::to_owned),
    );
    let all = match look.stacks() {
        true => column([tokens, working, cost]).gap(12.0),
        false => column([
            row([tokens, working])
                .gap(12.0)
                .cross(gui::el::Align::Start),
            row([cost]),
        ])
        .gap(12.0),
    };
    margin([all])
}

fn swatch(shade: Shade) -> El<Do> {
    column([]).size(10.0, 10.0).round(3.0).fill(shade).stiff()
}

/// The bars, which a press on one says the figures of.
fn chart_of(look: &Look, activity: &ActivityPage, app: &FromApp) -> El<Do> {
    let used = activity.providers.iter().filter(|it| it.used.tokens > 0);
    let legend = used.map(|part| {
        let name = words(span(part.provider_name.clone(), look.caption, MUTED)).lines(1);
        row([swatch(swatch_colour(part)), name]).gap(5.0)
    });
    let legend = row(legend).gap(14.0);
    let plot_of = Plot {
        tall: 160.0,
        under: look.grown(22.0),
        axis: look.grown(36.0),
        base: INK.alpha(60, 70),
        line: LINE,
        set: look.caption.sized(12.0 * look.text),
        ink: FAINT,
    };
    let now = app.now;
    let range = activity.range;
    let plot = chart::plot(activity, now, &plot_of, |bar, column| {
        match bar.parts.is_empty() {
            true => column,
            false => column.beside_glance(0.35).glances(
                Opens::After(gui::el::Align::Start),
                std::time::Duration::ZERO,
                card(look, bar, range, app),
            ),
        }
    });
    margin([column([legend, plot]).gap(10.0)])
}

/// What one bar is: all of its tokens, and each provider's, the topmost
/// first as they are stacked.
fn card(look: &Look, bar: &app_core::ActivityBar, range: ActivityRange, app: &FromApp) -> El<Do> {
    let tokens: u64 = bar.parts.iter().map(|it| it.used.tokens).sum();
    let counted = |tokens: u64| {
        words(span(said::tokens(tokens), look.detail.even_digits(), INK))
            .lines(1)
            .stiff()
    };
    let title = said::bar_title(bar, range, app.now);
    let head = row([
        words(span(title, look.detail.weight(MEDIUM), INK)).lines(1),
        gui::el::space().least(8.0, 0.0),
        counted(tokens),
    ]);
    let parts = bar.parts.iter().rev().map(|part| {
        let name = words(span(part.provider_name.clone(), look.detail, MUTED)).lines(1);
        row([
            swatch(swatch_colour(part)),
            name,
            gui::el::space().least(8.0, 0.0),
            counted(part.used.tokens),
        ])
        .gap(6.0)
    });
    let card = column(std::iter::once(head).chain(parts))
        .gap(6.0)
        .pad(12.0)
        .width(look.grown(190.0))
        .fill(RAISED)
        .border(look.hair, LINE)
        .round(CONTROL);
    match look.floating() {
        Some(shadow) => card.shadow(shadow),
        None => card,
    }
}

/// The same work told apart by model, repository and agent: most first.
fn lists(view: &UsagePage, activity: &ActivityPage, look: &Look) -> Vec<El<Do>> {
    let side = look.grown(18.0);
    let row_of = |mark: El<Do>, name: &str, note: Option<String>, used: &UsedView, ink: Shade| {
        let name = column([
            words(span(name.to_owned(), look.body, ink))
                .lines(1)
                .cut_middle(),
            maybe(note.filter(|note| !note.is_empty()), |note| {
                words(span(note, look.caption, FAINT)).lines(1)
            }),
        ])
        .gap(1.0);
        let numbers = column([
            words(span(
                said::tokens(used.tokens),
                look.body.even_digits(),
                INK,
            ))
            .lines(1)
            .lines_stand(gui::el::Align::End),
            words(span(said::cost(used), look.caption.even_digits(), MUTED))
                .lines(1)
                .lines_stand(gui::el::Align::End),
        ])
        .gap(1.0);
        line_in(look, 0.0, mark, name, numbers)
    };
    let models = activity.models.iter().map(|model| {
        let mark = provider_mark(&model.provider, side, MUTED)
            .unwrap_or_else(|| initial(&look.parts, &model.name, side, MUTED));
        row_of(mark, &model.name, None, &model.used, INK)
    });
    let repositories = activity.repositories.iter().map(|of| {
        let mark = tile(&look.parts, Some(&of.repository), false, side);
        let note = said::agents(of.agents);
        row_of(mark, &of.repository.name, Some(note), &of.used, INK)
    });
    let agents = activity.agents.iter().map(|agent| {
        let used = &agent.used;
        let mark = tile(&look.parts, used.repository.as_ref(), false, side);
        let ink = if used.deleted { MUTED } else { INK };
        let row = row_of(mark, &used.name, Some(said::place(used)), &used.used, ink);
        match offer(&agent.open) {
            Offer::Hidden => row,
            open => row.held(HELD).name(used.name.clone()).press(open),
        }
    });
    let lists: [(&str, Vec<El<Do>>); 3] = [
        ("By model", models.collect()),
        ("By repository", repositories.collect()),
        ("Agents", agents.collect()),
    ];
    let lines = view.lists.iter().map(Some).chain(std::iter::repeat(None));
    lists
        .into_iter()
        .zip(lines)
        .filter(|((_, rows), _)| !rows.is_empty())
        .map(|((title, mut rows), line_of)| {
            let count = rows.len();
            if let Some(list) = line_of.filter(|list| !list.whole && count > FEW) {
                rows.truncate(FEW);
                let all = format!("Show all {count}");
                let more = words(span(all.clone(), look.detail, MUTED));
                let more = line_in(look, 0.0, nothing(), more, nothing())
                    .held(HELD)
                    .name(all)
                    .press(offer(&list.show_all));
                rows.push(more);
            }
            column([
                section(look, title, None),
                group(look, AFTER_LEAD - PLAIN, rows),
            ])
            .gap(8.0)
        })
        .collect()
}
