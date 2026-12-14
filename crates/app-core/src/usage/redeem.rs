//! Redeeming a reset, which cannot be taken back.
//!
//! One at a time, and only on the account it was read on. An answer that is
//! lost is asked for once more under the same key, which the provider
//! redeems once however often it hears it. When that is lost too, nothing
//! more is redeemed of the account until a device has read what is left.

use ui_state::{FleetState, HostId};
use ui_view::ResetRedeemed;
use wire::{RedeemOutcome, RedeemResetRequest, RedeemResetResponse};

use super::view::RedeemStanding;
use super::{ResetOf, Usage, here, in_reach};
use crate::kit::{Cx, Failure, HostFacts, Ms, Outcome, ProfileId};

/// How long after one ask to read the limits the next may go: a device asked
/// sooner answers from what it has just read.
const READ_AGAIN_MS: Ms = 15_000;

/// A reset a device has been asked to redeem.
#[derive(Debug)]
pub(super) struct Redeeming {
    pub(super) account: Vec<u8>,
    on: HostId,
    request: RedeemResetRequest,
    /// The first answer was lost, and this is the same request again.
    again: bool,
    call: Option<Outcome<RedeemResetResponse>>,
}

/// What came of one, kept with its account until the person has seen it.
#[derive(Debug)]
pub(super) struct Came {
    pub(super) what: RedeemStanding,
    seen: bool,
    /// What is left must be read before any more is redeemed.
    unread: Option<Unread>,
}

#[derive(Debug)]
struct Unread {
    /// When the resets had last been read as the answer was lost.
    read_at: i64,
    ask_at: Ms,
}

impl Came {
    /// Nothing more is to be found out about it.
    pub(super) fn is_settled(&self) -> bool {
        self.unread.is_none()
    }
}

impl Usage {
    pub(super) fn redeem(&mut self, profile: &ProfileId, of: ResetOf, cx: &mut Cx<'_>) {
        let account = of.account.0;
        let Ok(on) = self.may_redeem(&account, profile, cx.told()) else {
            return;
        };
        let accounts = self.accounts(profile, cx.told());
        let named = accounts.iter().flat_map(|view| &view.accounts);
        let named = named.filter(|held| held.key.0 == account).last();
        let Some(provider) = named.map(|held| held.provider.clone()) else {
            return;
        };
        let request = RedeemResetRequest {
            provider,
            account_key: account.clone(),
            credit_id: of.reset,
            idempotency_key: hyphenated(&cx.new_id()),
        };
        self.came.remove(&account);
        let call = cx.host(profile, &on).change(request.clone());
        self.redeeming = Some(Redeeming {
            account,
            on,
            request,
            again: false,
            call: Some(call),
        });
    }

    pub(super) fn hear_redeemed(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if let Some(under_way) = &mut self.redeeming
            && let Some(landed) = cx.landed(&mut under_way.call)
        {
            if matches!(landed, Err(Failure::Unsure(_))) && !under_way.again {
                under_way.again = true;
                let at = cx.host(profile, &under_way.on);
                under_way.call = Some(at.change(under_way.request.clone()));
                return;
            }
            let what = match landed {
                Ok(answer) => redeemed(&answer),
                // The first may have been heard, whatever became of this.
                Err(_) if under_way.again => None,
                Err(why) => Some(RedeemStanding::Failed(why.to_string())),
            };
            let account = std::mem::take(&mut under_way.account);
            self.redeeming = None;
            let unread = what.is_none().then(|| Unread {
                read_at: resets_read(cx.told().fleet(profile).newest(), &account),
                ask_at: cx.now,
            });
            let came = Came {
                what: what.unwrap_or(RedeemStanding::MayHave),
                seen: false,
                unread,
            };
            self.came.insert(account, came);
        }
        let fleet = cx.told().fleet(profile).newest();
        for (account, came) in &mut self.came {
            came.unread
                .take_if(|unread| resets_read(fleet, account) != unread.read_at);
        }
    }

    /// Has the devices read again what is left of an account nobody may
    /// redeem from until then.
    pub(super) fn read_unread(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        for came in self.came.values_mut() {
            let Some(unread) = &mut came.unread else {
                continue;
            };
            if cx.now >= unread.ask_at {
                unread.ask_at = cx.now + READ_AGAIN_MS;
                for host in in_reach(cx.told().fleet(profile).newest()) {
                    let at = cx.host(profile, &host);
                    let asked = at.change(wire::RefreshLimitsRequest {});
                    cx.let_go(asked);
                }
            }
            cx.wake(unread.ask_at);
        }
    }

    /// Puts away what came of a reset once the person, having seen it, has
    /// gone from the account's page.
    pub(super) fn seen(&mut self, shown: bool, facts: &HostFacts) {
        let open = self.open.as_ref().filter(|_| shown);
        let looking = facts.active && !facts.locked;
        self.came.retain(|account, came| {
            let up = open == Some(account);
            came.seen |= up && looking;
            up || !came.seen || !came.is_settled()
        });
    }
}

fn redeemed(answer: &RedeemResetResponse) -> Option<RedeemStanding> {
    Some(RedeemStanding::Came(match answer.outcome() {
        RedeemOutcome::Reset => ResetRedeemed::Reset,
        RedeemOutcome::NothingToReset => ResetRedeemed::NothingToReset,
        RedeemOutcome::NoCredit => ResetRedeemed::NoCredit,
        RedeemOutcome::Unspecified => return None,
    }))
}

/// When any device last read the account's resets.
fn resets_read(fleet: Option<&FleetState>, account: &[u8]) -> i64 {
    let hosts = fleet.map(|fleet| ui_view::usage_hosts(fleet, here(fleet)));
    let accounts = hosts
        .into_iter()
        .flatten()
        .flat_map(|host| &host.providers)
        .flat_map(|provider| &provider.accounts);
    accounts
        .filter(|said| said.key == account)
        .filter_map(|said| said.limits.as_ref()?.resets.as_ref())
        .map(|resets| resets.observed_at_ms)
        .max()
        .unwrap_or(0)
}

/// Sixteen bytes as a UUID is written, which is how the provider wants a
/// key.
fn hyphenated(id: &[u8]) -> String {
    let hex: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
    let parts = [0..8, 8..12, 12..16, 16..20, 20..32];
    parts.map(|part| &hex[part]).join("-")
}
