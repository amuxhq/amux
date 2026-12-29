//! What this host's providers' accounts have left, kept fresh, and the
//! three calls clients make about it: what this host's agents and those in its
//! sandboxes used, a new reading of the limits, and redeeming a reset. And
//! what a sandbox tells its devices its agents used.
//!
//! The limits themselves are the core's, on this host's entry: each answer
//! of the no-agent helper ([`crate::offers`]) is handed to it, as each
//! agent's journal says more. Nothing here waits for them to show.

use std::sync::Arc;

use store::usage::{KEPT_MS, STRETCH_MS, Used, UsedBy};
use store::{Sqlite, StoreError};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use wire::{
    ActivityAccount, ActivityAgent, ActivityRow, ErrorCode, FollowActivityResponse,
    GetActivityRequest, GetActivityResponse, RedeemOutcome, RedeemResetRequest,
    RedeemResetResponse,
};

use crate::grpc::EventStream;
use crate::handle::Host;
use crate::offers::{CatalogueError, PROVIDERS};
use crate::runtime::ProfileRuntime;

/// How soon after one reading a client's ask for another is answered by it:
/// every client of a person's opens Usage on its own, and each asks.
const FRESH_MS: i64 = 10_000;

#[derive(Debug, thiserror::Error)]
pub enum UsageError {
    #[error("the edges rise, two or more, each on a quarter of an hour")]
    Edges,
    #[error("the store: {0}")]
    Store(#[from] StoreError),
    #[error("{0} gives its accounts no resets to redeem")]
    NoResets(String),
    #[error("this device is no longer signed in to that account")]
    SignedInElsewhere,
    #[error("redeeming the reset: {0}")]
    Helper(#[from] CatalogueError),
    #[error("the daemon is stopping")]
    Stopping,
}

impl UsageError {
    pub fn to_wire(&self) -> wire::Error {
        let code = match self {
            Self::Edges | Self::NoResets(_) => ErrorCode::InvalidArgument,
            Self::Store(_) => ErrorCode::Internal,
            Self::SignedInElsewhere => ErrorCode::FailedPrecondition,
            Self::Helper(error) => return error.to_wire(),
            Self::Stopping => ErrorCode::Unavailable,
        };
        wire::Error {
            code: code as i32,
            message: self.to_string(),
            details: Vec::new(),
        }
    }
}

/// HostService.GetActivity: what this host's own agents used between each
/// two of the edges asked for, each row costed, with the agents the rows
/// name.
pub async fn activity(
    host: &impl Host,
    request: GetActivityRequest,
) -> Result<GetActivityResponse, wire::Error> {
    let edges_ms = request.edges_ms;
    let rising = edges_ms.windows(2).all(|pair| pair[0] < pair[1]);
    let kept = edges_ms.iter().all(|edge| edge % STRETCH_MS == 0);
    if edges_ms.len() < 2 || !rising || !kept {
        return Err(UsageError::Edges.to_wire());
    }
    let (used, agents) = host
        .read(move |store| store.activity(&edges_ms))
        .await
        .map_err(|error| UsageError::Store(error).to_wire())?;
    let (rows, agents) = told(used, agents, crate::prices::cost);
    Ok(GetActivityResponse { rows, agents })
}

/// What was used and by whom, as the wire has it, each row costed by `cost`.
fn told(
    used: Vec<Used>,
    agents: Vec<UsedBy>,
    cost: impl Fn(&Used) -> Option<u64>,
) -> (Vec<ActivityRow>, Vec<ActivityAgent>) {
    let rows = used
        .into_iter()
        .filter_map(|used| {
            let agent = agents
                .iter()
                .position(|by| (&by.agent, &by.sandbox) == (&used.agent, &used.sandbox))?;
            Some(ActivityRow {
                bucket: used.stretch as u32,
                agent: agent as u32,
                cost_micros: cost(&used),
                account_key: used.account,
                model: used.model,
                input_tokens: used.input_tokens,
                cache_read_tokens: used.cache_read_tokens,
                cache_write_tokens: used.cache_write_tokens,
                output_tokens: used.output_tokens,
                reasoning_tokens: used.reasoning_tokens,
                work_ms: used.work_ms,
            })
        })
        .collect();
    let agents = agents
        .into_iter()
        .map(|agent| ActivityAgent {
            agent_id: agent.agent,
            provider: agent.provider,
            name: agent.name,
            repository: agent.repository,
            deleted: agent.deleted,
            sandbox_id: agent.sandbox.unwrap_or_default(),
        })
        .collect();
    (rows, agents)
}

/// What an agent's step says it used is on its account at the latest this long
/// after, so of what was told only this much is looked at again.
const SETTLES_MS: i64 = 60 * 60_000;

/// SandboxControlService.FollowActivity, as this sandbox's store has it now:
/// everything used since the quarter of an hour `from_ms` is in.
fn used_since(
    store: &Sqlite,
    from_ms: i64,
    now_ms: i64,
) -> Result<FollowActivityResponse, StoreError> {
    let from_ms = from_ms.max(now_ms - KEPT_MS);
    let from_ms = from_ms - from_ms.rem_euclid(STRETCH_MS);
    let stretches = (now_ms - from_ms) / STRETCH_MS + 2;
    let edges: Vec<i64> = (0..=stretches).map(|n| from_ms + n * STRETCH_MS).collect();
    let (used, agents) = store.activity(&edges)?;
    let mut accounts = store.accounts()?;
    accounts.retain(|account| used.iter().any(|used| used.account == account.key));
    let (rows, agents) = told(used, agents, |used| used.cost_micros);
    Ok(FollowActivityResponse {
        from_ms,
        rows,
        agents,
        accounts: accounts
            .into_iter()
            .map(|of| ActivityAccount {
                key: of.key,
                provider: of.provider,
                account: Some(of.account),
            })
            .collect(),
    })
}

/// What `runtime`'s agents used since `since_ms`, now and whenever they used
/// more.
pub(crate) fn follow_activity(
    runtime: &ProfileRuntime,
    since_ms: i64,
) -> EventStream<FollowActivityResponse> {
    let me = runtime.me();
    let writes = runtime.committed();
    let start = (me, writes, since_ms, None::<FollowActivityResponse>);
    Box::pin(futures_util::stream::unfold(
        start,
        |(me, mut writes, mut from_ms, mut last)| async move {
            loop {
                if last.is_some() {
                    writes.changed().await.ok()?;
                }
                writes.mark_unchanged();
                let runtime = me.upgrade()?;
                let now_ms = runtime.clock_now();
                let read = runtime.read_rows(move |store| used_since(store, from_ms, now_ms));
                let now = read.await.ok()?;
                drop(runtime);
                if last.as_ref() != Some(&now) {
                    let newest = now.rows.last().map_or(0, |row| i64::from(row.bucket));
                    from_ms = from_ms.max(now.from_ms + newest * STRETCH_MS - SETTLES_MS);
                    last = Some(now.clone());
                    return Some((Ok(now), (me, writes, from_ms, last)));
                }
            }
        },
    ))
}

impl ProfileRuntime {
    /// Asks each provider that has limits for them again, in the
    /// background, unless it answered moments ago.
    pub(crate) fn refresh_limits(&self) {
        let now = self.clock_now();
        for provider in self.offers().with_limits(&self.launch()) {
            if self.offers().ask_again(&provider, now, FRESH_MS) {
                self.refresh(&provider);
            }
        }
    }

    /// Reads the limits again as often as the copies of what providers
    /// offer age. No agent reports them while none runs, and a window
    /// resets, or another device uses the account, all the same.
    pub(crate) fn start_reading_limits(&self) -> JoinHandle<()> {
        let runtime = self.me();
        let clock = self.clock().clone();
        tokio::spawn(async move {
            loop {
                let Some(every) = runtime
                    .upgrade()
                    .map(|runtime| runtime.launch().catalogue_max_age_ms)
                else {
                    return;
                };
                clock.sleep_until(clock.now_ms() + every).await;
                if let Some(runtime) = runtime.upgrade() {
                    runtime.refresh_limits();
                }
            }
        })
    }

    /// Redeems a reset of the account `request` names, then reads the
    /// limits again. On a task of its own: a caller that goes away leaves it
    /// to finish, since the provider may have redeemed the reset already.
    pub(crate) async fn redeem_reset(
        self: &Arc<Self>,
        request: RedeemResetRequest,
    ) -> Result<RedeemOutcome, UsageError> {
        if request.provider != wire::agents::CODEX {
            return Err(UsageError::NoResets(request.provider));
        }
        let (answer, answered) = oneshot::channel();
        let runtime = self.clone();
        tokio::spawn(async move {
            let provider = request.provider.clone();
            let run = runtime.offers().run(&provider);
            let _run = run.lock().await;
            let redeemed = runtime.run_redeem(&request).await;
            let moved = matches!(redeemed, Ok(outcome) if outcome != RedeemOutcome::NothingToReset);
            let _ = answer.send(redeemed);
            if moved {
                runtime.offers().ask_again(&provider, i64::MAX, 0);
                if let Err(error) = runtime.ask_own(&provider).await {
                    tracing::warn!(provider, %error, "reading the limits after a reset failed");
                }
            }
        });
        answered.await.unwrap_or(Err(UsageError::Stopping))
    }

    /// Runs `amux internal redeem`. The caller holds the provider's run
    /// lock.
    async fn run_redeem(&self, request: &RedeemResetRequest) -> Result<RedeemOutcome, UsageError> {
        let launch = self.launch();
        let args = [
            "redeem".to_owned(),
            request.provider.clone(),
            format!("--command={}", launch.codex_command),
            format!(
                "--account={}",
                daemon_core::blobs::hex(&request.account_key)
            ),
            format!("--host={}", daemon_core::blobs::hex(self.host().as_bytes())),
            format!("--credit={}", request.credit_id),
            format!("--idempotency-key={}", request.idempotency_key),
        ];
        let answer: RedeemResetResponse = self
            .run_internal(
                &args,
                "redeemed",
                &launch.provider_env,
                &launch,
                &self.dir().join(PROVIDERS),
            )
            .await?;
        match answer.outcome() {
            RedeemOutcome::Unspecified => Err(UsageError::SignedInElsewhere),
            outcome => Ok(outcome),
        }
    }
}
