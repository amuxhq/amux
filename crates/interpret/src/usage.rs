//! The provider account an agent works on: who it is, how much of its
//! limits is used, and what the agent's work used of it. Each kind reads its
//! provider's words into these; the step that learned something says it
//! once, for the agent's host to keep.

use serde::{Deserialize, Serialize};
use wire::{LimitWindow, Limits, ProviderAccount, Spent, UsageReport};

use crate::serde_pb;

/// Five hours, in minutes.
pub(crate) const SESSION: u32 = 5 * 60;
/// Seven days, in minutes.
pub(crate) const WEEK: u32 = 7 * 24 * 60;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(with = "serde_pb::opt_msg")]
    account: Option<ProviderAccount>,
    /// Every window as last stated.
    #[serde(with = "serde_pb::opt_msg")]
    limits: Option<Limits>,
    /// What the step in hand learned, until it is written.
    #[serde(skip)]
    news: Option<UsageReport>,
}

impl Usage {
    /// The provider named the account it works on. Another's limits are not
    /// this one's.
    pub fn account(&mut self, account: Option<ProviderAccount>) {
        if self.account == account {
            return;
        }
        self.account = account;
        self.limits = None;
        self.news();
    }

    /// The provider stated some of its windows; a window it said the same of
    /// before is no news.
    pub fn limits(&mut self, read: &Limits) {
        let held = self.limits.get_or_insert_default();
        let before = held.clone();
        held.absorb(read);
        if !held.says_same(&before) {
            self.news().limits = Some(read.clone());
        }
    }

    /// Work used `spent`, beside what the step already counts for its model.
    pub fn spent(&mut self, spent: Spent) {
        if spent.tokens() == 0 {
            return;
        }
        let counted = &mut self.news().spent;
        match counted.iter_mut().find(|held| held.model == spent.model) {
            Some(held) => {
                held.input_tokens += spent.input_tokens;
                held.cache_read_tokens += spent.cache_read_tokens;
                held.cache_write_tokens += spent.cache_write_tokens;
                held.output_tokens += spent.output_tokens;
                held.reasoning_tokens += spent.reasoning_tokens;
                held.cost_micros = held
                    .cost_micros
                    .zip(spent.cost_micros)
                    .map(|(held, spent)| held + spent);
            }
            None => counted.push(spent),
        }
    }

    /// A turn that worked for `ms` ended.
    pub fn worked(&mut self, ms: u64) {
        if ms > 0 {
            self.news().work_ms += ms;
        }
    }

    /// When the limits that stop the agent are over.
    pub fn blocked_until(&self) -> Option<i64> {
        self.limits.as_ref()?.blocked_until()
    }

    /// What the step in hand says of the account, for the step.
    pub(crate) fn take(&mut self, now_ms: i64) -> Option<UsageReport> {
        let news = self.news.take()?;
        Some(UsageReport {
            at_ms: now_ms,
            account: self.account.clone(),
            ..news
        })
    }

    fn news(&mut self) -> &mut UsageReport {
        self.news.get_or_insert_default()
    }
}

/// An account known only by what it pays with.
pub(crate) fn paid_by(plan: &str) -> ProviderAccount {
    ProviderAccount {
        plan: plan.to_owned(),
        ..ProviderAccount::default()
    }
}

pub(crate) const API_KEY: &str = "API key";
pub(crate) const BEDROCK: &str = "Amazon Bedrock";

/// A provider's timestamp in words, in ms.
pub(crate) fn timestamp_ms(text: &str) -> Option<i64> {
    text.parse::<jiff::Timestamp>()
        .ok()
        .map(jiff::Timestamp::as_millisecond)
}

/// When a window that has started resets. A window starts with its first
/// use, and until then a provider says it resets a whole window from now,
/// which moves with every answer and means nothing.
pub(crate) fn started(resets_at_ms: Option<i64>, minutes: u32, now_ms: i64) -> Option<i64> {
    let unstarted = now_ms + i64::from(minutes) * 60_000 - 60_000;
    resets_at_ms.filter(|at| *at < unstarted)
}

/// A plan's id as people write it: `self_serve_business` is "Self serve
/// business".
pub(crate) fn plan_words(id: &str) -> String {
    let words = id.replace(['_', '-'], " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// A listing of every window the account has.
pub(crate) fn listing(windows: Vec<LimitWindow>, now_ms: i64) -> Limits {
    Limits {
        windows,
        listed_at_ms: now_ms,
        resets: None,
    }
}

/// Limits as goldens print them: each window by its length and what it
/// counts, with its use, and the resets to redeem.
#[cfg(any(test, feature = "golden"))]
pub(crate) fn describe_limits(limits: &Limits) -> String {
    let mut parts: Vec<String> = limits
        .windows
        .iter()
        .map(|window| {
            let scope = match window.scope.as_str() {
                "" => String::new(),
                scope => format!("/{scope}"),
            };
            format!(
                "{}m{scope}:{}%{}{}",
                window.minutes,
                window.used_percent,
                if window.blocked { " blocked" } else { "" },
                window
                    .resets_at_ms
                    .map(|at| format!(" resets={at}"))
                    .unwrap_or_default(),
            )
        })
        .collect();
    if limits.listed_at_ms > 0 {
        parts.push("all".to_owned());
    }
    if let Some(resets) = &limits.resets {
        parts.extend(resets.credits.iter().map(|credit| {
            format!(
                "reset {} {:?} expires={:?}",
                credit.id, credit.kind, credit.expires_at_ms
            )
        }));
    }
    parts.join(", ")
}

/// A step's usage as goldens print it, on one line.
#[cfg(any(test, feature = "golden"))]
pub(crate) fn describe(report: &UsageReport) -> String {
    let mut text = format!("usage at={}", report.at_ms);
    match &report.account {
        Some(account) => {
            text.push_str(&format!(
                " account={:?} plan={:?}",
                account.email, account.plan
            ));
            if !account.organization.is_empty() {
                text.push_str(&format!(" org={:?}", account.organization));
            }
            if !account.id.is_empty() {
                text.push_str(&format!(" id={:?}", account.id));
            }
        }
        None => text.push_str(" account=?"),
    }
    if let Some(limits) = &report.limits {
        text.push_str(&format!(" limits=[{}]", describe_limits(limits)));
    }
    for spent in &report.spent {
        text.push_str(&format!(
            " spent {} in={} read={} write={} out={} thought={}{}",
            spent.model,
            spent.input_tokens,
            spent.cache_read_tokens,
            spent.cache_write_tokens,
            spent.output_tokens,
            spent.reasoning_tokens,
            spent
                .cost_micros
                .map(|cost| format!(" cost={cost}u$"))
                .unwrap_or_default(),
        ));
    }
    if report.work_ms > 0 {
        text.push_str(&format!(" worked={}ms", report.work_ms));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spent(model: &str, input: u64, cost: Option<u64>) -> Spent {
        Spent {
            model: model.into(),
            input_tokens: input,
            cost_micros: cost,
            ..Spent::default()
        }
    }

    #[test]
    fn a_step_says_what_it_learned_once() {
        let mut usage = Usage::default();
        assert_eq!(usage.take(1), None);
        usage.account(Some(paid_by(API_KEY)));
        usage.spent(spent("a", 5, Some(10)));
        usage.spent(spent("a", 2, Some(1)));
        usage.spent(spent("b", 0, None));
        usage.worked(30);
        let report = usage.take(7).unwrap();
        assert_eq!(report.at_ms, 7);
        assert_eq!(report.spent, [spent("a", 7, Some(11))]);
        assert_eq!((report.limits, report.work_ms), (None, 30));
        usage.account(Some(paid_by(API_KEY)));
        assert_eq!(usage.take(8), None);
    }

    #[test]
    fn limits_said_again_are_no_news() {
        let read = |used: f64, at: i64| Limits {
            windows: vec![LimitWindow {
                minutes: SESSION,
                used_percent: used,
                observed_at_ms: at,
                ..LimitWindow::default()
            }],
            ..Limits::default()
        };
        let mut usage = Usage::default();
        usage.limits(&read(10.0, 1));
        assert!(usage.take(1).unwrap().limits.is_some());
        usage.limits(&read(10.0, 2));
        assert_eq!(usage.take(2), None);
        usage.limits(&read(11.0, 3));
        assert!(usage.take(3).is_some());
    }
}
