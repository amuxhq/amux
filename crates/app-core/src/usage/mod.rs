//! What the person's provider accounts have left, the resets they can
//! redeem, and what their agents used.
//!
//! The limits come with the fleet: each device says what it last read of
//! the accounts it is signed in to. What agents used is asked of every
//! device, and what sandboxes cost of their providers, only while the page is
//! open.

mod activity;
mod charges;
pub mod model;
mod redeem;
mod view;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use activity::Activity;
pub use charges::{Charged, CompanyCharges, HoursLeft, SandboxCharges, charged};
use redeem::{Came, Redeeming};
use ui_state::{AgentKey, FleetState, HostId};
pub use view::{
    AccountLine, AccountPage, ActivityPage, AgentLine, ListLine, RangeLine, RedeemQuestion,
    RedeemStanding, ResetLine, Summed, UsagePage,
};
use wire::ByteKey;

pub use crate::UsageView;
use crate::kit::{ChatId, Cx, Memo, Ms, ProfileId, Shared, Told};
use crate::{ActivityRange, News, Reach, UsageAccount, Why};

/// How often the limits are looked at again with nothing said: a window
/// starts again, and one being used too fast runs out, by the clock.
const LOOK_MS: Ms = 30_000;

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum UsageAct {
    /// Opens one provider account, by its key.
    OpenAccount(ByteKey),
    CloseAccount,
    Pick(ActivityRange),
    /// Goes to the chat of an agent in the list.
    OpenAgent(AgentKey),
    /// Asks first: a reset cannot be had back.
    Redeem(ResetOf),
    /// Yes to the question about this one.
    Confirm(ResetOf),
    Cancel,
    /// Goes to the page about bills of a company sandboxes run at.
    OpenBilling(ByteKey),
    /// Shows the whole of one of the lists of what was used.
    ShowAll(UsageList),
}

/// A list of what was used, of which only the first few show until the rest
/// are asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum UsageList {
    Models,
    Repositories,
    Agents,
}

/// A reset, and the account it is of.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ResetOf {
    pub account: ByteKey,
    pub reset: String,
}

#[derive(Debug, Default)]
pub struct Usage {
    /// When the limits were last looked at, and the fleet they were looked
    /// at in.
    at: Ms,
    revision: u64,
    accounts: Memo<(u64, Ms), UsageView>,
    /// The devices asked to read their limits again since the page opened.
    read: BTreeSet<HostId>,
    /// When the companies sandboxes run at were last asked what they charge
    /// since the page opened, and which.
    charges_read: Option<Ms>,
    charges_of: BTreeSet<Vec<u8>>,
    /// When the person's day began.
    today_from: Ms,
    /// The account whose page is open, by its key: its place in the list
    /// moves.
    open: Option<Vec<u8>>,
    range: ActivityRange,
    /// The lists shown whole, until another account or page is in front.
    whole: BTreeSet<UsageList>,
    activity: HashMap<ActivityRange, Activity>,
    /// Counts the answers, to tell one from the next.
    answers: u64,
    drawn: view::Drawn,
    question: Option<ResetOf>,
    redeeming: Option<Redeeming>,
    /// What came of the last reset redeemed of each account, until the
    /// person has seen it.
    came: BTreeMap<Vec<u8>, Came>,
}

impl Usage {
    pub fn act(&mut self, profile: &ProfileId, act: UsageAct, cx: &mut Cx<'_>) -> Option<News> {
        match act {
            UsageAct::OpenAccount(key) => {
                self.question = None;
                self.whole.clear();
                self.open = Some(key.0);
            }
            UsageAct::CloseAccount => {
                self.question = None;
                self.whole.clear();
                self.open = None;
            }
            UsageAct::Pick(range) => self.range = range,
            UsageAct::OpenAgent(agent) => {
                let fleet = cx.told().fleet(profile).newest()?;
                fleet.agent(&agent)?;
                let profile = profile.clone();
                return Some(News::OpenChat(ChatId { profile, agent }));
            }
            UsageAct::Redeem(of) => {
                if self.may_redeem(&of.account.0, profile, cx.told()).is_ok() {
                    self.question = Some(of);
                }
            }
            UsageAct::Confirm(of) => {
                // A yes to a question that has gone is not a yes.
                if self.question.as_ref() == Some(&of) {
                    self.question = None;
                    self.redeem(profile, of, cx);
                }
            }
            UsageAct::Cancel => self.question = None,
            UsageAct::OpenBilling(provider) => Self::open_billing(profile, &provider.0, cx),
            UsageAct::ShowAll(list) => {
                self.whole.insert(list);
            }
        }
        None
    }

    /// Whether an account's own page is open.
    pub fn account_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn settle(&mut self, profile: &ProfileId, shown: bool, cx: &mut Cx<'_>) {
        let revision = cx.told().fleet_revision(profile);
        if revision != self.revision || cx.now >= self.at + LOOK_MS {
            (self.revision, self.at) = (revision, cx.now);
        }
        self.hear_redeemed(profile, cx);
        if !shown {
            self.read.clear();
            self.charges_read = None;
            self.question = None;
            self.whole.clear();
            self.activity.values_mut().for_each(Activity::leave);
        }
        let Some(accounts) = self.accounts(profile, cx.told()) else {
            return;
        };
        let limited = |account: &UsageAccount| !account.limits.is_empty();
        if cx.facts().foreground && (shown || accounts.accounts.iter().any(limited)) {
            cx.wake(self.at + LOOK_MS);
        }
        let listed = |key: &[u8]| accounts.accounts.iter().any(|of| of.key.0 == key);
        self.open.take_if(|key| !listed(key));
        self.question.take_if(|of| !listed(&of.account.0));
        if shown {
            self.read_limits(profile, cx);
            self.read_charges(profile, cx);
            self.ask_activity(profile, accounts.activity_mark, cx);
            self.read_unread(profile, cx);
        }
        self.seen(shown, cx.facts());
    }

    /// Every account as it was last looked at; none until the devices are
    /// known.
    pub fn accounts(&self, profile: &ProfileId, told: &Told) -> Option<Shared<UsageView>> {
        let fleet = told.fleet(profile).newest()?;
        let key = (told.fleet_revision(profile), self.at);
        Some(
            self.accounts
                .get(key, || crate::usage_view(fleet, here(fleet), self.at)),
        )
    }

    /// Has every device in reach read its accounts' limits again, as the
    /// page opens and as a device comes back. What they find comes with the
    /// fleet; a device that cannot leaves what it last said.
    fn read_limits(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let reached = in_reach(cx.told().fleet(profile).newest());
        self.read.retain(|host| reached.contains(host));
        for host in reached {
            if self.read.insert(host.clone()) {
                let asked = cx
                    .host(profile, &host)
                    .change(wire::RefreshLimitsRequest {});
                cx.let_go(asked);
            }
        }
    }

    /// Whether a reset of the account may be redeemed, and on which device.
    fn may_redeem(&self, key: &[u8], profile: &ProfileId, told: &Told) -> Result<HostId, Why> {
        let accounts = self.accounts(profile, told);
        let account = accounts
            .iter()
            .flat_map(|view| &view.accounts)
            .find(|account| account.key.0 == key);
        let on = account.and_then(|account| account.redeem_on.clone());
        let on = on.ok_or(Why::NoDeviceSignedIn)?;
        let waits = self.came.get(key).is_some_and(|came| !came.is_settled());
        match self.redeeming.is_some() || waits {
            true => Err(Why::Working),
            false => Ok(on.0),
        }
    }
}

/// The device the profile is on.
fn here(fleet: &FleetState) -> &[u8] {
    fleet.here().map_or(&[], |host| host.host_id())
}

/// The devices that run agents and can be asked something now.
fn in_reach(fleet: Option<&FleetState>) -> Vec<HostId> {
    let Some(fleet) = fleet else {
        return Vec::new();
    };
    let here = here(fleet);
    crate::usage_hosts(fleet, here)
        .map(|host| host.host_id().to_vec())
        .filter(|host| matches!(crate::reach(fleet, here, host), Reach::Online(_)))
        .collect()
}
