//! Usage over several real hosts: one account on two of them is one, what
//! their agents used adds up, and a host out of reach is named as missing
//! while its limits are still known.

use std::sync::Arc;
use std::time::Duration;

use client::SystemClock;
use jiff::tz::TimeZone;
use net_harness::{AgentDecl, FakeKind, HostDecl, Net, Topology};
use provider_fakes::script::{Account, ListedWindow, Script, Step, TurnTokens};
use ui_runtime::Fleet;
use ui_view::{ActivityRange, LimitStanding};

const PATIENCE: Duration = Duration::from_secs(20);

/// One turn of 5,500 tokens on an account 93 percent used.
fn script() -> Script {
    Script {
        steps: vec![
            Step::Text {
                chunks: vec!["done".into()],
            },
            Step::TurnEnd,
        ],
        account: Account {
            email: Some("me@example.com".into()),
            limits: vec![ListedWindow {
                name: "five_hour".into(),
                scope: None,
                used_percent: 93.0,
                resets_in_s: Some(3_600),
            }],
            resets: Vec::new(),
            tokens: Some(TurnTokens {
                input: 1_000,
                cache_read: 4_000,
                cache_write: 0,
                output: 500,
                thinking: 0,
                cost: 0.25,
            }),
        },
        ..Script::default()
    }
}

async fn until(fleet: &Fleet, what: &str, holds: impl Fn(&Fleet) -> bool) {
    let mut changed = fleet.changed();
    let waited = tokio::time::timeout(PATIENCE, async {
        while !holds(fleet) {
            changed.changed().await.expect("the fleet is open");
        }
    });
    waited.await.unwrap_or_else(|_| panic!("never saw {what}"));
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_is_put_together_from_every_host() {
    let host = |name: &str| HostDecl {
        name: name.into(),
        lan: true,
        script: Some(script()),
        ..HostDecl::default()
    };
    let worker = |name: &str, on: &str| AgentDecl {
        script: Some(script()),
        ..AgentDecl::new(name, on).kind(FakeKind::Claude).prompt("go")
    };
    let topology = Topology::new()
        .host_decl(host("laptop"))
        .host_decl(host("desk"))
        .host_decl(host("box"))
        .link("laptop", "desk")
        .link("laptop", "box")
        .agent(worker("one", "desk"))
        .agent(worker("two", "box"));
    let mut net = Net::start(topology).await.unwrap();
    let local = net.host("laptop").unwrap().host_id.as_bytes().to_vec();
    let node =
        client::Client::in_memory(net.entrance("laptop").unwrap(), client::Surface::Terminal);
    let fleet = Fleet::connect(node, Arc::new(SystemClock)).await.unwrap();

    // A host says how much was used at most once a minute, but answers what
    // was used as soon as a turn is filed.
    until(&fleet, "both agents' turns end", |fleet| {
        let fleet = fleet.state();
        let done = fleet
            .agents()
            .filter(|agent| agent.last_said() == Some("done"));
        done.count() == 2
    })
    .await;
    // The hosts of a test net ask their providers nothing on their own, so
    // none yet knows its provider is signed in to the account.
    assert!(!fleet.usage(&local).accounts[0].signed_in);
    fleet.refresh_limits(&local).await;
    until(&fleet, "every host's reading of Claude's limits", |fleet| {
        let fleet = fleet.state();
        let read = ui_view::usage_hosts(&fleet, &local).filter(|host| {
            let mut claude = host.providers.iter().filter(|of| of.provider == "claude");
            claude.any(|of| of.accounts.iter().any(|account| account.current))
        });
        read.count() == 3
    })
    .await;
    let usage = fleet.usage(&local);
    // Each host reads every provider it has, so Codex's account may be here
    // too.
    let claude = usage.accounts.iter().filter(|of| of.provider == "claude");
    let [account] = &claude.collect::<Vec<_>>()[..] else {
        panic!("one sign-in on every host is one account: {usage:?}");
    };
    assert_eq!(account.email, "me@example.com");

    let zone = TimeZone::UTC;
    let today = fleet.activity(&local, ActivityRange::Week, &zone).await;
    assert_eq!((today.devices, today.missing.len()), (3, 0));
    assert_eq!(today.all.used.tokens, 11_000);
    assert_eq!(today.all.used.cost_micros, Some(500_000));
    let mut on: Vec<_> = today.all.agents.iter().map(|of| &of.device).collect();
    on.sort();
    assert_eq!(on, [&Some("box".to_owned()), &Some("desk".to_owned())]);
    assert_eq!(today.accounts.len(), 1);

    let before = fleet.usage(&local).activity_mark;
    let gone = net.host("box").unwrap().host_id.as_bytes().to_vec();
    net.remove_host("box").await.unwrap();
    until(&fleet, "the box out of reach", |fleet| {
        let reach = ui_view::reach(&fleet.state(), &local, &gone);
        !matches!(reach, ui_view::Reach::Online(_))
    })
    .await;
    assert_ne!(fleet.usage(&local).activity_mark, before);
    let today = fleet.activity(&local, ActivityRange::Week, &zone).await;
    assert_eq!(
        (today.devices, &today.missing[..]),
        (3, &["box".to_owned()][..])
    );
    assert_eq!(today.all.used.tokens, 5_500);
    // What the box said of the account while it was in reach still stands.
    let usage = fleet.usage(&local);
    let tightest = usage.nearest().unwrap().tightest().unwrap();
    assert_eq!(tightest.standing, LimitStanding::NearlyOut);
}
