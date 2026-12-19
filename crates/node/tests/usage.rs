//! What a host knows of its providers' accounts and what its agents used on
//! them, over the fakes: the limits on its entry, the activity and the
//! redeemed resets HostService answers with, counted once whatever stops
//! the daemon, and known to a paired host while this one is away.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use agent_dir::Clock;
use node::harness::{Calling, InMemory, Served, served_as};
use node::{Daemon, ProfileRuntime};
use provider_fakes::script::{Account, ListedWindow, SCRIPT_ENV, Script, Step, TurnTokens};
use support::synthetic::*;
use support::*;
use tonic::Code;
use wire::host_service_client::HostServiceClient;
use wire::{
    AccountOnHost, ActivityRow, GetActivityRequest, GetActivityResponse, RedeemOutcome,
    RedeemResetRequest, RefreshLimitsRequest, Spent, UsageReport,
};

use crate::support;

const QUARTER: i64 = 15 * 60_000;

/// The wall clock, some way ahead.
struct Ahead(AtomicI64);

impl Clock for Ahead {
    fn now_ms(&self) -> i64 {
        agent_dir::SystemClock.now_ms() + self.0.load(Ordering::SeqCst)
    }

    fn sleep_until(&self, at_ms: i64) -> agent_dir::Sleep {
        agent_dir::SystemClock.sleep_until(at_ms - self.0.load(Ordering::SeqCst))
    }
}

/// An account on both windows, the first `used` percent used.
fn account(used: f64) -> Account {
    let window = |name: &str, used_percent| ListedWindow {
        name: name.into(),
        scope: None,
        used_percent,
        resets_in_s: Some(3_600),
    };
    Account {
        email: Some("me@example.com".into()),
        limits: vec![window("five_hour", used), window("seven_day", 10.0)],
        resets: vec!["credit-1".into(), "credit-2".into()],
        tokens: Some(TurnTokens {
            input: 1_000,
            cache_read: 4_000,
            cache_write: 0,
            output: 500,
            thinking: 100,
            cost: 0.25,
        }),
    }
}

fn playing(account: Account) -> Script {
    Script {
        steps: vec![
            text("One."),
            Step::TurnEnd,
            text("Two."),
            Step::TurnEnd,
            text("Three."),
            Step::TurnEnd,
        ],
        account,
        ..Script::default()
    }
}

/// A host whose fakes play a script this test can change.
struct Desk {
    install: Install,
    clock: Arc<Ahead>,
    daemon: Daemon,
    runtime: Arc<ProfileRuntime>,
}

impl Desk {
    async fn start(script: &Script) -> Self {
        let install = Install::new();
        let clock = Arc::new(Ahead(AtomicI64::new(0)));
        let mut launch = install.launch("account", Vec::new());
        let path = install.path("account.json");
        std::fs::write(&path, serde_json::to_string(script).unwrap()).unwrap();
        launch
            .provider_env
            .insert(SCRIPT_ENV.to_owned(), path.to_string_lossy().into_owned());
        let options = node::StartOptions {
            clock: clock.clone(),
            ..install.serving("boot-1", launch)
        };
        let daemon = node::start(options, None).await.expect("the daemon starts");
        let runtime = runtime(&daemon, &install);
        Self {
            install,
            clock,
            daemon,
            runtime,
        }
    }

    fn play(&self, script: &Script) {
        let path = self.install.path("account.json");
        std::fs::write(path, serde_json::to_string(script).unwrap()).unwrap();
    }

    fn calls(&self) -> HostServiceClient<InMemory> {
        person(&self.runtime)
    }

    /// Has the host ask `provider` for the first time.
    async fn ask(&self, provider: &str) {
        self.runtime.host_catalogue(provider).await.unwrap();
    }

    async fn stop(self) {
        kill_all(&self.runtime).await;
        drop(self.runtime);
        self.daemon.shutdown().await.unwrap();
    }
}

fn person(runtime: &Arc<ProfileRuntime>) -> HostServiceClient<InMemory> {
    let calling = Calling::PersonHere(analytics::Client::Terminal);
    wire::host_service_client(served_as(runtime, Served::Profile, calling))
}

/// `host`'s accounts with `provider` as `runtime` lists them, once they
/// hold.
async fn accounts(
    runtime: &ProfileRuntime,
    host: node::HostId,
    provider: &str,
    holds: impl Fn(&[AccountOnHost]) -> bool,
) -> Vec<AccountOnHost> {
    until(&format!("{provider}'s accounts"), || {
        let entry = runtime.host_entry_of(host);
        let listed = entry.and_then(|entry| Some(entry.provider(provider)?.accounts.clone()));
        let holds = listed.as_deref().is_some_and(&holds);
        async move {
            match listed {
                Some(accounts) if holds => Ok(accounts),
                other => Err(format!("{other:?}")),
            }
        }
    })
    .await
    .unwrap()
}

/// The used share of the five-hour window of the account signed in to.
fn used(accounts: &[AccountOnHost]) -> Option<f64> {
    let current = accounts.iter().find(|account| account.current)?;
    let windows = &current.limits.as_ref()?.windows;
    Some(windows.iter().find(|w| w.minutes == 300)?.used_percent)
}

/// The two hours around now, as one stretch.
fn lately() -> GetActivityRequest {
    let now = agent_dir::SystemClock.now_ms();
    let this = now - now % QUARTER;
    GetActivityRequest {
        edges_ms: vec![this - 4 * QUARTER, this + 4 * QUARTER],
    }
}

/// What the host says its agents used lately, once it holds.
async fn activity(
    runtime: &Arc<ProfileRuntime>,
    holds: impl Fn(&GetActivityResponse) -> bool,
) -> GetActivityResponse {
    until("the activity", || {
        let mut calls = person(runtime);
        let holds = &holds;
        async move {
            let said = calls.get_activity(lately()).await.unwrap().into_inner();
            holds(&said)
                .then(|| said.clone())
                .ok_or(format!("{said:?}"))
        }
    })
    .await
    .unwrap()
}

fn tokens(row: &ActivityRow) -> u64 {
    row.input_tokens + row.cache_read_tokens + row.cache_write_tokens + row.output_tokens
}

/// A host names the account each provider is signed in to with its limits,
/// and reads them again when a client asks, unless it read them just now.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_names_its_accounts_and_reads_their_limits_again_when_asked() {
    let desk = Desk::start(&playing(account(40.0))).await;
    let host = desk.runtime.host();
    for provider in ["claude", "codex"] {
        desk.ask(provider).await;
        let listed = accounts(&desk.runtime, host, provider, |listed| {
            used(listed) == Some(40.0)
        })
        .await;
        let account = listed[0].account.as_ref().unwrap();
        assert_eq!(account.email, "me@example.com");
        assert_eq!(listed[0].key, account.key(provider, host.as_bytes()));
        assert_eq!(listed[0].limits.as_ref().unwrap().windows.len(), 2);
    }

    // A window reaching its limit shows at once; more use alone would wait
    // out its minute.
    desk.play(&playing(account(100.0)));
    let mut calls = desk.calls();
    calls.refresh_limits(RefreshLimitsRequest {}).await.unwrap();
    desk.clock.0.store(60_000, Ordering::SeqCst);
    let unread = desk.runtime.host_entry_of(host).unwrap();
    assert_eq!(
        used(&unread.provider("claude").unwrap().accounts),
        Some(40.0),
        "read moments before, not read again"
    );
    calls.refresh_limits(RefreshLimitsRequest {}).await.unwrap();
    for provider in ["claude", "codex"] {
        accounts(&desk.runtime, host, provider, |listed| {
            used(listed) == Some(100.0)
        })
        .await;
    }
    desk.stop().await;
}

/// An agent's turns are filed under it as they end, costed by the provider
/// where it says and by the price list where it does not; what it used
/// outlives it.
#[tokio::test(flavor = "multi_thread")]
async fn what_an_agent_used_is_filed_costed_and_outlives_it() {
    let desk = Desk::start(&playing(account(40.0))).await;
    for (provider, model, cost_micros) in [
        // The fake Claude says a quarter of a dollar a turn.
        ("claude", "opus", 500_000),
        // 2 x (1000 x $2 + 4000 x $0.10 + 500 x $10) per million.
        ("codex", "gpt-6.2-sol", 14_800),
    ] {
        desk.ask(provider).await;
        let mut request = create(&desk.install.work, &format!("{provider}-agent"), Some("go"));
        request.provider = provider.into();
        request.settings = Some(wire::AgentSettings {
            model: Some(model.into()),
            ..Default::default()
        });
        let calling = Calling::PersonHere(analytics::Client::Terminal);
        let served = served_as(&desk.runtime, Served::Profile, calling);
        let mut agents = wire::agent_service_client(served);
        let made = agents.create_agent(request).await.unwrap().into_inner();
        let agent = made.agent.unwrap().agent_id;
        let of = |said: &GetActivityResponse| -> Vec<ActivityRow> {
            let rows = said.rows.iter();
            rows.filter(|row| said.agents[row.agent as usize].agent_id == agent)
                .cloned()
                .collect()
        };
        activity(&desk.runtime, |said| {
            of(said).iter().map(tokens).sum::<u64>() == 5_500
        })
        .await;
        let prompt = match provider {
            "claude" => claude_prompt(b"p1", "again"),
            _ => wire::Input::new(
                b"p1".to_vec(),
                wire::CodexInput {
                    of: Some(wire::codex_input::Of::Prompt(wire::PromptInput {
                        text: "again".into(),
                        attachments: Vec::new(),
                        ..Default::default()
                    })),
                },
            ),
        };
        agents
            .send_input(wire::SendInputRequest {
                agent_id: agent.clone(),
                input: Some(prompt),
            })
            .await
            .unwrap();
        let said = activity(&desk.runtime, |said| {
            of(said).iter().map(tokens).sum::<u64>() == 11_000
        })
        .await;
        let rows = of(&said);
        let spent = rows.iter().find(|row| !row.model.is_empty()).unwrap();
        assert!(spent.model.contains(model), "{spent:?}");
        assert_eq!(spent.reasoning_tokens, 200);
        assert_eq!(spent.cost_micros, Some(cost_micros), "{spent:?}");
        let host = desk.runtime.host();
        let listed = accounts(&desk.runtime, host, provider, |_| true).await;
        assert_eq!(spent.account_key, listed[0].key);

        // The agent goes; what it used stays, under its name.
        desk.runtime
            .kill_agent(uuid::Uuid::from_slice(&agent).unwrap())
            .await
            .unwrap();
        agents
            .delete_agent(wire::DeleteAgentRequest {
                agent_id: agent.clone(),
                ..Default::default()
            })
            .await
            .unwrap();
        let said = activity(&desk.runtime, |said| {
            let mut agents = said.agents.iter();
            agents.any(|by| by.agent_id == agent && by.deleted)
        })
        .await;
        assert_eq!(of(&said).iter().map(tokens).sum::<u64>(), 11_000);
        let by = said.agents.iter().find(|by| by.agent_id == agent).unwrap();
        assert_eq!(by.name, format!("{provider}-agent"));
        assert_eq!(by.provider, provider);
    }
    desk.stop().await;
}

/// A step that says its agent used `tokens` of input.
fn spent(key: &str, tokens: u64) -> wire::Step {
    wire::Step {
        usage: Some(UsageReport {
            at_ms: agent_dir::SystemClock.now_ms(),
            spent: vec![Spent {
                model: "opus".into(),
                input_tokens: tokens,
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..item(key, "a reply")
    }
}

/// Each step counts once though the daemon is dropped, over and over, with
/// the agent writing on: what a step used is filed with the cursor past it.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_dies_over_and_over_counts_each_step_once() {
    let install = Install::new();
    let mut agent = SyntheticAgent::new(&install, "busy", 4_096);
    agent.register(&install);
    agent.go_live();
    let mut written = 0;
    for round in 0..6 {
        let daemon = install
            .start(&format!("boot-{round}"), quiet_launch())
            .await;
        let running = runtime(&daemon, &install);
        for n in 0..40 {
            agent.append(&spent(&format!("k{round}-{n}"), 1));
            written += 1;
            if n % 8 == round {
                agent.nudge().await;
            }
        }
        // Dropped wherever the reading of the journal has got to.
        let gone = Arc::downgrade(&running);
        drop(running);
        drop(daemon);
        until("the dropped daemon's tasks to end", || async {
            match gone.upgrade() {
                None => Ok(()),
                Some(_) => Err("still running".to_owned()),
            }
        })
        .await
        .unwrap();
    }
    let daemon = install.start("boot-last", quiet_launch()).await;
    let running = runtime(&daemon, &install);
    running.ingest(agent.id).await.unwrap();
    let said = activity(&running, |said| {
        said.rows.iter().map(tokens).sum::<u64>() >= written
    })
    .await;
    assert_eq!(said.rows.iter().map(tokens).sum::<u64>(), written);
    drop(running);
    daemon.shutdown().await.unwrap();
}

/// Edges that fall off the quarter hour, or do not rise, are refused: the
/// host has nothing finer to add up.
#[tokio::test(flavor = "multi_thread")]
async fn activity_is_asked_between_rising_quarter_hours() {
    let install = Install::new();
    let daemon = install.start("boot-1", quiet_launch()).await;
    let running = runtime(&daemon, &install);
    for edges_ms in [
        vec![],
        vec![QUARTER],
        vec![2 * QUARTER, QUARTER],
        vec![QUARTER, QUARTER],
        vec![QUARTER, 2 * QUARTER + 1],
    ] {
        let refused = person(&running)
            .get_activity(GetActivityRequest {
                edges_ms: edges_ms.clone(),
            })
            .await
            .unwrap_err();
        assert_eq!(refused.code(), Code::InvalidArgument, "{edges_ms:?}");
    }
    drop(running);
    daemon.shutdown().await.unwrap();
}

/// A reset is redeemed once however often one redemption is tried, for the
/// account it was read on and no other, by a person and never an agent.
#[tokio::test(flavor = "multi_thread")]
async fn a_reset_is_redeemed_once_for_the_account_a_person_read_it_on() {
    let desk = Desk::start(&playing(account(100.0))).await;
    let host = desk.runtime.host();
    desk.ask("codex").await;
    let resets = |accounts: &[AccountOnHost]| -> Vec<String> {
        let limits = accounts.first().and_then(|account| account.limits.clone());
        let resets = limits.and_then(|limits| limits.resets);
        let credits = resets.map(|resets| resets.credits).unwrap_or_default();
        credits.into_iter().map(|credit| credit.id).collect()
    };
    let listed = accounts(&desk.runtime, host, "codex", |listed| {
        resets(listed) == ["credit-1", "credit-2"]
    })
    .await;
    let first = RedeemResetRequest {
        provider: "codex".into(),
        account_key: listed[0].key.clone(),
        credit_id: "credit-1".into(),
        idempotency_key: "try-1".into(),
    };
    let redeemed = || std::fs::read_to_string(desk.install.path("account.redeemed"));

    // An agent here.
    let calling = Calling::Agent {
        host,
        agent: uuid::Uuid::new_v4(),
        name: "eager".into(),
        incarnation: 1,
        provider: "claude".into(),
        permission: None,
    };
    let served = served_as(&desk.runtime, Served::Link, calling);
    let refused = wire::host_service_client(served)
        .redeem_reset(first.clone())
        .await
        .unwrap_err();
    assert_eq!(refused.code(), Code::PermissionDenied, "{refused:?}");

    // Another account than the one signed in to, and a provider that gives
    // none.
    let mut calls = desk.calls();
    let elsewhere = RedeemResetRequest {
        account_key: vec![1; 16],
        ..first.clone()
    };
    let refused = calls.redeem_reset(elsewhere).await.unwrap_err();
    assert_eq!(refused.code(), Code::FailedPrecondition, "{refused:?}");
    let claude = RedeemResetRequest {
        provider: "claude".into(),
        ..first.clone()
    };
    let refused = calls.redeem_reset(claude).await.unwrap_err();
    assert_eq!(refused.code(), Code::InvalidArgument, "{refused:?}");
    assert!(redeemed().is_err(), "nothing was redeemed");

    // Tried twice with one key, as when the first answer was lost.
    for _ in 0..2 {
        let said = calls.redeem_reset(first.clone()).await.unwrap();
        assert_eq!(said.into_inner().outcome(), RedeemOutcome::Reset);
    }
    assert_eq!(redeemed().unwrap(), "credit-1 try-1\n");
    let again = RedeemResetRequest {
        idempotency_key: "try-2".into(),
        ..first
    };
    let said = calls.redeem_reset(again).await.unwrap();
    assert_eq!(said.into_inner().outcome(), RedeemOutcome::NoCredit);

    // The entry follows without anyone asking.
    accounts(&desk.runtime, host, "codex", |listed| {
        used(listed) == Some(0.0) && resets(listed) == ["credit-2"]
    })
    .await;
    desk.stop().await;
}

/// Two hosts signed in to one account name it by one key, and a client adds
/// up what each says its agents used. A paired host still names the account
/// after a restart with the other away.
#[tokio::test(flavor = "multi_thread")]
async fn paired_hosts_share_an_account_and_know_it_while_one_is_away() {
    let desk = Desk::start(&playing(account(40.0))).await;
    let laptop = Desk::start(&playing(account(40.0))).await;
    desk.ask("codex").await;
    laptop.ask("codex").await;
    let (desk_edge, laptop_edge) = (desk.runtime.edge().unwrap(), laptop.runtime.edge().unwrap());
    desk_edge.trust(&laptop_edge).await.unwrap();
    laptop_edge.trust(&desk_edge).await.unwrap();
    let link = laptop_edge.link_in_process(&desk_edge).unwrap();
    let (here, there) = (laptop.runtime.host(), desk.runtime.host());
    assert!(wait_for_route(&laptop_edge, there, PATIENCE).await);
    let read = |listed: &[AccountOnHost]| used(listed) == Some(40.0);
    let its = accounts(&laptop.runtime, there, "codex", read).await;
    let own = accounts(&laptop.runtime, here, "codex", read).await;
    assert_eq!(its[0].key, own[0].key);

    // The laptop carries a person's question to the desk.
    let channel = addressed(&laptop.runtime, &wire::authority(&there)).await;
    let carried = wire::host_service_client(channel)
        .get_activity(lately())
        .await
        .unwrap();
    assert!(carried.into_inner().rows.is_empty());

    // With the desk gone, and the laptop started again without it.
    drop((link, desk_edge, laptop_edge));
    desk.stop().await;
    let Desk {
        install,
        daemon,
        runtime: running,
        ..
    } = laptop;
    drop(running);
    daemon.shutdown().await.unwrap();
    let daemon = install.start("boot-2", quiet_launch()).await;
    let running = runtime(&daemon, &install);
    let kept = accounts(&running, there, "codex", read).await;
    assert_eq!(kept, its);
    drop(running);
    daemon.shutdown().await.unwrap();
}
