//! The Usage page's calls: what the agents used, asked of every device that
//! runs them and put together; a new reading of the limits; and redeeming a
//! reset.

use std::collections::HashMap;

use client::RpcError;
use futures_util::future::join_all;
use ui_state::HostId;
use ui_view::{ActivityRange, ActivityView, Reach, ResetRedeemed, UsageView};
use wire::{ErrorCode, RedeemOutcome, RedeemResetRequest};

use crate::{Fleet, inputs};

/// How long one device has to answer, in ms. The answer is read from its own store,
/// so a slower one is a device on its way out of reach, and the page shows
/// the rest without it.
const ANSWER_WITHIN_MS: i64 = 5_000;

impl Fleet {
    /// Every provider account the fleet knows with what is left of it, and
    /// the one the glyph shows, as they stand now. Windows reset and paces
    /// move with the clock alone, so a client reads this again as its own
    /// clock ticks, and when the fleet's hosts move.
    pub fn usage(&self, local_host: &[u8]) -> UsageView {
        ui_view::usage_view(&self.state(), local_host, self.clock().now_ms())
    }

    /// What the agents used over `range`, as the clock in `zone` has its
    /// hours and days. A device out of reach, or too slow to answer, is
    /// named as missing from it.
    pub async fn activity(
        &self,
        local_host: &[u8],
        range: ActivityRange,
        zone: &jiff::tz::TimeZone,
    ) -> ActivityView {
        let edges = ui_view::activity_edges(range, self.clock().now_ms(), zone);
        let client = self.client();
        let answers = self.usage_hosts(local_host).into_iter().map(|host| {
            let asked = client.host(&host);
            let edges = edges.clone();
            async move {
                let answer = self.within(asked.activity(edges)).await?.ok()?;
                Some((host, answer))
            }
        });
        let answers: HashMap<HostId, _> = join_all(answers).await.into_iter().flatten().collect();
        ui_view::activity_view(&self.state(), local_host, range, &edges, &answers)
    }

    /// Has every device in reach read its accounts' limits again. What they
    /// find shows on their entries in the fleet.
    pub async fn refresh_limits(&self, local_host: &[u8]) {
        let client = self.client();
        join_all(self.usage_hosts(local_host).into_iter().map(|host| {
            let asked = client.host(&host);
            async move {
                // A device that cannot be asked keeps the reading it has.
                let _ = self.within(asked.refresh_limits()).await;
            }
        }))
        .await;
    }

    /// Redeems a reset of an account, on a device signed in to it, which
    /// cannot be undone.
    pub async fn redeem_reset(
        &self,
        local_host: &[u8],
        account: &[u8],
        credit: &str,
    ) -> Result<ResetRedeemed, RpcError> {
        let account = self
            .usage(local_host)
            .accounts
            .into_iter()
            .find(|held| held.key.0 == account);
        let Some((account, on)) = account.and_then(|account| {
            let on = account.redeem_on.clone()?;
            Some((account, on))
        }) else {
            return Err(refused(
                ErrorCode::Unavailable,
                "no device signed in to the account is in reach",
            ));
        };
        let request = RedeemResetRequest {
            provider: account.provider,
            account_key: account.key.0,
            credit_id: credit.to_owned(),
            idempotency_key: uuid::Uuid::from_slice(&inputs::input_id())
                .unwrap_or_default()
                .to_string(),
        };
        let host = self.client().host(&on.0);
        let mut answer = host.redeem_reset(request.clone()).await;
        // An answer lost on the way leaves open whether the reset was
        // redeemed; the same request again says, and redeems nothing twice.
        if answer.as_ref().is_err_and(RpcError::is_transport) {
            answer = host.redeem_reset(request).await;
        }
        match answer? {
            RedeemOutcome::Reset => Ok(ResetRedeemed::Reset),
            RedeemOutcome::NothingToReset => Ok(ResetRedeemed::NothingToReset),
            RedeemOutcome::NoCredit => Ok(ResetRedeemed::NoCredit),
            RedeemOutcome::Unspecified => Err(refused(
                ErrorCode::Internal,
                "the device did not say what became of the reset",
            )),
        }
    }

    /// The devices that run agents and are in reach, this one included.
    fn usage_hosts(&self, local_host: &[u8]) -> Vec<HostId> {
        let fleet = self.state();
        ui_view::usage_hosts(&fleet, local_host)
            .map(|host| host.host_id().to_vec())
            .filter(|host| matches!(ui_view::reach(&fleet, local_host, host), Reach::Online(_)))
            .collect()
    }

    /// What `call` came to, or None when it took too long.
    async fn within<T>(&self, call: impl Future<Output = T>) -> Option<T> {
        let clock = self.clock();
        tokio::select! {
            answer = call => Some(answer),
            () = clock.sleep_until(clock.now_ms() + ANSWER_WITHIN_MS) => None,
        }
    }
}

fn refused(code: ErrorCode, message: &str) -> RpcError {
    RpcError::Refused(wire::Error {
        code: code as i32,
        message: message.to_owned(),
        details: Vec::new(),
    })
}
