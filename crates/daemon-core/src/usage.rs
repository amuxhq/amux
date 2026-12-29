//! The provider accounts this host knows of, on its own entry.
//!
//! What is kept is the store's: an agent's journal commit files what it
//! said of its account, and the driver hands in what a provider answered
//! when asked with no agent running. The entry goes to every client and
//! every paired host, and a busy agent's account moves with each turn, so
//! of what agents say only what a person would act on is said at once (a
//! window reaching its limit or resetting, a reset granted, another
//! sign-in); the rest follows at most once a minute.

use serde::{Deserialize, Serialize};
use wire::{AccountOnHost, FollowActivityResponse, Limits, ProviderAccount};

use crate::ids::{HostId, TimerId};
use crate::io::Output;
use crate::{Daemon, codec};

/// How far apart two entries that differ only in how much is used are.
pub const USE_EVERY_MS: u64 = 60_000;

/// How far back `AccountOnHost.tokens_7d` counts.
const RECENT_MS: i64 = 7 * 24 * 3_600_000;

/// What a provider answered of the account it is signed in to on this host,
/// asked with no agent running.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountRead {
    /// The provider's id.
    pub provider: String,
    /// None when it is signed out, or does not say.
    #[serde(with = "codec::optional")]
    pub account: Option<ProviderAccount>,
    #[serde(with = "codec::optional")]
    pub limits: Option<Limits>,
}

/// One provider's accounts as the entry says them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct OfProvider {
    provider: String,
    #[serde(with = "codec::messages")]
    accounts: Vec<AccountOnHost>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Accounts {
    said: Vec<OfProvider>,
    said_at_ms: u64,
    /// The timer to say the rest is armed.
    waiting: bool,
}

impl Accounts {
    /// `provider`'s, as the entry says them.
    pub(crate) fn of(&self, provider: &str) -> Vec<AccountOnHost> {
        self.said
            .iter()
            .find(|of| of.provider == provider)
            .map(|of| of.accounts.clone())
            .unwrap_or_default()
    }
}

impl Daemon {
    /// The provider answered what it is signed in to. That is asked seldom,
    /// and mostly because a person opened what shows it, so it is said at
    /// once.
    pub(crate) fn account_read(&mut self, read: &AccountRead, out: &mut Vec<Output>) {
        match self
            .store
            .signed_in_to(&read.provider, read.account.as_ref(), read.limits.as_ref())
        {
            Ok(()) => self.say_accounts(out),
            Err(error) => tracing::warn!(%error, "keeping a provider's account failed"),
        }
    }

    /// A sandbox this host controls said what its agents used.
    pub(crate) fn sandbox_activity(
        &mut self,
        sandbox: HostId,
        said: &FollowActivityResponse,
        out: &mut Vec<Output>,
    ) {
        match self.store.keep_sandbox_activity(&sandbox.0, said) {
            Ok(()) => self.accounts_moved(out),
            Err(error) => tracing::warn!(%error, "keeping what a sandbox used failed"),
        }
    }

    /// The accounts held may have moved: says them now when a person would
    /// act on the difference, else once a minute has passed since the last.
    pub(crate) fn accounts_moved(&mut self, out: &mut Vec<Output>) {
        let held = match self.store.accounts() {
            Ok(held) => held,
            Err(error) => return tracing::warn!(%error, "reading the accounts failed"),
        };
        let said = || {
            self.host_set
                .accounts
                .said
                .iter()
                .flat_map(|of| &of.accounts)
        };
        let acts_same = said().count() == held.len()
            && held.iter().all(|held| {
                said().any(|said| {
                    let limits = (said.limits.as_ref(), held.limits.as_ref());
                    said.key == held.key
                        && said.current == held.current
                        && said.account.as_ref() == Some(&held.account)
                        && match limits {
                            (Some(said), Some(held)) => said.acts_same(held),
                            (said, held) => said.is_none() == held.is_none(),
                        }
                })
            });
        let next = self.host_set.accounts.said_at_ms + USE_EVERY_MS;
        if !acts_same || self.timers.now_ms >= next {
            self.say_accounts(out);
        } else if !self.host_set.accounts.waiting {
            self.host_set.accounts.waiting = true;
            out.push(Output::ArmTimer {
                id: TimerId::Accounts,
                at_ms: next,
            });
        }
    }

    /// Puts the accounts as the store holds them on this host's entry.
    pub(crate) fn say_accounts(&mut self, out: &mut Vec<Output>) {
        if std::mem::take(&mut self.host_set.accounts.waiting) {
            out.push(Output::CancelTimer {
                id: TimerId::Accounts,
            });
        }
        let since = self.timers.now_ms as i64 - RECENT_MS;
        let read = self.store.accounts().and_then(|held| {
            let own = self.store.tokens_since(since, false)?;
            Ok((held, own, self.store.tokens_since(since, true)?))
        });
        let (held, own, in_sandboxes) = match read {
            Ok(read) => read,
            Err(error) => return tracing::warn!(%error, "reading the accounts failed"),
        };
        let mut said: Vec<OfProvider> = Vec::new();
        for held in held {
            if said.last().is_none_or(|of| of.provider != held.provider) {
                said.push(OfProvider {
                    provider: held.provider.clone(),
                    accounts: Vec::new(),
                });
            }
            let of = said.last_mut().expect("one was pushed");
            of.accounts.push(AccountOnHost {
                tokens_7d: own.get(&held.key).copied().unwrap_or(0),
                sandbox_tokens_7d: in_sandboxes.get(&held.key).copied().unwrap_or(0),
                key: held.key,
                account: Some(held.account),
                limits: held.limits,
                current: held.current,
            });
        }
        let accounts = &mut self.host_set.accounts;
        accounts.said_at_ms = self.timers.now_ms;
        if accounts.said != said {
            accounts.said = said;
            self.touched.host_set = true;
        }
    }

    /// The timer to say what moved since fired.
    pub(crate) fn accounts_due(&mut self, out: &mut Vec<Output>) {
        self.host_set.accounts.waiting = false;
        self.say_accounts(out);
    }
}

#[cfg(test)]
mod tests {
    use store::{AgentKey, AgentRow, Sqlite};
    use wire::{LimitWindow, Spent, Step, UsageReport};

    use super::*;
    use crate::{Input, StartOptions};

    const OWN: &[u8] = &[7; 16];
    const T: u64 = 1_800_000_000_000;

    fn core() -> Daemon {
        let mut store = Sqlite::open_in_memory(OWN).unwrap();
        let mut row = AgentRow::new(AgentKey::new(OWN, [1; 16]), wire::Kind::Codex, "/code");
        row.provider = "codex".into();
        store.put_agent(&row).unwrap();
        let mut daemon = Daemon::new(store, StartOptions::default());
        tick(&mut daemon, T);
        step(&mut daemon, Input::Started);
        let entry = wire::HostEntry {
            providers: vec![wire::ProviderOnHost {
                provider: "codex".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        step(&mut daemon, Input::OwnHost(Box::new(entry)));
        daemon
    }

    fn step(daemon: &mut Daemon, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        daemon.step(input, &mut out);
        out
    }

    fn tick(daemon: &mut Daemon, now_ms: u64) {
        step(
            daemon,
            Input::Tick {
                now_ms,
                link_ms: now_ms,
            },
        );
    }

    fn account() -> ProviderAccount {
        ProviderAccount {
            email: "a@b.c".into(),
            ..Default::default()
        }
    }

    fn limits(at: i64, used: f64, blocked: bool) -> Limits {
        Limits {
            windows: vec![LimitWindow {
                minutes: 300,
                used_percent: used,
                blocked,
                observed_at_ms: at,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// The provider answers, asked with no agent running.
    fn read(used: f64) -> Input {
        Input::AccountRead(Box::new(AccountRead {
            provider: "codex".into(),
            account: Some(account()),
            limits: Some(limits(T as i64, used, false)),
        }))
    }

    /// The agent's `frame` files `usage`.
    fn file(daemon: &mut Daemon, frame: u64, usage: UsageReport) {
        let said = Step {
            usage: Some(usage),
            ..Default::default()
        };
        let clock = store::CommitClock {
            now_ms: T as i64,
            notify_delay_ms: 0,
        };
        let key = AgentKey::new(OWN, [1; 16]);
        daemon.store.commit(&key, &[(frame, said)], clock).unwrap();
    }

    /// The agent's `frame` says how much of the window is used.
    fn says(daemon: &mut Daemon, frame: u64, used: f64, blocked: bool) -> Vec<Output> {
        let at_ms = (T + frame) as i64;
        let usage = UsageReport {
            at_ms,
            account: Some(account()),
            limits: Some(limits(at_ms, used, blocked)),
            ..Default::default()
        };
        file(daemon, frame, usage);
        let mut out = Vec::new();
        daemon.accounts_moved(&mut out);
        // The entry is rebuilt as a step ends.
        daemon.publish_host_set(&mut out);
        out
    }

    fn own_account(daemon: &Daemon) -> Option<AccountOnHost> {
        let own = daemon
            .host_set()
            .iter()
            .find(|entry| entry.host_id() == OWN);
        own?.providers[0].accounts.first().cloned()
    }

    fn used(daemon: &Daemon) -> f64 {
        let account = own_account(daemon).expect("an account");
        account.limits.unwrap().windows[0].used_percent
    }

    #[test]
    fn an_agents_use_alone_is_said_once_a_minute_and_a_limit_reached_at_once() {
        let mut daemon = core();
        assert_eq!(own_account(&daemon), None);
        step(&mut daemon, read(10.0));
        assert_eq!(used(&daemon), 10.0);

        let out = says(&mut daemon, 1, 20.0, false);
        assert_eq!(used(&daemon), 10.0);
        let armed = Output::ArmTimer {
            id: TimerId::Accounts,
            at_ms: T + USE_EVERY_MS,
        };
        assert!(out.contains(&armed), "{out:?}");
        // More of the same waits for the timer already armed.
        let out = says(&mut daemon, 2, 30.0, false);
        assert!(!out.contains(&armed), "{out:?}");
        tick(&mut daemon, T + USE_EVERY_MS);
        step(
            &mut daemon,
            Input::Timer {
                id: TimerId::Accounts,
            },
        );
        assert_eq!(used(&daemon), 30.0);

        says(&mut daemon, 3, 100.0, true);
        assert_eq!(used(&daemon), 100.0);
    }

    #[test]
    fn what_the_provider_answers_when_asked_is_said_at_once() {
        let mut daemon = core();
        step(&mut daemon, read(10.0));
        step(&mut daemon, read(11.0));
        assert_eq!(used(&daemon), 11.0);
    }

    #[test]
    fn what_an_agent_used_is_on_the_entry_after_a_restart() {
        let mut daemon = core();
        step(&mut daemon, read(10.0));
        let usage = UsageReport {
            at_ms: T as i64,
            spent: vec![Spent {
                model: "m".into(),
                input_tokens: 40,
                ..Default::default()
            }],
            ..Default::default()
        };
        file(&mut daemon, 1, usage);
        let out = step(&mut daemon, Input::Started);
        assert_eq!(own_account(&daemon).unwrap().tokens_7d, 40);
        assert!(
            out.iter()
                .any(|output| matches!(output, Output::Shell(crate::io::ShellWork::Hosts { .. })))
        );
    }
}
