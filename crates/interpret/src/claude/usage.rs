//! Claude's account, its limits and what a turn spent, as Claude says them.

use claude_protocol::stream::init::AccountInfo;
use claude_protocol::stream::{ModelUsage, RateLimitInfo, UsageResult};
use wire::{LimitWindow, Limits, ProviderAccount, Spent};

use crate::usage::{self, SESSION, WEEK};

/// The account Claude's initialize answer names; None when Claude is signed
/// out, and where it names nothing to know one by.
pub fn account(info: &AccountInfo) -> Option<ProviderAccount> {
    let said = |field: &Option<String>| field.clone().filter(|text| !text.is_empty());
    match info.api_provider.as_deref() {
        None | Some("firstParty") => {}
        Some("bedrock") => return Some(usage::paid_by(usage::BEDROCK)),
        Some("vertex") => return Some(usage::paid_by("Google Vertex AI")),
        Some("foundry") => return Some(usage::paid_by("Microsoft Foundry")),
        Some(other) => return Some(usage::paid_by(&usage::plan_words(other))),
    }
    if let Some(email) = said(&info.email) {
        let plan = said(&info.subscription_type).unwrap_or_default();
        return Some(ProviderAccount {
            email,
            organization: said(&info.organization).unwrap_or_default(),
            plan: plan.strip_prefix("Claude ").unwrap_or(&plan).to_owned(),
            id: String::new(),
        });
    }
    said(&info.api_key_source).map(|_| usage::paid_by(usage::API_KEY))
}

/// The window a name in a limit event stands for: how long it runs, and
/// the model it counts when it counts one. None for one amux doesn't know.
fn named(name: &str) -> Option<(u32, &'static str)> {
    Some(match name {
        "five_hour" => (SESSION, ""),
        "seven_day" => (WEEK, ""),
        "seven_day_opus" => (WEEK, "Opus"),
        "seven_day_sonnet" => (WEEK, "Sonnet"),
        "seven_day_overage_included" => (WEEK, "Fable"),
        _ => return None,
    })
}

/// What a limit event says: the windows every account has, and the one the
/// event is about. A model's own window is said only by the listing Claude
/// gives when asked.
pub(super) fn event_limits(info: &RateLimitInfo, now_ms: i64) -> Limits {
    let refused = info.status == "rejected";
    let about = info.rate_limit_type.as_deref().unwrap_or_default();
    let window = |name: &str, used: Option<f64>, resets_at: Option<i64>| {
        let (minutes, scope) = named(name)?;
        let blocked = refused && name == about;
        let used = used
            .map(|used| (used * 1000.0).round() / 10.0)
            .or(blocked.then_some(100.0))?;
        Some(LimitWindow {
            minutes,
            scope: scope.to_owned(),
            used_percent: used,
            resets_at_ms: resets_at.map(|at| at * 1000),
            blocked,
            observed_at_ms: now_ms,
        })
    };
    let listed = info.unified_windows.iter().flatten();
    let mut windows: Vec<_> = listed
        .filter_map(|(name, said)| window(name, said.utilization, said.resets_at))
        .collect();
    let unlisted = info
        .unified_windows
        .as_ref()
        .is_none_or(|listed| !listed.contains_key(about));
    if unlisted {
        let resets_at = info.resets_at.map(|at| at as i64);
        windows.extend(window(about, info.utilization, resets_at));
    }
    // Refused for a window amux doesn't know: the fullest it does stands
    // for it.
    if refused
        && !windows.iter().any(|window| window.blocked)
        && let Some(fullest) = windows
            .iter_mut()
            .max_by(|a, b| a.used_percent.total_cmp(&b.used_percent))
    {
        fullest.blocked = true;
    }
    Limits {
        windows,
        ..Limits::default()
    }
}

/// Every window of the account, as Claude lists them when asked. None for an
/// account without any.
pub fn limits(result: &UsageResult, now_ms: i64) -> Option<Limits> {
    let read = result.rate_limits.as_ref()?;
    let paid_past = read
        .extra_usage
        .as_ref()
        .is_some_and(|extra| extra.is_enabled && !extra.spend_limit_reached);
    let windows = read
        .limits
        .as_ref()?
        .iter()
        .map(|limit| {
            let scope = limit.scope.as_ref().and_then(|scope| {
                let named = scope.model.as_ref().or(scope.surface.as_ref())?;
                named.display_name.clone()
            });
            LimitWindow {
                minutes: match limit.group.as_deref() {
                    Some("session") => SESSION,
                    Some("weekly") => WEEK,
                    _ => 0,
                },
                scope: scope.unwrap_or_default(),
                used_percent: limit.percent,
                resets_at_ms: limit.resets_at.as_deref().and_then(usage::timestamp_ms),
                blocked: limit.percent >= 100.0 && !paid_past,
                observed_at_ms: now_ms,
            }
        })
        .collect();
    Some(usage::listing(windows, now_ms))
}

/// What one model used, as a result tallies it.
pub(super) fn spent(model: &str, used: &ModelUsage) -> Spent {
    Spent {
        // A backend other than Anthropic's own has its own name for the
        // model; the price and the tally go by Anthropic's.
        model: used
            .canonical_model
            .clone()
            .filter(|canonical| !canonical.is_empty())
            .unwrap_or_else(|| model.to_owned()),
        input_tokens: used.input_tokens.unwrap_or(0),
        cache_read_tokens: used.cache_read_input_tokens.unwrap_or(0),
        cache_write_tokens: used.cache_creation_input_tokens.unwrap_or(0),
        output_tokens: used.output_tokens.unwrap_or(0),
        reasoning_tokens: used.thinking_tokens.unwrap_or(0),
        cost_micros: used.cost_usd.map(|cost| (cost * 1e6).round() as u64),
    }
}

#[cfg(test)]
mod tests {
    use claude_protocol::stream::{self, Output};

    use super::*;

    #[test]
    fn the_listing_claude_gives_names_every_window() {
        let frame: serde_json::Value =
            serde_json::from_str(include_str!("../../fixtures/limits/claude.json")).unwrap();
        let Ok(Output::ControlResponse(answer)) =
            stream::decode(&serde_json::to_vec(&frame).unwrap())
        else {
            panic!("not an answer");
        };
        let read = answer.result::<UsageResult>().unwrap().unwrap();
        assert_eq!(
            usage::describe_limits(&limits(&read, 5).unwrap()),
            "10080m:50% resets=1797047999724, 10080m/Fable:27% resets=1797047999724, all"
        );
    }

    #[test]
    fn a_window_paid_use_runs_past_does_not_block() {
        let read = |extra: bool| {
            let result: UsageResult = serde_json::from_value(serde_json::json!({
                "rate_limits": {
                    "limits": [{"group": "session", "percent": 100}],
                    "extra_usage": {"is_enabled": extra, "spend_limit_reached": false},
                }
            }))
            .unwrap();
            limits(&result, 5).unwrap().windows[0].blocked
        };
        assert!(read(false) && !read(true));
    }

    #[test]
    fn an_account_is_known_by_its_email_else_by_what_pays() {
        let read = |value| account(&serde_json::from_value(value).unwrap());
        let person = read(serde_json::json!({"apiProvider": "firstParty",
            "email": "a@b.c", "organization": "Org", "subscriptionType": "Claude Max"}));
        let person = person.unwrap();
        assert_eq!(
            (person.email.as_str(), person.plan.as_str()),
            ("a@b.c", "Max")
        );
        let plan = |value| read(value).map(|account| account.plan);
        assert_eq!(
            plan(serde_json::json!({"apiProvider": "firstParty",
                "apiKeySource": "ANTHROPIC_API_KEY"}))
            .as_deref(),
            Some("API key")
        );
        assert_eq!(
            plan(serde_json::json!({"apiProvider": "bedrock"})).as_deref(),
            Some("Amazon Bedrock")
        );
        assert_eq!(plan(serde_json::json!({"apiProvider": "firstParty"})), None);
    }
}
