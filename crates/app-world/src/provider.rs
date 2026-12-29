//! The providers' own side of a person's accounts: what is used of each, and
//! the resets they gave. It stands in for the services Claude and Codex ask,
//! which are the same wherever a person is signed in.

use std::collections::BTreeMap;

use app_core::kit::Ms;
use daemon_core::{AccountRead, Input};
use node::usage::UsageError;
use store::usage::STRETCH_MS;
use wire::{LimitWindow, Limits, RedeemOutcome, ResetCredit, ResetCredits};

use crate::inside::Inside;

/// Five hours and a week, in minutes: the windows both providers have.
pub const SESSION: u32 = 5 * 60;
pub const WEEK: u32 = 7 * 24 * 60;

/// An account as its provider has it. A device knows it as of when it last
/// asked.
#[derive(Clone, Debug)]
pub struct ProviderAccount {
    pub plan: String,
    /// None of it for an account paid by use.
    pub windows: Vec<LimitWindow>,
    pub resets: Vec<ResetCredit>,
    /// What each redemption came to, by its key: one asked for again
    /// redeems nothing more.
    redeemed: BTreeMap<String, RedeemOutcome>,
}

impl Default for ProviderAccount {
    fn default() -> Self {
        let window = |minutes| LimitWindow {
            minutes,
            ..LimitWindow::default()
        };
        Self {
            plan: "Plus".to_owned(),
            windows: vec![window(SESSION), window(WEEK)],
            resets: Vec::new(),
            redeemed: BTreeMap::new(),
        }
    }
}

impl ProviderAccount {
    /// This much of the window that runs for `minutes` is used, and it
    /// resets then.
    pub fn uses(&mut self, minutes: u32, percent: f64, resets_at: Ms) {
        let mut windows = self.windows.iter_mut();
        let window = windows.find(|window| window.minutes == minutes);
        let window = window.expect("the account has such a window");
        window.used_percent = percent;
        window.resets_at_ms = Some(resets_at);
    }

    /// The provider gives a reset the person may redeem.
    pub fn gives_reset(&mut self, id: &str) {
        self.resets.push(ResetCredit {
            id: id.to_owned(),
            kind: "Full reset".to_owned(),
            expires_at_ms: None,
        });
    }

    fn redeem(&mut self, credit: &str, key: &str) -> RedeemOutcome {
        if let Some(came) = self.redeemed.get(key) {
            return *came;
        }
        let held = self.resets.iter().position(|reset| reset.id == credit);
        let used = self.windows.iter().any(|window| window.used_percent > 0.0);
        let came = match held {
            None => RedeemOutcome::NoCredit,
            Some(_) if !used => RedeemOutcome::NothingToReset,
            Some(at) => {
                self.resets.remove(at);
                for window in &mut self.windows {
                    window.used_percent = 0.0;
                    window.resets_at_ms = None;
                    window.blocked = false;
                }
                RedeemOutcome::Reset
            }
        };
        self.redeemed.insert(key.to_owned(), came);
        came
    }

    fn limits(&self, now: Ms) -> Option<Limits> {
        let windows = self.windows.iter().map(|window| LimitWindow {
            observed_at_ms: now,
            ..window.clone()
        });
        (!self.windows.is_empty()).then(|| Limits {
            windows: windows.collect(),
            listed_at_ms: now,
            resets: Some(ResetCredits {
                credits: self.resets.clone(),
                observed_at_ms: now,
            }),
        })
    }
}

#[derive(Default)]
pub(crate) struct Providers {
    /// By provider, then by the email it is under.
    accounts: BTreeMap<(String, String), ProviderAccount>,
    /// Which account each device's programs are signed in to, by device and
    /// provider.
    signed_in: BTreeMap<(usize, String), String>,
}

fn named(email: &str, account: &ProviderAccount) -> wire::ProviderAccount {
    wire::ProviderAccount {
        email: email.to_owned(),
        plan: account.plan.clone(),
        ..wire::ProviderAccount::default()
    }
}

impl Inside {
    pub(crate) fn provider_account(&mut self, provider: &str, email: &str) -> &mut ProviderAccount {
        let key = (provider.to_owned(), email.to_owned());
        self.providers.accounts.entry(key).or_default()
    }

    /// The device's `provider` is signed in to another account, or none.
    pub(crate) fn signs_in(&mut self, at: usize, provider: &str, email: Option<&str>) {
        let place = (at, provider.to_owned());
        match email {
            Some(email) => {
                self.provider_account(provider, email);
                self.providers.signed_in.insert(place, email.to_owned());
            }
            None => {
                self.providers.signed_in.remove(&place);
            }
        }
        self.read_limits(at, provider);
    }

    /// Each provider the device is signed in to is asked again.
    pub(crate) fn refresh_limits(&mut self, at: usize) {
        let signed_in = self.providers.signed_in.keys();
        let here = signed_in.filter(|(device, _)| *device == at);
        let providers: Vec<String> = here.map(|(_, provider)| provider.clone()).collect();
        for provider in providers {
            self.read_limits(at, &provider);
        }
    }

    fn read_limits(&mut self, at: usize, provider: &str) {
        let now = self.now();
        let place = (at, provider.to_owned());
        let email = self.providers.signed_in.get(&place).cloned();
        let read = email.map(|email| {
            let account = self.provider_account(provider, &email);
            (named(&email, account), account.limits(now))
        });
        let (account, limits) = read.unzip();
        let read = AccountRead {
            provider: provider.to_owned(),
            account,
            limits: limits.flatten(),
        };
        self.net.feed(at, Input::AccountRead(Box::new(read)));
        self.heard_net();
    }

    pub(crate) fn sandbox_used(
        &mut self,
        at: usize,
        sandbox: &[u8; 16],
        name: &str,
        repository: &str,
        tokens: u64,
    ) {
        let provider = || wire::agents::CLAUDE.to_owned();
        let said = wire::FollowActivityResponse {
            from_ms: self.now() / STRETCH_MS * STRETCH_MS,
            rows: vec![wire::ActivityRow {
                account_key: b"claude".to_vec(),
                model: "claude-opus-5-5".to_owned(),
                input_tokens: tokens / 20,
                cache_read_tokens: tokens - tokens / 10,
                output_tokens: tokens / 20,
                work_ms: tokens / 1_000,
                ..Default::default()
            }],
            agents: vec![wire::ActivityAgent {
                agent_id: sandbox.to_vec(),
                provider: provider(),
                name: name.to_owned(),
                repository: repository.to_owned(),
                ..Default::default()
            }],
            accounts: vec![wire::ActivityAccount {
                key: b"claude".to_vec(),
                provider: provider(),
                account: None,
            }],
        };
        let sandbox = daemon_core::HostId(*sandbox);
        let said = Box::new(said);
        self.net.feed(at, Input::SandboxActivity { sandbox, said });
        self.heard_net();
    }

    /// Redeems a reset as the device's provider would, for the account the
    /// person read it on alone, and has the device read what is left.
    pub(crate) fn redeem(
        &mut self,
        at: usize,
        request: &wire::RedeemResetRequest,
    ) -> Result<RedeemOutcome, UsageError> {
        if request.provider != wire::agents::CODEX {
            return Err(UsageError::NoResets(request.provider.clone()));
        }
        let host = self.devices[at].shell.id.0;
        let place = (at, request.provider.clone());
        let email = self.providers.signed_in.get(&place).cloned();
        let email = email.ok_or(UsageError::SignedInElsewhere)?;
        let account = self.provider_account(&request.provider, &email);
        if named(&email, account).key(&request.provider, &host) != request.account_key {
            return Err(UsageError::SignedInElsewhere);
        }
        let came = account.redeem(&request.credit_id, &request.idempotency_key);
        self.read_limits(at, &request.provider);
        Ok(came)
    }
}
