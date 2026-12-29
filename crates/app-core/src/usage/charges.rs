//! What the companies sandboxes run at charge for them, and what is left of
//! their plans. The daemon asks them, and only while the page is open: a
//! reading that failed, or is old, says nothing.

use ui_state::FleetState;
use wire::{ByteKey, LimitWindow, Platform, SandboxProviderUsage};

use super::model::{LimitStanding, LimitView, limit_view};
use super::{Usage, UsageAct};
use crate::kit::{Cx, Effect, Ms, ProfileId, Told};
use crate::sandboxes::{Known, ProviderKind};
use crate::{Act, ActivityRange, Offer};

/// How often what they charge is asked again while the page is open.
const READ_EVERY_MS: Ms = 3 * 60_000;
/// From here on a reading is of another time.
const OLD_MS: Ms = 60 * 60_000;

/// The companies' part of the page.
#[derive(Clone, Debug, PartialEq)]
pub struct SandboxCharges {
    /// Those paid by use first, then those with something that can run out.
    pub companies: Vec<CompanyCharges>,
    /// What all of it is, and what costs nothing.
    pub note: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanyCharges {
    pub provider: ByteKey,
    pub name: String,
    /// Whose account it is and on what plan, or how sure the figures are.
    pub about: String,
    /// How it is paid: "$20 plan", "Pay by use"; empty while nobody knows.
    pub paid: String,
    pub figures: Charged,
    /// Its own page about bills.
    pub open: Offer,
}

/// What is known of a company's charges.
#[derive(Clone, Debug, PartialEq)]
pub enum Charged {
    Nothing,
    /// Money, each absent where the company does not say.
    Spent {
        today: Option<String>,
        week: Option<String>,
        month: Option<String>,
    },
    Hours(HoursLeft),
}

/// What is left of the hours a plan has.
#[derive(Clone, Debug, PartialEq)]
pub struct HoursLeft {
    /// As a window of a subscription, which warns only once they are used up,
    /// or will be before they are there again. Never as one that is refused:
    /// the company may go on from what else the account has with it.
    pub window: LimitView,
    pub renews_at_ms: i64,
    /// "212 h", or "Used up", beside its name alone.
    pub short: String,
    /// "212 h left", or "Used up".
    pub left: String,
    /// "Of the 555 hours in your plan".
    pub of: String,
}

impl Usage {
    /// Has the daemon ask the companies as the page opens, as another account
    /// is connected, and every few minutes after.
    pub(super) fn read_charges(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let accounts = Known::of(profile, cx.told())
            .map(|known| known.companies().map(|at| at.sandbox_provider_id.clone()))
            .into_iter()
            .flatten()
            .collect::<std::collections::BTreeSet<_>>();
        if accounts.is_empty() {
            return;
        }
        let zone = &cx.facts().zone.0;
        let from = |range| crate::activity_edges(range, cx.now, zone).first().copied();
        let since = wire::ReadProviderUsageRequest {
            today_from_ms: from(ActivityRange::Today).unwrap_or(cx.now),
            week_from_ms: from(ActivityRange::Week).unwrap_or(cx.now),
            month_from_ms: from(ActivityRange::Month).unwrap_or(cx.now),
        };
        self.today_from = since.today_from_ms;
        let is_due = self
            .charges_read
            .is_none_or(|at| cx.now >= at + READ_EVERY_MS);
        if is_due || !accounts.is_subset(&self.charges_of) {
            self.charges_read = Some(cx.now);
            self.charges_of = accounts;
            let asked = cx.profile(profile).change(since);
            cx.let_go(asked);
        }
        if let Some(at) = self.charges_read.filter(|_| cx.facts().foreground) {
            cx.wake(at + READ_EVERY_MS);
        }
    }

    /// Goes to the company's page about bills.
    pub(super) fn open_billing(profile: &ProfileId, provider: &[u8], cx: &mut Cx<'_>) {
        let known = Known::of(profile, cx.told());
        let url = known.and_then(|known| known.billing(provider).map(str::to_owned));
        if let Some(url) = url {
            cx.effect(Effect::OpenUrl(url));
        }
    }

    /// None where no company runs the person's sandboxes.
    pub(super) fn charges(&self, profile: &ProfileId, told: &Told) -> Option<SandboxCharges> {
        let known = Known::of(profile, told)?;
        let mut companies: Vec<_> = known
            .companies()
            .map(|at| {
                let usage = at.usage.clone().unwrap_or_default();
                let figures = charged(&usage, self.today_from, self.at);
                let about = match (&figures, usage.is_reckoned) {
                    (Charged::Spent { .. }, true) => "About, before credits".to_owned(),
                    _ => [&*at.label, &*usage.plan]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · "),
                };
                let paid = match &figures {
                    Charged::Nothing => String::new(),
                    _ if usage.plan.is_empty() => "Pay by use".to_owned(),
                    _ => usage.plan,
                };
                let open = UsageAct::OpenBilling(ByteKey(at.sandbox_provider_id.clone()));
                CompanyCharges {
                    provider: ByteKey(at.sandbox_provider_id.clone()),
                    name: known.provider_name(&at.sandbox_provider_id),
                    about,
                    paid,
                    figures,
                    open: match known.billing(&at.sandbox_provider_id) {
                        Some(_) => Offer::Ready(Act::Usage(ByteKey(profile.clone()), open)),
                        None => Offer::Hidden,
                    },
                }
            })
            .collect();
        companies.sort_by_key(|it| matches!(it.figures, Charged::Hours(_)));
        let free = |fleet: &FleetState| {
            let own = known.said.providers.iter();
            let own = own.filter(|at| at.kind() == ProviderKind::Device.wire());
            own.filter_map(|at| fleet.host(&at.sandbox_provider_id))
                .map(|host| {
                    let is_here = fleet
                        .here()
                        .is_some_and(|here| here.host_id() == host.host_id());
                    match (is_here, host.platform()) {
                        (true, Platform::Macos) => "this Mac".to_owned(),
                        (true, _) => "this computer".to_owned(),
                        (false, _) => fleet.device_name(host),
                    }
                })
                .collect::<Vec<_>>()
        };
        (!companies.is_empty()).then(|| SandboxCharges {
            companies,
            note: note(&known.fleet.map(free).unwrap_or_default()),
        })
    }
}

fn note(free_on: &[String]) -> String {
    let all = "What the companies charge you for amux’s sandboxes.";
    match free_on {
        [] => all.to_owned(),
        [one] => format!("{all} Yours run free on {one}."),
        [most @ .., last] => {
            let most = most.join(", ");
            format!("{all} Yours run free on {most} and {last}.")
        }
    }
}

/// What `usage` says at `now`, on the day that began at `today_from`.
pub fn charged(usage: &SandboxProviderUsage, today_from: Ms, now: Ms) -> Charged {
    let is_of_now = |at: Ms| at >= today_from && now - at < OLD_MS;
    let read_at = usage.read_at_ms;
    if !is_of_now(read_at) {
        return Charged::Nothing;
    }
    if let Some(has) = &usage.allowance {
        return hours_left(has, read_at, now).map_or(Charged::Nothing, Charged::Hours);
    }
    let [today, week, month] = [
        usage.spent_today_micros,
        usage.spent_week_micros,
        usage.spent_month_micros,
    ]
    .map(|micros| micros.map(money));
    match (&today, &week, &month) {
        (None, None, None) => Charged::Nothing,
        _ => Charged::Spent { today, week, month },
    }
}

/// None once they are there again, until they have been read anew.
fn hours_left(has: &wire::SandboxAllowance, read_at: Ms, now: Ms) -> Option<HoursLeft> {
    let renews = jiff::Timestamp::from_millisecond(has.renews_at_ms).ok()?;
    if has.hours <= 0.0 || has.renews_at_ms <= now {
        return None;
    }
    // They are for a month, which is as long as it is.
    let renews = renews.to_zoned(jiff::tz::TimeZone::UTC);
    let began = renews.checked_sub(jiff::Span::new().months(1)).ok()?;
    let ran = has.renews_at_ms - began.timestamp().as_millisecond();
    let mut window = limit_view(
        &LimitWindow {
            minutes: (ran / 60_000) as u32,
            used_percent: (100.0 * (1.0 - has.hours_left / has.hours)).clamp(0.0, 100.0),
            resets_at_ms: Some(has.renews_at_ms),
            observed_at_ms: read_at,
            ..LimitWindow::default()
        },
        now,
    );
    let ends_early = window.pace.is_some_and(|pace| pace.empties_at_ms.is_some());
    let used_up = has.hours_left <= 0.0;
    window.standing = match used_up || ends_early {
        true => LimitStanding::NearlyOut,
        false => LimitStanding::Fine,
    };
    let hours = format!("{} h", has.hours_left.floor());
    let [short, left] = match used_up {
        true => ["Used up".to_owned(), "Used up".to_owned()],
        false => [hours.clone(), format!("{hours} left")],
    };
    Some(HoursLeft {
        window,
        renews_at_ms: has.renews_at_ms,
        short,
        left,
        of: format!("Of the {} hours in your plan", has.hours.floor()),
    })
}

/// "$4.10".
fn money(micros: i64) -> String {
    match micros {
        1..10_000 => "<$0.01".to_owned(),
        _ => format!("${:.2}", micros as f64 / 1e6),
    }
}
