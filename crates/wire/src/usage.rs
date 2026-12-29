//! What every holder of an account's limits does with them the same way:
//! the interpreter that hears them, the host that keeps them, and the
//! client that puts the hosts' together.

use sha2::{Digest as _, Sha256};

use crate::{ActivityRow, LimitWindow, Limits, ProviderAccount, ResetCredits, Spent};

impl LimitWindow {
    /// Whether two readings are of one window.
    pub fn same(&self, other: &Self) -> bool {
        self.minutes == other.minutes && self.scope == other.scope
    }

    /// The window as it stands at `now_ms`: one whose reset has passed is
    /// empty, whether or not the provider has been asked since.
    pub fn at(&self, now_ms: i64) -> Self {
        let mut window = self.clone();
        if window.resets_at_ms.is_some_and(|at| at <= now_ms) {
            window.used_percent = 0.0;
            window.blocked = false;
            window.resets_at_ms = None;
        }
        window
    }

    pub fn left_percent(&self) -> f64 {
        (100.0 - self.used_percent).clamp(0.0, 100.0)
    }
}

impl Limits {
    /// Takes another reading of the same account in, whichever of the two
    /// is newer: a provider's agents hear of some windows only, and two
    /// hosts each hear at their own time, so the newest word on each window
    /// stands, and one a full listing made since leaves out is gone.
    pub fn absorb(&mut self, other: &Limits) {
        self.listed_at_ms = self.listed_at_ms.max(other.listed_at_ms);
        for window in &other.windows {
            match self.windows.iter_mut().find(|held| held.same(window)) {
                Some(held) if held.observed_at_ms <= window.observed_at_ms => {
                    held.clone_from(window);
                }
                Some(_) => {}
                None => self.windows.push(window.clone()),
            }
        }
        let listed = self.listed_at_ms;
        self.windows
            .retain(|window| window.observed_at_ms >= listed);
        self.windows
            .sort_by(|a, b| (a.minutes, &a.scope).cmp(&(b.minutes, &b.scope)));
        let newer =
            |held: &ResetCredits, read: &ResetCredits| held.observed_at_ms <= read.observed_at_ms;
        if let Some(read) = &other.resets
            && self.resets.as_ref().is_none_or(|held| newer(held, read))
        {
            self.resets = Some(read.clone());
        }
    }

    /// Whether the two say the same thing, whenever each heard it.
    pub fn says_same(&self, other: &Limits) -> bool {
        let plain = |limits: &Limits| {
            let mut limits = limits.clone();
            limits.listed_at_ms = 0;
            for window in &mut limits.windows {
                window.observed_at_ms = 0;
            }
            if let Some(resets) = &mut limits.resets {
                resets.observed_at_ms = 0;
            }
            limits
        };
        plain(self) == plain(other)
    }

    /// Whether the two would have a person act alike: the same windows,
    /// each blocked or not and resetting when the other does, and the same
    /// resets to redeem. What is used apart from that moves with every turn.
    pub fn acts_same(&self, other: &Limits) -> bool {
        let plain = |limits: &Limits| {
            let mut limits = limits.clone();
            for window in &mut limits.windows {
                window.used_percent = 0.0;
                // Providers give the same reset to the second or the
                // microsecond from one answer to the next.
                window.resets_at_ms = window.resets_at_ms.map(|at| (at + 30_000) / 60_000);
            }
            limits
        };
        plain(self).says_same(&plain(other))
    }

    /// When work the provider refuses is taken again: the last reset of the
    /// windows that block it.
    pub fn blocked_until(&self) -> Option<i64> {
        self.windows
            .iter()
            .filter(|window| window.blocked)
            .filter_map(|window| window.resets_at_ms)
            .max()
    }
}

impl ProviderAccount {
    /// What the account is known by everywhere: the same on every host
    /// signed in to it, and for one the provider names no email of, the
    /// host's own. A hash, so it names nobody where it is kept or logged.
    pub fn key(&self, provider: &str, host: &[u8]) -> Vec<u8> {
        let email = self.email.trim().to_lowercase();
        let mut key = Sha256::new();
        let mut put = |part: &[u8]| {
            key.update((part.len() as u64).to_le_bytes());
            key.update(part);
        };
        put(provider.as_bytes());
        if email.is_empty() {
            put(b"");
            put(host);
            put(self.plan.as_bytes());
        } else {
            put(email.as_bytes());
            put(match self.id.is_empty() {
                true => self.organization.as_bytes(),
                false => self.id.as_bytes(),
            });
        }
        key.finalize()[..16].to_vec()
    }

    /// [`Self::key`] for an account a sandbox said. A person's sandboxes all
    /// work on the same sign-ins, so one the provider does not name is one
    /// account over all of them.
    pub fn key_in_sandboxes(&self, provider: &str) -> Vec<u8> {
        self.key(provider, b"sandboxes")
    }
}

impl Spent {
    /// Every token, whatever its kind.
    pub fn tokens(&self) -> u64 {
        self.input_tokens + self.cache_read_tokens + self.cache_write_tokens + self.output_tokens
    }
}

impl ActivityRow {
    /// Every token, whatever its kind.
    pub fn tokens(&self) -> u64 {
        self.input_tokens + self.cache_read_tokens + self.cache_write_tokens + self.output_tokens
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(minutes: u32, scope: &str, used: f64, observed: i64) -> LimitWindow {
        LimitWindow {
            minutes,
            scope: scope.to_owned(),
            used_percent: used,
            resets_at_ms: Some(1_000_000),
            blocked: false,
            observed_at_ms: observed,
        }
    }

    fn limits(listed: i64, windows: Vec<LimitWindow>) -> Limits {
        Limits {
            windows,
            listed_at_ms: listed,
            resets: None,
        }
    }

    #[test]
    fn a_partial_reading_moves_only_the_windows_it_names() {
        let mut held = limits(
            10,
            vec![
                window(10_080, "", 50.0, 10),
                window(10_080, "Fable", 27.0, 10),
            ],
        );
        held.absorb(&limits(0, vec![window(10_080, "", 51.0, 20)]));
        assert_eq!(
            held.windows,
            [
                window(10_080, "", 51.0, 20),
                window(10_080, "Fable", 27.0, 10)
            ]
        );
    }

    #[test]
    fn the_newest_word_stands_whichever_is_absorbed_first() {
        let old = limits(10, vec![window(300, "", 20.0, 10)]);
        let new = limits(20, vec![window(300, "", 30.0, 20)]);
        let (mut one, mut other) = (old.clone(), new.clone());
        one.absorb(&new);
        other.absorb(&old);
        assert_eq!(one, other);
        assert_eq!(one.windows[0].used_percent, 30.0);
    }

    #[test]
    fn a_window_a_later_listing_leaves_out_is_gone() {
        let mut held = limits(
            10,
            vec![window(300, "", 20.0, 10), window(10_080, "", 5.0, 10)],
        );
        held.absorb(&limits(30, vec![window(10_080, "", 6.0, 30)]));
        assert_eq!(held.windows, [window(10_080, "", 6.0, 30)]);
    }

    #[test]
    fn a_window_past_its_reset_is_empty() {
        let mut full = window(300, "", 100.0, 10);
        full.blocked = true;
        assert!(full.at(999_999).blocked);
        let after = full.at(1_000_000);
        assert_eq!((after.used_percent, after.blocked), (0.0, false));
        assert_eq!(after.resets_at_ms, None);
    }

    #[test]
    fn use_alone_is_not_something_to_act_on() {
        let held = limits(10, vec![window(300, "", 20.0, 10)]);
        let mut read = limits(20, vec![window(300, "", 40.0, 20)]);
        assert!(held.acts_same(&read) && !held.says_same(&read));
        read.windows[0].blocked = true;
        assert!(!held.acts_same(&read));
    }

    #[test]
    fn an_account_is_one_across_hosts_by_its_email_and_workspace() {
        let account = ProviderAccount {
            email: "Someone@Example.com".into(),
            organization: "Example".into(),
            plan: "Max".into(),
            id: String::new(),
        };
        let renamed = ProviderAccount {
            email: "someone@example.com".into(),
            plan: "Pro".into(),
            ..account.clone()
        };
        assert_eq!(account.key("claude", b"a"), renamed.key("claude", b"b"));
        assert_ne!(account.key("claude", b"a"), account.key("codex", b"a"));
        let workspace = ProviderAccount {
            id: "team".into(),
            ..account.clone()
        };
        assert_ne!(account.key("claude", b"a"), workspace.key("claude", b"a"));
        let key = ProviderAccount {
            plan: "API key".into(),
            ..ProviderAccount::default()
        };
        assert_ne!(key.key("claude", b"a"), key.key("claude", b"b"));
    }
}
