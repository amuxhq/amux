//! How what is left of a subscription, and what the agents used, are said.

use app_core::usage::{AccountLine, ActivityPage, HoursLeft, Summed};
use app_core::{
    AccountOn, ActivityBar, ActivityRange, AgentUse, LimitStanding, LimitView, ResetRedeemed,
    ResetView, UsageAccount, UsedView,
};

use crate::said::{Now, count_of, device};

/// "5-hour", "Weekly", "Opus weekly".
pub fn window(limit: &LimitView) -> String {
    let length = match limit.minutes {
        0 => "Limit".to_owned(),
        1_440 => "Daily".to_owned(),
        10_080 => "Weekly".to_owned(),
        days if days % 1_440 == 0 => format!("{}-day", days / 1_440),
        hours if hours % 60 == 0 => format!("{}-hour", hours / 60),
        minutes => format!("{minutes}-minute"),
    };
    match &*limit.scope {
        "" => length,
        scope if limit.minutes == 0 => scope.to_owned(),
        scope => format!("{scope} {}", length.to_lowercase()),
    }
}

/// "29% left", or "Used up" while the provider refuses work.
pub fn left(limit: &LimitView) -> String {
    match limit.standing {
        LimitStanding::Blocked => "Used up".to_owned(),
        _ => format!("{}% left", limit.left_percent),
    }
}

/// "Resets 17:00"; nothing for a window that has not started.
pub fn resets(limit: &LimitView, now: &Now) -> Option<String> {
    let at = limit.resets_at_ms?;
    Some(format!("Resets {}", moment(at, now)))
}

/// "Empty around 16:10 at this pace, 50 min before it resets"; nothing when
/// it lasts until then.
pub fn pace(limit: &LimitView, now: &Now) -> Option<String> {
    let empties = limit.pace?.empties_at_ms?;
    let resets = limit.resets_at_ms?;
    Some(format!(
        "Empty around {} at this pace, {} before it resets",
        moment(empties, now),
        span(resets - empties)
    ))
}

/// "Resets 3 Jan": what is there for a month comes back on a day.
pub fn renews(hours: &HoursLeft, now: &Now) -> String {
    let at = now.there(hours.renews_at_ms);
    format!("Resets {}", at.strftime("%-d %b"))
}

/// Under a plan's hours: when they run out, or what they are of.
pub fn of_hours(hours: &HoursLeft, now: &Now) -> String {
    pace(&hours.window, now).unwrap_or_else(|| hours.of.clone())
}

/// The clock within half a day, which leaves no doubt which day's; the
/// weekday with it this week, the date later on.
fn moment(at_ms: i64, now: &Now) -> String {
    let (at, clock) = (now.there(at_ms), |at| now.clock(at));
    let ahead = at_ms - now.ms();
    if ahead < 12 * 3_600_000 || at.date() == now.at.date() {
        clock(&at)
    } else if ahead < 7 * 86_400_000 {
        format!("{} {}", at.strftime("%a"), clock(&at))
    } else {
        at.strftime("%-d %b").to_string()
    }
}

/// "50 min", "3 hours", "2 days": to the nearest of the largest unit that
/// fits.
fn span(ms: i64) -> String {
    let minutes = ms as f64 / 60_000.0;
    if minutes < 90.0 {
        format!("{} min", minutes.round().max(1.0))
    } else if minutes < 36.0 * 60.0 {
        format!("{} hours", (minutes / 60.0).round())
    } else {
        format!("{} days", grouped((minutes / 1_440.0).round() as u64))
    }
}

/// "Updated 2 min ago".
pub fn updated(account: &UsageAccount, now: &Now) -> Option<String> {
    let ago = now.ms() - account.read_at_ms?;
    Some(match ago < 60_000 {
        true => "Updated just now".to_owned(),
        false => format!("Updated {} ago", span(ago)),
    })
}

/// Who the account is: its email, with its workspace where another has the
/// same one; else the device it is on. Its plan beside that.
pub fn detail(account: &UsageAccount) -> String {
    let who = match &account.on {
        AccountOn::AnyDevice => match &account.workspace {
            Some(workspace) => format!("{} · {workspace}", account.email),
            None => account.email.clone(),
        },
        AccountOn::ThisDevice => "This device".to_owned(),
        AccountOn::Device { name } => device(name).to_owned(),
        AccountOn::Sandboxes => "In sandboxes".to_owned(),
    };
    let mut parts = vec![who];
    if !account.plan.is_empty() {
        parts.push(account.plan.clone());
    }
    if !account.signed_in {
        parts.push("signed out".to_owned());
    }
    parts.join(" · ")
}

/// An account beside its provider's name, where there may be little room: its
/// plan says enough of the only one there.
pub fn short_detail(account: &UsageAccount, all: &[AccountLine]) -> String {
    let same = all.iter().map(|line| &line.account);
    let same = same.filter(|it| it.provider == account.provider && it.signed_in);
    match same.count() == 1 && account.signed_in && !account.plan.is_empty() {
        true => account.plan.clone(),
        false => detail(account),
    }
}

/// Why an account shows no windows: an ordinary way to sign in, not
/// something gone wrong.
pub fn no_limits(account: &UsageAccount) -> &'static str {
    match account.on {
        AccountOn::AnyDevice | AccountOn::Sandboxes => "No limits reported",
        _ => "Paid by use, so no limits",
    }
}

pub fn to_redeem(account: &UsageAccount) -> Option<String> {
    match account.resets.len() {
        0 => None,
        1 => Some("1 reset to redeem".to_owned()),
        count => Some(format!("{count} resets to redeem")),
    }
}

/// What a reset resets, in the provider's words.
pub fn reset(reset: &ResetView) -> &str {
    match &*reset.kind {
        "" => "Limit reset",
        kind => kind,
    }
}

pub fn expires(reset: &ResetView, now: &Now) -> Option<String> {
    let at = reset.expires_at_ms?;
    Some(format!("Expires {}", moment(at, now)))
}

/// What redeeming one does, before it is done.
pub fn redeem_warning(account: &UsageAccount) -> String {
    let name = &account.provider_name;
    match account.tightest() {
        None => format!("{name} resets your limits now. This can’t be undone."),
        Some(tightest) => format!(
            "{name} resets your limits now. Your {} limit has {}% left. This can’t be undone.",
            window(tightest).to_lowercase(),
            tightest.left_percent
        ),
    }
}

pub fn redeemed(outcome: ResetRedeemed) -> &'static str {
    match outcome {
        ResetRedeemed::Reset => "Your limits were reset.",
        ResetRedeemed::NothingToReset => "Nothing needed resetting, so the reset is kept.",
        ResetRedeemed::NoCredit => "That reset was already used, or has expired.",
    }
}

/// What the way to the Usage page says to somebody who cannot see what
/// resting the pointer on it shows.
pub fn glyph(usage: Option<&app_core::usage::UsageView>) -> String {
    let nearest = usage.and_then(|usage| usage.nearest());
    match nearest.and_then(|account| Some((account, account.tightest()?))) {
        Some((account, limit)) => format!("Usage: {}, {}", account.provider_name, left(limit)),
        None => "Usage".to_owned(),
    }
}

pub fn range(range: ActivityRange) -> &'static str {
    match range {
        ActivityRange::Today => "Today",
        ActivityRange::Week => "7 days",
        ActivityRange::Month => "30 days",
    }
}

/// "308M", "4.1M", "12K", "940".
pub fn tokens(count: u64) -> String {
    short(count as f64)
}

pub fn short(count: f64) -> String {
    for (unit, letter) in [(1e9, "B"), (1e6, "M"), (1e3, "K")] {
        if count >= unit * 0.9995 {
            let scaled = count / unit;
            let tenths = format!("{scaled:.1}");
            return match scaled < 9.95 {
                true => format!("{}{letter}", tenths.strip_suffix(".0").unwrap_or(&tenths)),
                false => format!("{}{letter}", grouped(scaled.round() as u64)),
            };
        }
    }
    grouped(count.round() as u64)
}

/// With a comma every three digits.
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut said = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            said.push(',');
        }
        said.push(digit);
    }
    said
}

/// "$412", "$3.20", "Not priced" where no model in it has a price, and "—"
/// where nothing was used.
pub fn cost(used: &UsedView) -> String {
    let Some(micros) = used.cost_micros else {
        let said = if used.unpriced { "Not priced" } else { "—" };
        return said.to_owned();
    };
    let amount = micros as f64 / 1e6;
    if amount > 0.0 && amount < 0.01 {
        "<$0.01".to_owned()
    } else if amount < 99.995 && amount > 0.0 {
        format!("${amount:.2}")
    } else {
        format!("${}", grouped(amount.round() as u64))
    }
}

/// What the money tile stands for, and that some of it has no price.
pub fn cost_note(used: &UsedView) -> Option<&'static str> {
    match (used.unpriced, used.cost_micros) {
        (false, _) => Some("What it would have cost"),
        (true, Some(_)) => Some("Some isn’t priced"),
        (true, None) => None,
    }
}

/// "31 h 12 m", "31 h", "12 m", "<1 m".
pub fn working(ms: u64) -> String {
    let minutes = (ms as f64 / 60_000.0).round() as u64;
    match (ms, minutes) {
        (0, _) => "0 m".to_owned(),
        (_, 0) => "<1 m".to_owned(),
        (_, ..60) => format!("{minutes} m"),
        (_, m) if m % 60 == 0 => format!("{} h", grouped(m / 60)),
        (_, m) => format!("{} h {} m", grouped(m / 60), m % 60),
    }
}

pub fn cached(used: &UsedView) -> Option<String> {
    Some(format!("{}% read from cache", used.cached_percent?))
}

pub fn across(agents: usize) -> String {
    match agents {
        1 => "By 1 agent".to_owned(),
        _ => format!("Across {agents} agents"),
    }
}

pub fn agents(count: u32) -> String {
    match count {
        1 => "1 agent".to_owned(),
        _ => format!("{count} agents"),
    }
}

/// Where an agent ran, and that it is gone: "amux · build-box · Deleted".
pub fn place(agent: &AgentUse) -> String {
    let repository = agent.repository.as_ref().map(|it| it.name.clone());
    let on = agent.device.as_deref().map(|it| device(it).to_owned());
    let gone = agent.deleted.then(|| "Deleted".to_owned());
    let parts: Vec<_> = [repository, on, gone].into_iter().flatten().collect();
    parts.join(" · ")
}

/// Why there is nothing to show: nothing was used, or nobody could say.
pub fn nothing_used(activity: &ActivityPage) -> &'static str {
    if activity.summed == Summed::Unanswered && activity.devices > 0 {
        return "None of your devices answered";
    }
    match activity.range {
        ActivityRange::Today => "Nothing used today",
        ActivityRange::Week => "Nothing used in the last 7 days",
        ActivityRange::Month => "Nothing used in the last 30 days",
    }
}

/// Whose work it is: "2 of 3 devices, not build-box" where a device didn't
/// answer.
pub fn whose(activity: &ActivityPage) -> Option<String> {
    let [one, rest @ ..] = &activity.missing[..] else {
        return activity.whose();
    };
    let answered = activity.devices as usize - activity.missing.len();
    let devices = format!("{answered} of {}", count_of(activity.devices, "device"));
    Some(match rest.is_empty() {
        true => format!("{devices}, not {}", device(one)),
        false => devices,
    })
}

/// A round step that puts the tallest bar about four steps up.
pub fn step(tallest: f64) -> f64 {
    if tallest <= 0.0 {
        return 1.0;
    }
    let rough = tallest / 4.0;
    let magnitude = 10f64.powf(rough.log10().floor());
    let round = [1.0, 2.0, 2.5, 5.0];
    let round = round.into_iter().find(|it| it * magnitude >= rough);
    magnitude * round.unwrap_or(10.0)
}

/// What stands under a bar; nothing where there is no room for every bar's.
pub fn bar_label(
    bar: &ActivityBar,
    range: ActivityRange,
    at: usize,
    count: usize,
    now: &Now,
) -> Option<String> {
    let starts = now.there(bar.starts_at_ms);
    let format = match range {
        ActivityRange::Today => return at.is_multiple_of(6).then(|| now.clock(&starts)),
        ActivityRange::Week => "%a %-d",
        // Counted back from today, so the last bar always has its date.
        ActivityRange::Month => (count - 1 - at).is_multiple_of(7).then_some("%-d %b")?,
    };
    Some(starts.strftime(format).to_string())
}

/// When a bar's tokens were used, over its card and for somebody who cannot
/// see it.
pub fn bar_title(bar: &ActivityBar, range: ActivityRange, now: &Now) -> String {
    let starts = now.there(bar.starts_at_ms);
    match range {
        ActivityRange::Today => now.clock(&starts),
        _ => starts.strftime("%a %-d %b").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_money_are_short() {
        assert_eq!(short(305_200_000.0), "305M");
        assert_eq!(short(4_100_000.0), "4.1M");
        assert_eq!(short(20_000_000.0), "20M");
        assert_eq!(short(1_000_000.0), "1M");
        assert_eq!(short(999_600.0), "1M");
        assert_eq!(short(940.0), "940");
        let used = |micros, unpriced| UsedView {
            cost_micros: micros,
            unpriced,
            ..UsedView::default()
        };
        assert_eq!(cost(&used(Some(2_578_000_000), true)), "$2,578");
        assert_eq!(cost(&used(Some(9_900_000), false)), "$9.90");
        assert_eq!(cost(&used(Some(1_000), false)), "<$0.01");
        assert_eq!(cost(&used(None, true)), "Not priced");
        assert_eq!(cost(&used(None, false)), "—");
    }

    #[test]
    fn the_axis_takes_a_round_step() {
        assert_eq!(step(76_000_000.0), 20_000_000.0);
        assert_eq!(step(29_000_000.0), 10_000_000.0);
        assert_eq!(step(0.0), 1.0);
    }
}
