//! What each connected account says it charged and has left, and the sizes its
//! plan has. Each device asks for itself, and only for somebody who looks.

use std::sync::Arc;

use sandbox_core::provider::{Since, Size, Usage};
use wire::{ReadProviderUsageRequest, SandboxProviderKind, SandboxProviderUsage};

use crate::runtime::ProfileRuntime;
use crate::shared::providers::connected;

/// How soon after one reading another ask is answered by it: every client of a
/// person's opens Usage on its own, and each asks.
const FRESH_MS: i64 = 60_000;

/// What is known of one account.
#[derive(Clone, Debug, Default)]
pub(super) struct Charges {
    asked_at: Option<i64>,
    /// As it was last read; none where that failed.
    usage: Option<(Usage, i64)>,
    asked_sizes: bool,
    /// None until the account said.
    pub sizes: Option<Vec<Size>>,
}

impl Charges {
    /// What a client is told, with the page the account's bills are on.
    pub fn status(&self, billing_url: Option<String>) -> SandboxProviderUsage {
        let usage = self.usage.as_ref().map(|(usage, _)| usage.clone());
        let usage = usage.unwrap_or_default();
        let micros = |spent: Option<u64>| spent.map(|spent| spent as i64);
        let [today, week, month] = usage.spent.map(micros);
        SandboxProviderUsage {
            plan: usage.plan.unwrap_or_default(),
            spent_today_micros: today,
            spent_week_micros: week,
            spent_month_micros: month,
            is_reckoned: usage.is_reckoned,
            allowance: usage.left.map(|left| wire::SandboxAllowance {
                hours_left: left.hours_left,
                hours: left.hours,
                renews_at_ms: left.renews_at as i64,
            }),
            read_at_ms: self.usage.as_ref().map_or(0, |(_, at)| *at),
            billing_url: billing_url.unwrap_or_default(),
        }
    }
}

impl ProfileRuntime {
    /// SandboxService.ReadProviderUsage: in the background, and not of an
    /// account asked moments ago.
    pub(crate) fn read_provider_usage(self: &Arc<Self>, asked: &ReadProviderUsageRequest) {
        let ms = |ms: i64| ms.max(0) as u64;
        let since = Since {
            today: ms(asked.today_from_ms),
            week: ms(asked.week_from_ms),
            month: ms(asked.month_from_ms),
        };
        let now = self.clock_now();
        self.of_each_account(
            |known| {
                let asked = known.asked_at.replace(now);
                let is_fresh = asked.is_some_and(|at| (at..at + FRESH_MS).contains(&now));
                if is_fresh {
                    known.asked_at = asked;
                }
                !is_fresh
            },
            Some(since),
        );
    }

    /// Asks each account not asked since amux started which sizes its plan has.
    pub(super) fn find_sizes(self: &Arc<Self>) {
        self.of_each_account(
            |known| !std::mem::replace(&mut known.asked_sizes, true),
            None,
        );
    }

    /// Asks every account at a provider that `is_due` for its sizes, and for
    /// what it charged where that is `since` some time. A failure is nobody's
    /// trouble: nothing is said of it.
    fn of_each_account(
        self: &Arc<Self>,
        is_due: impl Fn(&mut Charges) -> bool,
        since: Option<Since>,
    ) {
        let accounts: Vec<_> = self.shared().read(|list| connected(list).collect());
        for (id, account) in accounts {
            if account.kind() == SandboxProviderKind::Device
                || !self.sandboxes.of_charges(id.as_bytes(), &is_due)
            {
                continue;
            }
            let Some(open) = self.open_account(id, &account) else {
                continue;
            };
            let id = id.as_bytes().to_vec();
            let me = self.clone();
            tokio::spawn(async move {
                let failed = |error| tracing::info!(%error, "an account did not say what it has");
                let sizes = open.sizes().await.map_err(failed).ok();
                let usage = match since {
                    Some(since) => Some(open.usage(since).await.map_err(failed).ok()),
                    None => None,
                };
                let now = me.clock_now();
                me.sandboxes.of_charges(&id, |known| {
                    known.sizes = sizes.or(known.sizes.take());
                    if let Some(usage) = usage {
                        known.usage = usage.map(|usage| (usage, now));
                    }
                });
                me.sandboxes.moved.send_replace(());
            });
        }
    }
}
