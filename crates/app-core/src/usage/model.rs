//! How much of each provider account's subscription is left, and what the
//! agents used: the glyph every client keeps in sight, the accounts behind
//! it, and the activity the Usage page folds by day, model, repository and
//! agent.
//!
//! The limits are each host's own, on its entry in the fleet; the same
//! account on two hosts is one here, by its key, with the newest reading of
//! each window. Activity is asked of every device that runs agents and added
//! up, saying how many of them answered. A sandbox is never asked: what it
//! used is held by each device that controls it, and counts once.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use jiff::ToSpan as _;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use ui_state::{AgentKey, FleetState, HostId};
use wire::{
    AccountOnHost, ActivityAgent, ActivityRow, ByteKey, GetActivityResponse, HostEntry,
    LimitWindow, Limits, ProviderAccount,
};

use crate::{Reach, Repository, reach};

/// From here used, a window is nearly out, and the glyph turns yellow.
const NEARLY_OUT_PERCENT: f64 = 90.0;

/// How a window stands, loudest last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, uniffi::Enum)]
pub enum LimitStanding {
    Fine,
    NearlyOut,
    /// The provider refuses work until the window resets.
    Blocked,
}

/// One window of an account's limits, as it stands now.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct LimitView {
    /// How long it runs; zero where the provider does not say.
    pub minutes: u32,
    /// The models it counts, as the provider names them; empty for all.
    pub scope: String,
    pub left_percent: u8,
    pub standing: LimitStanding,
    /// None until its first use starts it, and once it has reset.
    #[uniffi(default = None)]
    pub resets_at_ms: Option<i64>,
    #[uniffi(default = None)]
    pub pace: Option<PaceView>,
}

/// Where a running window is headed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PaceView {
    /// What would be left now had the window been used evenly: where the
    /// meter's tick goes.
    pub even_left_percent: u8,
    /// When it is used up, going on as it has since it started; None when
    /// it resets first.
    #[uniffi(default = None)]
    pub empties_at_ms: Option<i64>,
}

/// Where an account is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum AccountOn {
    /// It has an email, so it is one account on every device signed in.
    AnyDevice,
    /// An API key, a cloud platform's credentials, or a sign-in the
    /// provider does not name: this device's own.
    ThisDevice,
    /// The same, another device's.
    Device { name: String },
    /// What the person's sandboxes are signed in to, which its provider does
    /// not name there.
    Sandboxes,
}

/// A reset the person can still redeem.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ResetView {
    pub id: String,
    /// What it resets, in the provider's words.
    pub kind: String,
    #[uniffi(default = None)]
    pub expires_at_ms: Option<i64>,
}

/// One account of one provider, whichever devices are signed in to it.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct UsageAccount {
    pub key: ByteKey,
    pub provider: String,
    pub provider_name: String,
    /// Empty where the provider names none.
    pub email: String,
    /// The organization or workspace, only where another account of the
    /// provider has the same email.
    #[uniffi(default = None)]
    pub workspace: Option<String>,
    /// What it pays with, as people name it ("Max", "API key"); empty where
    /// the provider does not say.
    pub plan: String,
    pub on: AccountOn,
    /// Some device is signed in to it now; false for one only past activity
    /// is filed under.
    pub signed_in: bool,
    /// Shortest first; empty for an account with no limits.
    pub limits: Vec<LimitView>,
    /// The index in `limits` of the window with least left.
    #[uniffi(default = None)]
    pub tightest: Option<u32>,
    /// When the limits were last read, by whichever device read them last.
    #[uniffi(default = None)]
    pub read_at_ms: Option<i64>,
    pub resets: Vec<ResetView>,
    /// The device to redeem a reset on: one in reach that is signed in to
    /// the account, this one when it is.
    #[uniffi(default = None)]
    pub redeem_on: Option<ByteKey>,
    /// What agents on every device and in every sandbox used in the last
    /// seven days.
    pub tokens_7d: u64,
}

impl UsageView {
    pub fn nearest(&self) -> Option<&UsageAccount> {
        self.accounts.get(self.nearest? as usize)
    }
}

impl UsageAccount {
    pub fn tightest(&self) -> Option<&LimitView> {
        self.limits.get(self.tightest? as usize)
    }
}

/// Every account the fleet knows, and the one nearest its limit.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct UsageView {
    /// The index in `accounts` of the one with least left of its tightest
    /// window. None when no account signed in to has limits, which is
    /// ordinary.
    pub nearest: Option<u32>,
    /// Those signed in to first, then by provider and email.
    pub accounts: Vec<UsageAccount>,
    /// Moves when activity read earlier may be out of date: more was used,
    /// or a device came back in reach.
    pub activity_mark: u64,
}

/// What came of redeeming a reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ResetRedeemed {
    /// The windows it covers were reset.
    Reset,
    /// None was used enough to reset; the person keeps it.
    NothingToReset,
    /// It was spent already, or has expired.
    NoCredit,
}

/// What an activity answer covers.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum,
)]
pub enum ActivityRange {
    /// Since midnight, by the hour.
    Today,
    /// Today and the six days before it, by the day.
    #[default]
    Week,
    /// Today and the twenty-nine days before it, by the day.
    Month,
}

/// What some work used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UsedView {
    /// Every token, whatever its kind.
    pub tokens: u64,
    pub output_tokens: u64,
    /// How much of the input was read from the provider's cache; None when
    /// there was no input.
    pub cached_percent: Option<u8>,
    /// At API prices, in millionths of a US dollar; None when no model in
    /// it has a price.
    pub cost_micros: Option<u64>,
    /// Some of it was on a model with no price, so the cost leaves it out.
    pub unpriced: bool,
    pub work_ms: u64,
}

/// The colour a provider's part of a chart is drawn in: its own whatever
/// else is in the chart, so a range that leaves one out repaints none. An
/// agent a person added has none, and is grey.
fn provider_colour(provider: &str) -> u32 {
    wire::agents::provider(provider).map_or(0x8A8A8A, |known| known.colour)
}

/// One bar's part for one provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProviderPart {
    pub provider: String,
    pub provider_name: String,
    /// sRGB `0xRRGGBB`, the same in every chart and client.
    pub colour: u32,
    pub used: UsedView,
}

/// One bar of the chart: a day, or an hour of today.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ActivityBar {
    pub starts_at_ms: i64,
    /// In the order the accounts' providers are listed; none that used
    /// nothing.
    pub parts: Vec<ProviderPart>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModelUse {
    pub provider: String,
    /// The model as a person reads it.
    pub name: String,
    pub used: UsedView,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RepositoryUse {
    pub repository: Repository,
    pub agents: u32,
    pub used: UsedView,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgentUse {
    pub agent: AgentKey,
    pub provider: String,
    pub name: String,
    pub repository: Option<Repository>,
    /// The device it ran on, when that is another one.
    pub device: Option<String>,
    pub deleted: bool,
    pub used: UsedView,
}

/// What the agents used over a range, folded every way the page shows it.
/// Each list is most tokens first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ActivitySummary {
    pub used: UsedView,
    pub bars: Vec<ActivityBar>,
    /// Each provider in the bars, in the order their parts are stacked: the
    /// chart's legend.
    pub providers: Vec<ProviderPart>,
    pub models: Vec<ModelUse>,
    pub repositories: Vec<RepositoryUse>,
    pub agents: Vec<AgentUse>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AccountActivity {
    pub key: ByteKey,
    pub activity: ActivitySummary,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ActivityView {
    pub range: ActivityRange,
    pub all: ActivitySummary,
    /// Each account that was used in the range.
    pub accounts: Vec<AccountActivity>,
    /// The devices that run agents, this one included when it does. No
    /// sandbox is one.
    pub devices: u32,
    /// Those of them that did not answer, by name.
    pub missing: Vec<String>,
    /// The person has sandboxes, or had.
    pub sandboxes: bool,
}

impl ActivityView {
    /// One account's activity; None when nothing was used on it.
    pub fn of(&self, account: &ByteKey) -> Option<&ActivitySummary> {
        self.accounts
            .iter()
            .find(|of| of.key == *account)
            .map(|of| &of.activity)
    }
}

/// The devices that run agents and so have limits and activity to tell: this
/// one and those it trusts, phones and sandboxes left out.
pub fn usage_hosts<'a>(
    fleet: &'a FleetState,
    local_host: &'a [u8],
) -> impl Iterator<Item = &'a HostEntry> {
    fleet.hosts().filter(move |host| {
        (host.host_id() == local_host || host.trusted().is_some())
            && !host.platform().is_phone()
            && !host.is_sandbox()
    })
}

/// The account a person's sandboxes work on, by its key, as the one it is
/// known by outside them: a provider doesn't always name it to a sandbox, and
/// it is one of a device's where that provider has only one there.
fn known_as(fleet: &FleetState, local_host: &[u8]) -> HashMap<Vec<u8>, Vec<u8>> {
    let mut named: BTreeMap<&str, BTreeSet<&[u8]>> = BTreeMap::new();
    for provider in usage_hosts(fleet, local_host).flat_map(|host| &host.providers) {
        let has_name = |said: &&AccountOnHost| {
            said.current && (said.account.as_ref()).is_some_and(|account| !account.email.is_empty())
        };
        let keys = provider.accounts.iter().filter(has_name);
        let keys = keys.map(|said| &said.key[..]);
        named.entry(&provider.provider).or_default().extend(keys);
    }
    named
        .into_iter()
        .filter(|(_, keys)| keys.len() == 1)
        .filter_map(|(provider, keys)| {
            let there = ProviderAccount::default().key_in_sandboxes(provider);
            Some((there, keys.first()?.to_vec()))
        })
        .collect()
}

/// One account while its hosts' words on it are put together.
struct Merged {
    account: ProviderAccount,
    /// The host an account with no email is of.
    host: HostId,
    limits: Option<Limits>,
    signed_in: bool,
    redeem_on: Option<HostId>,
    tokens_7d: u64,
    /// The most any device heard of what its sandboxes used.
    sandbox_tokens_7d: u64,
}

/// Where a provider stands among those amux knows.
fn rank(provider: &str) -> usize {
    let mut known = wire::agents::PROVIDERS.iter();
    known
        .position(|known| known.id == provider)
        .unwrap_or(usize::MAX)
}

/// Every account the fleet knows, as it stands at `now_ms`.
pub fn usage_view(fleet: &FleetState, local_host: &[u8], now_ms: i64) -> UsageView {
    let mut merged: BTreeMap<(usize, String, Vec<u8>), Merged> = BTreeMap::new();
    let mut names: HashMap<String, String> = HashMap::new();
    let mut mark = Mark::default();
    let known_as = known_as(fleet, local_host);
    let mut hosts: Vec<&HostEntry> = usage_hosts(fleet, local_host).collect();
    // This device's word first: it is the one to redeem on.
    hosts.sort_by_key(|host| host.host_id() != local_host);
    // A sandbox hears of the limits as its agents work.
    hosts.extend(fleet.hosts().filter(|host| host.is_sandbox()));
    for host in hosts {
        let sandbox = host.is_sandbox();
        let online = matches!(reach(fleet, local_host, host.host_id()), Reach::Online(_));
        mark.add(host.host_id());
        mark.add(&[u8::from(online && !sandbox)]);
        for provider in &host.providers {
            names
                .entry(provider.provider.clone())
                .or_insert_with(|| provider.name().to_owned());
            for said in &provider.accounts {
                mark.add(&said.key);
                mark.add(&said.tokens_7d.to_le_bytes());
                mark.add(&said.sandbox_tokens_7d.to_le_bytes());
                let has_name = (said.account.as_ref()).is_some_and(|it| !it.email.is_empty());
                let key = match &said.account {
                    _ if !sandbox || has_name => said.key.clone(),
                    account => {
                        (account.clone().unwrap_or_default()).key_in_sandboxes(&provider.provider)
                    }
                };
                let known = known_as.get(&key);
                let rank = rank(&provider.provider);
                // An account the provider never named is the one it works
                // on only while it names no other.
                let unnamed = said
                    .account
                    .as_ref()
                    .is_none_or(|account| account.email.is_empty() && account.plan.is_empty())
                    && !provider.accounts.iter().any(|other| other.current);
                merge(
                    merged
                        .entry((
                            rank,
                            provider.provider.clone(),
                            known.unwrap_or(&key).clone(),
                        ))
                        .or_insert_with(|| Merged {
                            account: said.account.clone().unwrap_or_default(),
                            host: host.host_id().to_vec(),
                            limits: None,
                            signed_in: false,
                            redeem_on: None,
                            tokens_7d: 0,
                            sandbox_tokens_7d: 0,
                        }),
                    said,
                    Said {
                        signed_in: known.is_none() && (said.current || unnamed),
                        redeems_on: (online && !sandbox).then(|| host.host_id()),
                        in_sandbox: sandbox,
                    },
                );
            }
        }
    }
    let emails: Vec<(String, String)> = merged
        .iter()
        .filter(|(_, held)| !held.account.email.is_empty())
        .map(|((_, provider, _), held)| (provider.clone(), held.account.email.to_lowercase()))
        .collect();
    let mut accounts: Vec<UsageAccount> = merged
        .into_iter()
        .map(|((_, provider, key), held)| {
            let email = (provider.clone(), held.account.email.to_lowercase());
            let shared = emails.iter().filter(|other| **other == email).count() > 1;
            let on = match fleet.host(&held.host) {
                _ if !held.account.email.is_empty() => AccountOn::AnyDevice,
                _ if key == held.account.key_in_sandboxes(&provider) => AccountOn::Sandboxes,
                Some(host) if host.host_id() != local_host => AccountOn::Device {
                    name: fleet.device_name(host),
                },
                _ => AccountOn::ThisDevice,
            };
            let limits = held.limits.unwrap_or_default();
            let windows: Vec<LimitView> = limits
                .windows
                .iter()
                .map(|window| limit_view(window, now_ms))
                .collect();
            UsageAccount {
                key: ByteKey(key),
                provider_name: names.get(&provider).cloned().unwrap_or_default(),
                provider,
                workspace: Some(held.account.organization)
                    .filter(|organization| shared && !organization.is_empty()),
                email: held.account.email,
                plan: held.account.plan,
                on,
                signed_in: held.signed_in,
                tightest: tightest(&windows),
                read_at_ms: (limits.windows.iter())
                    .map(|window| window.observed_at_ms)
                    .chain([limits.listed_at_ms])
                    .max()
                    .filter(|at| *at > 0),
                limits: windows,
                resets: limits
                    .resets
                    .map(|resets| resets.credits)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|credit| credit.expires_at_ms.is_none_or(|at| at > now_ms))
                    .map(|credit| ResetView {
                        id: credit.id,
                        kind: credit.kind,
                        expires_at_ms: credit.expires_at_ms,
                    })
                    .collect(),
                redeem_on: held.redeem_on.map(ByteKey),
                tokens_7d: held.tokens_7d + held.sandbox_tokens_7d,
            }
        })
        .collect();
    // Within a provider by what is read of them. Their keys say nothing to a
    // reader, and one that comes to be known better gets another.
    accounts.sort_by_cached_key(|account| {
        let on = match &account.on {
            AccountOn::AnyDevice => (0, String::new()),
            AccountOn::ThisDevice => (1, String::new()),
            AccountOn::Device { name } => (2, name.to_lowercase()),
            AccountOn::Sandboxes => (3, String::new()),
        };
        (
            !account.signed_in,
            rank(&account.provider),
            account.provider.clone(),
            on,
            account.email.to_lowercase(),
        )
    });
    UsageView {
        nearest: nearest(&accounts),
        accounts,
        activity_mark: mark.0,
    }
}

/// How a host has the account it speaks of.
struct Said<'a> {
    signed_in: bool,
    /// The host, where a reset can be redeemed on it now.
    redeems_on: Option<&'a [u8]>,
    in_sandbox: bool,
}

/// Takes one host's word on an account in.
fn merge(held: &mut Merged, said: &AccountOnHost, how: Said<'_>) {
    // A host signed in to it now knows its plan; another may remember an
    // older one.
    if how.signed_in && said.current && !held.signed_in {
        held.account = said.account.clone().unwrap_or_default();
    }
    held.signed_in |= how.signed_in;
    if said.current && held.redeem_on.is_none() {
        held.redeem_on = how.redeems_on.map(<[u8]>::to_vec);
    }
    // Its devices say what a sandbox used, each all it heard.
    if !how.in_sandbox {
        held.tokens_7d += said.tokens_7d;
        held.sandbox_tokens_7d = held.sandbox_tokens_7d.max(said.sandbox_tokens_7d);
    }
    if let Some(limits) = &said.limits {
        held.limits.get_or_insert_default().absorb(limits);
    }
}

pub(super) fn limit_view(window: &LimitWindow, now_ms: i64) -> LimitView {
    let now = window.at(now_ms);
    let standing = if now.blocked {
        LimitStanding::Blocked
    } else if now.used_percent >= NEARLY_OUT_PERCENT {
        LimitStanding::NearlyOut
    } else {
        LimitStanding::Fine
    };
    LimitView {
        minutes: now.minutes,
        scope: now.scope.clone(),
        left_percent: match standing {
            LimitStanding::Blocked => 0,
            _ => now.left_percent().round() as u8,
        },
        standing,
        resets_at_ms: now.resets_at_ms,
        pace: pace(&now, now_ms),
    }
}

/// Where a window is headed, from its one reading: it started its length
/// before it resets, and what was used by the time of the reading gives the
/// rate. None for one that has not started, or that says neither when it
/// resets nor how long it runs.
fn pace(window: &LimitWindow, now_ms: i64) -> Option<PaceView> {
    let length = f64::from(window.minutes) * 60_000.0;
    let resets_at = window.resets_at_ms.filter(|_| length > 0.0)?;
    if window.blocked || window.used_percent <= 0.0 {
        return None;
    }
    let started = resets_at as f64 - length;
    let gone = |at_ms: i64| ((at_ms as f64 - started) / length).clamp(0.0, 1.0);
    let read_at = match window.observed_at_ms {
        0 => now_ms,
        read_at => read_at,
    };
    let run = gone(read_at);
    // Moments into a window one turn looks like a rate that would empty it
    // within the hour.
    let settled = run >= 0.05 || window.used_percent >= 10.0;
    let empties_at_ms = (settled && run > 0.0)
        .then(|| started + length * run * 100.0 / window.used_percent)
        .filter(|at| *at < resets_at as f64 && *at > now_ms as f64)
        .map(|at| at as i64);
    Some(PaceView {
        even_left_percent: ((1.0 - gone(now_ms)) * 100.0).round() as u8,
        empties_at_ms,
    })
}

/// The index of the limit with least left; of two with the same left, the one
/// that resets later.
fn tightest(limits: &[LimitView]) -> Option<u32> {
    (0..limits.len())
        .min_by_key(|at| {
            let limit = &limits[*at];
            (
                std::cmp::Reverse(limit.standing),
                limit.left_percent,
                std::cmp::Reverse(limit.resets_at_ms),
            )
        })
        .map(|at| at as u32)
}

/// The account with least left in its tightest window, of those used in the
/// last seven days on any device; of all signed in to while none was.
fn nearest(accounts: &[UsageAccount]) -> Option<u32> {
    let limited = || {
        accounts
            .iter()
            .enumerate()
            .filter(|(_, account)| account.signed_in && !account.limits.is_empty())
    };
    let used = limited().any(|(_, account)| account.tokens_7d > 0);
    limited()
        .filter(|(_, account)| !used || account.tokens_7d > 0)
        .min_by_key(|(_, account)| {
            let tightest = account.tightest().expect("it has limits");
            (
                std::cmp::Reverse(tightest.standing),
                tightest.left_percent,
                std::cmp::Reverse(account.tokens_7d),
            )
        })
        .map(|(at, _)| at as u32)
}

/// FNV-1a, for a value that moves when what it was made of does.
struct Mark(u64);

impl Default for Mark {
    fn default() -> Self {
        Mark(0xcbf2_9ce4_8422_2325)
    }
}

impl Mark {
    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// The edges of `range`'s bars for a person in `zone` at `now_ms`: one more
/// than there are bars, oldest first. A bar is an hour or a day as the
/// person's clock has it, so the day the clocks change has 23 hours or 25.
pub fn activity_edges(range: ActivityRange, now_ms: i64, zone: &TimeZone) -> Vec<i64> {
    let Ok(now) = jiff::Timestamp::from_millisecond(now_ms) else {
        return Vec::new();
    };
    let Ok(today) = now.to_zoned(zone.clone()).start_of_day() else {
        return Vec::new();
    };
    let ms = |at: &jiff::Zoned| at.timestamp().as_millisecond();
    let Ok(tomorrow) = today.tomorrow().and_then(|day| day.start_of_day()) else {
        return Vec::new();
    };
    let days = match range {
        ActivityRange::Today => {
            let mut edges = Vec::new();
            let mut at = ms(&today);
            while at < ms(&tomorrow) {
                edges.push(at);
                at += 3_600_000;
            }
            edges.push(ms(&tomorrow));
            return edges;
        }
        ActivityRange::Week => 7,
        ActivityRange::Month => 30,
    };
    (0..days)
        .rev()
        .filter_map(|back| today.checked_sub((back as i64).days()).ok())
        .filter_map(|day| day.start_of_day().ok())
        .chain([tomorrow])
        .map(|day| ms(&day))
        .collect()
}

/// Some rows added up.
#[derive(Clone, Copy, Default)]
struct Sum {
    input: u64,
    cache_read: u64,
    cache_write: u64,
    output: u64,
    work_ms: u64,
    cost: Option<u64>,
    unpriced: bool,
}

impl Sum {
    fn add(&mut self, row: &ActivityRow) {
        self.input += row.input_tokens;
        self.cache_read += row.cache_read_tokens;
        self.cache_write += row.cache_write_tokens;
        self.output += row.output_tokens;
        self.work_ms += row.work_ms;
        match row.cost_micros {
            Some(cost) => *self.cost.get_or_insert(0) += cost,
            None => self.unpriced |= row.tokens() > 0,
        }
    }

    fn view(&self) -> UsedView {
        let input = self.input + self.cache_read + self.cache_write;
        UsedView {
            tokens: input + self.output,
            output_tokens: self.output,
            cached_percent: (input > 0)
                .then(|| (self.cache_read as f64 * 100.0 / input as f64).round() as u8),
            cost_micros: self.cost,
            unpriced: self.unpriced,
            work_ms: self.work_ms,
        }
    }
}

/// One row with what was said of its agent.
struct Row<'a> {
    /// Where the agent ran.
    host: &'a [u8],
    agent: &'a ActivityAgent,
    account: &'a [u8],
    of: Cow<'a, ActivityRow>,
}

/// Every row of `answers`, those of a sandbox once however many devices hold
/// them. What was used in a stretch only grows, and a device that was away
/// may not have heard the last of it: the larger of two figures is the newer.
fn counted<'a>(
    answers: &'a HashMap<HostId, GetActivityResponse>,
    known_as: &'a HashMap<Vec<u8>, Vec<u8>>,
) -> Vec<Row<'a>> {
    let mut rows = Vec::new();
    let mut held: BTreeMap<_, usize> = BTreeMap::new();
    for (host, answer) in answers.iter().collect::<BTreeMap<_, _>>() {
        for of in &answer.rows {
            let Some(agent) = answer.agents.get(of.agent as usize) else {
                continue;
            };
            let sandbox = &agent.sandbox_id[..];
            let row = Row {
                host: if sandbox.is_empty() { host } else { sandbox },
                agent,
                account: known_as.get(&of.account_key).unwrap_or(&of.account_key),
                of: Cow::Borrowed(of),
            };
            if !sandbox.is_empty() {
                let which = (sandbox, &agent.agent_id, &of.account_key, &of.model);
                let at = *held.entry((which, of.bucket)).or_insert(rows.len());
                if let Some(before) = rows.get_mut(at) {
                    larger(before, of);
                    continue;
                }
            }
            rows.push(row);
        }
    }
    rows
}

/// Takes the larger of each figure of two rows about the same.
fn larger(row: &mut Row<'_>, other: &ActivityRow) {
    let row = row.of.to_mut();
    for (held, said) in [
        (&mut row.input_tokens, other.input_tokens),
        (&mut row.cache_read_tokens, other.cache_read_tokens),
        (&mut row.cache_write_tokens, other.cache_write_tokens),
        (&mut row.output_tokens, other.output_tokens),
        (&mut row.reasoning_tokens, other.reasoning_tokens),
        (&mut row.work_ms, other.work_ms),
    ] {
        *held = said.max(*held);
    }
    row.cost_micros = row.cost_micros.max(other.cost_micros);
}

/// What the hosts that answered say the agents used between `edges`, as
/// [`activity_edges`] made them. A host that was asked and is not in
/// `answers` is missing.
pub fn activity_view(
    fleet: &FleetState,
    local_host: &[u8],
    range: ActivityRange,
    edges: &[i64],
    answers: &HashMap<HostId, GetActivityResponse>,
) -> ActivityView {
    let known_as = known_as(fleet, local_host);
    let rows = counted(answers, &known_as);
    let summary = |rows: &[&Row<'_>]| summary(fleet, local_host, edges, rows);
    let accounts: BTreeSet<&[u8]> = rows.iter().map(|row| row.account).collect();
    let asked: Vec<&HostEntry> = usage_hosts(fleet, local_host).collect();
    ActivityView {
        range,
        all: summary(&rows.iter().collect::<Vec<_>>()),
        accounts: accounts
            .into_iter()
            .map(|key| AccountActivity {
                key: ByteKey(key.to_vec()),
                activity: summary(
                    &rows
                        .iter()
                        .filter(|row| row.account == key)
                        .collect::<Vec<_>>(),
                ),
            })
            .collect(),
        devices: asked.len() as u32,
        missing: asked
            .into_iter()
            .filter(|host| !answers.contains_key(host.host_id()))
            .map(|host| fleet.device_name(host))
            .collect(),
        sandboxes: fleet.hosts().any(HostEntry::is_sandbox)
            || rows.iter().any(|row| !row.agent.sandbox_id.is_empty()),
    }
}

fn summary(
    fleet: &FleetState,
    local_host: &[u8],
    edges: &[i64],
    rows: &[&Row<'_>],
) -> ActivitySummary {
    let provider_name = |id: &str| {
        fleet
            .hosts()
            .find_map(|host| host.provider(id))
            .map_or_else(|| wire::agents::name_or_id(id), wire::ProviderOnHost::name)
            .to_owned()
    };
    let rank = |id: &str| {
        wire::agents::PROVIDERS
            .iter()
            .position(|known| known.id == id)
            .unwrap_or(usize::MAX)
    };
    let mut all = Sum::default();
    let mut bars: Vec<BTreeMap<(usize, &str), Sum>> =
        vec![BTreeMap::new(); edges.len().saturating_sub(1)];
    let mut providers: BTreeMap<(usize, &str), Sum> = BTreeMap::new();
    let mut models: BTreeMap<(&str, String), Sum> = BTreeMap::new();
    let mut agents: BTreeMap<AgentKey, (&Row<'_>, Sum)> = BTreeMap::new();
    let mut repositories: BTreeMap<String, (Repository, BTreeSet<AgentKey>, Sum)> = BTreeMap::new();
    for row in rows {
        let provider = row.agent.provider.as_str();
        all.add(&row.of);
        providers
            .entry((rank(provider), provider))
            .or_default()
            .add(&row.of);
        if let Some(bar) = bars.get_mut(row.of.bucket as usize) {
            bar.entry((rank(provider), provider))
                .or_default()
                .add(&row.of);
        }
        if !row.of.model.is_empty() {
            models
                .entry((provider, wire::agents::model_name(&row.of.model)))
                .or_default()
                .add(&row.of);
        }
        let key = AgentKey {
            host: row.host.to_vec(),
            agent: row.agent.agent_id.clone(),
        };
        if let Some(repository) = repository(row.agent) {
            let (_, of, sum) = repositories
                .entry(repository.key.clone())
                .or_insert_with(|| (repository, BTreeSet::new(), Sum::default()));
            of.insert(key.clone());
            sum.add(&row.of);
        }
        agents
            .entry(key)
            .or_insert_with(|| (row, Sum::default()))
            .1
            .add(&row.of);
    }
    let mut models: Vec<ModelUse> = models
        .into_iter()
        .map(|((provider, name), sum)| ModelUse {
            provider: provider.to_owned(),
            name,
            used: sum.view(),
        })
        .collect();
    models.sort_by_key(|model| std::cmp::Reverse(model.used.tokens));
    let mut repositories: Vec<RepositoryUse> = repositories
        .into_values()
        .map(|(repository, agents, sum)| RepositoryUse {
            repository,
            agents: agents.len() as u32,
            used: sum.view(),
        })
        .collect();
    repositories.sort_by_key(|repository| std::cmp::Reverse(repository.used.tokens));
    let mut agents: Vec<AgentUse> = agents
        .into_iter()
        .map(|(key, (row, sum))| AgentUse {
            provider: row.agent.provider.clone(),
            name: match fleet.agent(&key) {
                Some(agent) => ui_state::shown_name(agent).to_owned(),
                None => row.agent.name.clone(),
            },
            repository: repository(row.agent),
            device: (key.host != local_host)
                .then(|| Some(fleet.device_name(fleet.host(&key.host)?)))
                .flatten(),
            deleted: row.agent.deleted,
            used: sum.view(),
            agent: key,
        })
        .collect();
    agents.sort_by_key(|agent| std::cmp::Reverse((agent.used.tokens, agent.used.work_ms)));
    let parts = |sums: BTreeMap<(usize, &str), Sum>| -> Vec<ProviderPart> {
        sums.into_iter()
            .map(|((_, provider), sum)| ProviderPart {
                provider: provider.to_owned(),
                provider_name: provider_name(provider),
                colour: provider_colour(provider),
                used: sum.view(),
            })
            .collect()
    };
    ActivitySummary {
        used: all.view(),
        bars: edges
            .iter()
            .zip(bars)
            .map(|(edge, sums)| ActivityBar {
                starts_at_ms: *edge,
                parts: parts(sums),
            })
            .collect(),
        providers: parts(providers),
        models,
        repositories,
        agents,
    }
}

fn repository(agent: &ActivityAgent) -> Option<Repository> {
    Repository::of(None, &agent.repository)
}
