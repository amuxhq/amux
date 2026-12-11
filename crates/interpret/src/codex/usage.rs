//! Codex's account, its limits and what a thread spent, as Codex says them.

use codex_protocol::server::{Account, AccountRateLimitsResponse, AccountReadResponse};
use codex_protocol::thread::{RateLimitSnapshot, TokenUsageBreakdown};
use serde::{Deserialize, Serialize};
use wire::{LimitWindow, Limits, ProviderAccount, ResetCredit, ResetCredits, Spent};

use crate::usage;

/// The account `account/read` names; None when Codex is signed out.
pub fn account(read: &AccountReadResponse) -> Option<ProviderAccount> {
    let chatgpt = match read.account.as_ref()? {
        Account::Chatgpt(chatgpt) => chatgpt,
        Account::ApiKey(_) => return Some(usage::paid_by(usage::API_KEY)),
        Account::AmazonBedrock(_) => return Some(usage::paid_by(usage::BEDROCK)),
        other => return Some(usage::paid_by(&usage::plan_words(other.kind()))),
    };
    let plan = chatgpt.plan_type.as_ref();
    Some(ProviderAccount {
        email: chatgpt.email.clone().unwrap_or_default(),
        organization: chatgpt.workspace_name.clone().flatten().unwrap_or_default(),
        plan: plan.map_or_else(String::new, |plan| usage::plan_words(plan.as_str())),
        id: read
            .workspace_routing
            .as_ref()
            .and_then(|routing| routing.chatgpt_account_id.clone())
            .unwrap_or_default(),
    })
}

/// One limit's windows: the `codex` limit counts every model, and another
/// names what it counts. Codex says a limit was reached without saying
/// which window did, so the fullest is the one that blocks.
fn windows(limit: &RateLimitSnapshot, now_ms: i64) -> Vec<LimitWindow> {
    let scope = match limit.limit_id.as_deref() {
        None | Some("codex") => "",
        Some(id) => limit.limit_name.as_deref().unwrap_or(id),
    };
    let mut windows: Vec<_> = [&limit.primary, &limit.secondary]
        .into_iter()
        .flatten()
        .map(|window| {
            let minutes = window.window_duration_mins.unwrap_or(0).max(0) as u32;
            let resets_at = window.resets_at.map(|at| at * 1000);
            LimitWindow {
                minutes,
                scope: scope.to_owned(),
                used_percent: window.used_percent as f64,
                resets_at_ms: usage::started(resets_at, minutes, now_ms),
                blocked: window.used_percent >= 100,
                observed_at_ms: now_ms,
            }
        })
        .collect();
    if limit.rate_limit_reached_type.is_some()
        && let Some(fullest) = windows
            .iter_mut()
            .max_by(|a, b| a.used_percent.total_cmp(&b.used_percent))
    {
        fullest.blocked = true;
    }
    windows
}

/// What an update says: one limit's windows.
pub(super) fn updated_limits(limit: &RateLimitSnapshot, now_ms: i64) -> Limits {
    Limits {
        windows: windows(limit, now_ms),
        ..Limits::default()
    }
}

/// Every window of the account and the resets it can redeem, as Codex lists
/// them when asked. None for an account without any.
pub fn limits(read: &AccountRateLimitsResponse, now_ms: i64) -> Option<Limits> {
    let mut listed = windows(&read.rate_limits, now_ms);
    for limit in read.rate_limits_by_limit_id.iter().flatten() {
        for window in windows(limit.1, now_ms) {
            if !listed.iter().any(|held| held.same(&window)) {
                listed.push(window);
            }
        }
    }
    let resets = read.rate_limit_reset_credits.as_ref().map(|resets| {
        let credits = resets.credits.iter().flatten();
        ResetCredits {
            credits: credits
                .filter(|credit| credit.status == "available")
                .map(|credit| ResetCredit {
                    id: credit.id.clone(),
                    kind: credit.title.clone().unwrap_or_default(),
                    expires_at_ms: credit.expires_at.map(|at| at * 1000),
                })
                .collect(),
            observed_at_ms: now_ms,
        }
    });
    (!listed.is_empty() || resets.is_some()).then(|| Limits {
        resets,
        ..usage::listing(listed, now_ms)
    })
}

/// A thread's tokens over its life, as Codex last totalled them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Total {
    input: i64,
    cached: i64,
    written: i64,
    output: i64,
    reasoning: i64,
}

impl Total {
    pub(super) fn of(said: &TokenUsageBreakdown) -> Self {
        Self {
            input: said.input_tokens.unwrap_or(0),
            cached: said.cached_input_tokens.unwrap_or(0),
            written: said.cache_write_input_tokens.unwrap_or(0),
            output: said.output_tokens.unwrap_or(0),
            reasoning: said.reasoning_output_tokens.unwrap_or(0),
        }
    }

    /// What `model` spent since `before`.
    pub(super) fn since(self, before: Total, model: &str) -> Spent {
        let grew = |now: i64, then: i64| now.saturating_sub(then).max(0) as u64;
        let cached = grew(self.cached, before.cached);
        let written = grew(self.written, before.written);
        Spent {
            model: model.to_owned(),
            input_tokens: grew(self.input, before.input).saturating_sub(cached + written),
            cache_read_tokens: cached,
            cache_write_tokens: written,
            output_tokens: grew(self.output, before.output),
            reasoning_tokens: grew(self.reasoning, before.reasoning),
            cost_micros: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture<T: serde::de::DeserializeOwned>(text: &str) -> T {
        let frame: serde_json::Value = serde_json::from_str(text).unwrap();
        codex_protocol::result(&frame["result"]).unwrap()
    }

    #[test]
    fn the_listing_codex_gives_names_its_windows_and_resets() {
        let read = fixture(include_str!("../../fixtures/limits/codex.json"));
        assert_eq!(
            usage::describe_limits(&limits(&read, 1_796_932_837_000).unwrap()),
            "300m:0%, 10080m:1% resets=1797505481000, all, \
             reset RateLimitResetCredit_00000000000000000000000000000001 \
             \"Full reset (Weekly + 5 hr)\" expires=Some(1797113898000), \
             reset RateLimitResetCredit_00000000000000000000000000000002 \
             \"Full reset (Weekly + 5 hr)\" expires=Some(1798260260000)"
        );
    }

    #[test]
    fn the_account_is_its_email_and_workspace() {
        let read = fixture(include_str!("../../fixtures/limits/codex-account.json"));
        let account = account(&read).unwrap();
        assert_eq!(account.email, "someone@example.com");
        assert_eq!(account.plan, "Plus");
        assert_eq!(account.id, "00000000-0000-4000-8000-000000000001");
    }

    #[test]
    fn a_thread_spends_what_its_total_grew_by() {
        let total = |input, cached, output| Total {
            input,
            cached,
            output,
            ..Total::default()
        };
        let spent = total(33_309, 24_576, 10).since(total(15_554, 12_288, 5), "m");
        assert_eq!(
            (
                spent.input_tokens,
                spent.cache_read_tokens,
                spent.output_tokens
            ),
            (5_467, 12_288, 5)
        );
        let again = total(10, 5, 1);
        assert_eq!(again.since(again, "m").tokens(), 0);
    }
}
