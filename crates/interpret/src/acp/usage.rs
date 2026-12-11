//! What an ACP prompt spent, and Antigravity's account and limits, which
//! its program prints outside a conversation.

use acp_protocol::agent::Usage;
use serde::Deserialize;
use wire::{LimitWindow, Limits, ProviderAccount, Spent};

use crate::usage::{self, SESSION, WEEK};

/// What a prompt spent on `model`. Some agents count thinking in their
/// output and some beside it, so output is what the total leaves.
pub(super) fn spent(model: &str, used: &Usage) -> Spent {
    let read = used.cached_read_tokens.flatten().unwrap_or(0);
    let written = used.cached_write_tokens.flatten().unwrap_or(0);
    let thought = used.thought_tokens.flatten().unwrap_or(0);
    let rest = used
        .total_tokens
        .saturating_sub(used.input_tokens + read + written);
    Spent {
        model: model.to_owned(),
        input_tokens: used.input_tokens,
        cache_read_tokens: read,
        cache_write_tokens: written,
        output_tokens: rest.max(used.output_tokens),
        reasoning_tokens: thought,
        cost_micros: None,
    }
}

/// The account in what `agy login --status` prints: "Signed in as
/// someone@example.com (Google OAuth)."; None signed out.
pub fn antigravity_account(printed: &str) -> Option<ProviderAccount> {
    let line = printed
        .lines()
        .find_map(|line| line.trim().strip_prefix("Signed in as "))?;
    let email = line.split_whitespace().next()?;
    Some(match email.contains('@') {
        true => ProviderAccount {
            email: email.to_owned(),
            ..ProviderAccount::default()
        },
        false => usage::paid_by(usage::API_KEY),
    })
}

/// The windows in what `agy usage --json` prints, which is every one the
/// account has: each group of models has its own. None for output amux
/// cannot read.
pub fn antigravity_limits(printed: &str, now_ms: i64) -> Option<Limits> {
    #[derive(Deserialize)]
    struct Printed {
        command: Command,
    }
    #[derive(Deserialize)]
    struct Command {
        data: Data,
    }
    #[derive(Deserialize)]
    struct Data {
        groups: Vec<Group>,
    }
    #[derive(Deserialize)]
    struct Group {
        name: String,
        #[serde(default)]
        buckets: Vec<Bucket>,
    }
    #[derive(Deserialize)]
    struct Bucket {
        window: String,
        /// 0..1; absent for a window the account does not have.
        remaining_fraction: Option<f64>,
        /// Absent until its first use starts it.
        reset_time: Option<String>,
    }
    let printed: Printed = serde_json::from_str(printed).ok()?;
    let windows = printed
        .command
        .data
        .groups
        .iter()
        .flat_map(|group| group.buckets.iter().map(move |bucket| (group, bucket)))
        .filter_map(|(group, bucket)| {
            let left = bucket.remaining_fraction?;
            let minutes = match bucket.window.as_str() {
                "5h" => SESSION,
                "weekly" => WEEK,
                _ => 0,
            };
            let resets_at = bucket.reset_time.as_deref().and_then(usage::timestamp_ms);
            Some(LimitWindow {
                minutes,
                scope: group.name.clone(),
                used_percent: ((1.0 - left) * 1000.0).round() / 10.0,
                resets_at_ms: usage::started(resets_at, minutes, now_ms),
                blocked: left <= 0.0,
                observed_at_ms: now_ms,
            })
        })
        .collect();
    Some(usage::listing(windows, now_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antigravity_names_each_groups_windows() {
        let printed = include_str!("../../fixtures/limits/antigravity.json");
        assert_eq!(
            usage::describe_limits(&antigravity_limits(printed, 1_796_932_827_000).unwrap()),
            "10080m/Gemini Models:10.6% resets=1797112885000, \
             300m/Gemini Models:0%, \
             10080m/Claude and GPT models:0%, 300m/Claude and GPT models:0%, all"
        );
        assert_eq!(antigravity_limits("not signed in", 5), None);
    }

    #[test]
    fn antigravity_says_who_is_signed_in() {
        let printed = include_str!("../../fixtures/limits/antigravity-login.txt");
        assert_eq!(
            antigravity_account(printed).unwrap().email,
            "someone@example.com"
        );
        assert_eq!(antigravity_account("Not signed in."), None);
    }

    #[test]
    fn thinking_counts_once_wherever_the_agent_counts_it() {
        let used = |value| spent("m", &serde_json::from_value(value).unwrap());
        // Antigravity, inside output.
        let inside = used(
            serde_json::json!({"cachedReadTokens": 0, "cachedWriteTokens": 0,
            "inputTokens": 8936, "outputTokens": 27, "thoughtTokens": 26, "totalTokens": 8963}),
        );
        assert_eq!((inside.output_tokens, inside.reasoning_tokens), (27, 26));
        // OpenCode, beside it.
        let beside = used(
            serde_json::json!({"cachedReadTokens": 12928, "inputTokens": 82,
            "outputTokens": 3, "thoughtTokens": 10, "totalTokens": 13023}),
        );
        assert_eq!((beside.output_tokens, beside.tokens()), (13, 13_023));
    }
}
