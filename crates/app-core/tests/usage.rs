//! The accounts a fleet's hosts know put together, the glyph chosen from
//! them, and the activity the hosts answer with folded for the Usage page.

use std::collections::HashMap;

use app_core::usage::{Charged, charged};
use app_core::{
    AccountOn, ActivityRange, LimitStanding, UsageView, activity_edges, activity_view, usage_view,
};
use jiff::tz::TimeZone;
use ui_state::{FleetMsg, FleetState};
use wire::{
    AccountOnHost, ActivityAgent, ActivityRow, GetActivityResponse, HostEntry, LimitWindow, Limits,
    ProviderAccount, ProviderOnHost, ResetCredit, ResetCredits, SandboxAllowance,
    SandboxProviderUsage, host_entry, inventory_event, trusted,
};

const HOUR: i64 = 3_600_000;
const NOW: i64 = 1_800_000_000_000;
const MAC: &[u8] = b"mac";
const BOX: &[u8] = b"box";

fn host(id: &[u8], online: bool, providers: Vec<ProviderOnHost>) -> HostEntry {
    let reach = match online {
        true => trusted::Reach::Online(wire::Online::via(wire::RouteKind::Local)),
        false => trusted::Reach::Offline(wire::Offline::default()),
    };
    HostEntry {
        providers,
        ..HostEntry::trusted_host(id, String::from_utf8_lossy(id), reach)
    }
}

fn fleet(hosts: Vec<HostEntry>) -> FleetState {
    let mut fleet = FleetState::new();
    for host in hosts {
        fleet.update(FleetMsg::Event(Box::new(wire::InventoryEvent {
            of: Some(inventory_event::Of::Host(host)),
        })));
    }
    fleet
}

fn offers(provider: &str, accounts: Vec<AccountOnHost>) -> ProviderOnHost {
    ProviderOnHost {
        provider: provider.into(),
        accounts,
        ..Default::default()
    }
}

/// A window of `minutes` with `used` percent used, that resets in `left`.
fn window(minutes: u32, used: f64, left: i64) -> LimitWindow {
    LimitWindow {
        minutes,
        used_percent: used,
        resets_at_ms: Some(NOW + left),
        observed_at_ms: NOW,
        ..Default::default()
    }
}

fn person(email: &str) -> ProviderAccount {
    ProviderAccount {
        email: email.into(),
        plan: "Max".into(),
        ..Default::default()
    }
}

/// `account` as the host `on` says it.
fn account(
    provider: &str,
    on: &[u8],
    account: ProviderAccount,
    windows: Vec<LimitWindow>,
    tokens_7d: u64,
) -> AccountOnHost {
    AccountOnHost {
        key: account.key(provider, on),
        account: Some(account),
        limits: (!windows.is_empty()).then(|| Limits {
            windows,
            ..Default::default()
        }),
        tokens_7d,
        sandbox_tokens_7d: 0,
        current: true,
    }
}

fn mac(providers: Vec<ProviderOnHost>) -> UsageView {
    usage_view(&fleet(vec![host(MAC, true, providers)]), MAC, NOW)
}

#[test]
fn the_glyph_is_the_account_in_use_with_least_left() {
    let claude = |used_lately| {
        offers(
            "claude",
            vec![account(
                "claude",
                MAC,
                person("a@b.c"),
                vec![window(300, 30.0, 2 * HOUR), window(10_080, 46.0, 72 * HOUR)],
                used_lately,
            )],
        )
    };
    let codex = |used_lately| {
        offers(
            "codex",
            vec![account(
                "codex",
                MAC,
                person("a@b.c"),
                vec![window(10_080, 91.0, 24 * HOUR)],
                used_lately,
            )],
        )
    };
    let shown = |usage: &UsageView| {
        let account = usage.nearest().expect("an account with limits");
        let tightest = account.tightest().expect("it has limits");
        (
            account.provider.clone(),
            tightest.left_percent,
            tightest.standing,
        )
    };
    let both = mac(vec![claude(5), codex(5)]);
    assert_eq!(shown(&both), ("codex".into(), 9, LimitStanding::NearlyOut));
    // An account nothing was used on this week does not speak for the rest.
    assert_eq!(
        shown(&mac(vec![claude(5), codex(0)])),
        ("claude".into(), 54, LimitStanding::Fine)
    );
    // With none used, any may.
    assert_eq!(shown(&mac(vec![claude(0), codex(0)])).0, "codex");
}

#[test]
fn a_blocked_window_is_out_whatever_share_the_provider_gave() {
    let mut blocked = window(300, 98.0, HOUR);
    blocked.blocked = true;
    let usage = mac(vec![
        offers(
            "claude",
            vec![account("claude", MAC, person("a@b.c"), vec![blocked], 1)],
        ),
        offers(
            "codex",
            vec![account(
                "codex",
                MAC,
                person("a@b.c"),
                vec![window(300, 100.0, HOUR)],
                9,
            )],
        ),
    ]);
    let blocked = usage.nearest().unwrap().tightest().unwrap();
    assert_eq!(
        (blocked.left_percent, blocked.standing, blocked.pace),
        (0, LimitStanding::Blocked, None)
    );
}

#[test]
fn no_account_is_nearest_its_limit_when_none_has_limits() {
    let key = ProviderAccount {
        plan: "API key".into(),
        ..Default::default()
    };
    let of = |on| {
        offers(
            "claude",
            vec![account("claude", on, key.clone(), vec![], 7)],
        )
    };
    let fleet = fleet(vec![
        host(MAC, true, vec![of(MAC)]),
        host(BOX, true, vec![of(BOX)]),
    ]);
    let usage = usage_view(&fleet, MAC, NOW);
    assert_eq!(usage.nearest, None);
    let on: Vec<_> = usage.accounts.iter().map(|account| &account.on).collect();
    // One key on two devices is two accounts: nothing says they are one.
    assert!(on.contains(&&AccountOn::ThisDevice), "{on:?}");
    assert!(
        on.contains(&&AccountOn::Device { name: "box".into() }),
        "{on:?}"
    );
    assert_eq!(usage.accounts[0].plan, "API key");
}

#[test]
fn one_account_on_two_hosts_is_one_with_the_newest_word_on_each_window() {
    let mut old = window(300, 20.0, HOUR);
    old.observed_at_ms = NOW - HOUR;
    let of = |on, windows| {
        let mut account = account("codex", on, person("a@b.c"), windows, 10);
        account.limits.get_or_insert_default().resets = Some(ResetCredits {
            credits: vec![
                ResetCredit {
                    id: "kept".into(),
                    ..Default::default()
                },
                ResetCredit {
                    id: "expired".into(),
                    expires_at_ms: Some(NOW - 1),
                    ..Default::default()
                },
            ],
            observed_at_ms: NOW,
        });
        offers("codex", vec![account])
    };
    let mut phone = host(b"phone", true, vec![of(b"phone", vec![])]);
    phone.host.as_mut().unwrap().platform = wire::Platform::Ios as i32;
    let hosts = |box_online| {
        fleet(vec![
            host(MAC, true, vec![of(MAC, vec![old.clone()])]),
            host(
                BOX,
                box_online,
                vec![of(BOX, vec![window(300, 60.0, HOUR)])],
            ),
            phone.clone(),
        ])
    };
    let usage = usage_view(&hosts(true), MAC, NOW);
    let [account] = &usage.accounts[..] else {
        panic!("{:?}", usage.accounts);
    };
    assert_eq!(account.limits[0].left_percent, 40);
    assert_eq!(account.tokens_7d, 20);
    assert_eq!(account.resets.len(), 1);
    assert_eq!(account.on, AccountOn::AnyDevice);
    assert_eq!(account.redeem_on.as_ref().unwrap().0, MAC);

    // A phone redeems on a device in reach, and on none when none is.
    let redeem_on = |fleet| {
        let account = usage_view(&fleet, b"phone", NOW).accounts.remove(0);
        account.redeem_on.map(|host| host.0)
    };
    assert!(redeem_on(hosts(false)).is_some_and(|host| host == MAC));
    let asleep = fleet(vec![host(
        BOX,
        false,
        vec![of(BOX, vec![window(300, 60.0, HOUR)])],
    )]);
    let usage = usage_view(&asleep, b"phone", NOW);
    assert_eq!(
        usage.nearest().unwrap().tightest().unwrap().left_percent,
        40
    );
    assert_eq!(redeem_on(asleep), None);
    // A device back in reach has activity to ask for again.
    assert_ne!(
        usage_view(&hosts(true), MAC, NOW).activity_mark,
        usage_view(&hosts(false), MAC, NOW).activity_mark
    );
}

#[test]
fn an_accounts_workspace_is_named_only_to_tell_it_from_another() {
    let of = |organization: &str| {
        account(
            "claude",
            MAC,
            ProviderAccount {
                organization: organization.into(),
                ..person("a@b.c")
            },
            vec![],
            0,
        )
    };
    let workspaces = |accounts| -> Vec<Option<String>> {
        let mut named: Vec<_> = mac(vec![offers("claude", accounts)])
            .accounts
            .into_iter()
            .map(|account| account.workspace)
            .collect();
        named.sort();
        named
    };
    assert_eq!(workspaces(vec![of("Home")]), [None]);
    assert_eq!(
        workspaces(vec![of("Home"), of("Work")]),
        [Some("Home".into()), Some("Work".into())]
    );
}

#[test]
fn an_account_signed_out_of_is_listed_last_and_never_the_nearest() {
    let mut old = account(
        "claude",
        MAC,
        person("a@b.c"),
        vec![window(300, 99.0, HOUR)],
        9,
    );
    old.current = false;
    let usage = mac(vec![
        offers("claude", vec![old]),
        offers(
            "codex",
            vec![account(
                "codex",
                MAC,
                person("a@b.c"),
                vec![window(300, 5.0, HOUR)],
                0,
            )],
        ),
    ]);
    let signed_in: Vec<bool> = usage.accounts.iter().map(|of| of.signed_in).collect();
    assert_eq!(signed_in, [true, false]);
    assert_eq!(
        usage.nearest().unwrap().tightest().unwrap().left_percent,
        95
    );
}

#[test]
fn accounts_are_listed_by_email_then_this_device_then_the_others() {
    let of = |on: &[u8], who: ProviderAccount| account("codex", on, who, vec![], 0);
    let on = |id: &[u8], accounts| host(id, true, vec![offers("codex", accounts)]);
    // Whatever their keys: some of these would come out another way by them.
    for plan in ["", "Plus", "Pro", "Team", "Max"] {
        let unnamed = || ProviderAccount {
            plan: plan.into(),
            ..Default::default()
        };
        let hosts = vec![
            on(b"zoo", vec![of(b"zoo", unnamed())]),
            on(BOX, vec![of(BOX, unnamed()), of(BOX, person("b@b.c"))]),
            on(MAC, vec![of(MAC, unnamed()), of(MAC, person("a@b.c"))]),
        ];
        let usage = usage_view(&fleet(hosts), MAC, NOW);
        let read = usage.accounts.iter().map(|account| match &account.on {
            AccountOn::AnyDevice => account.email.clone(),
            AccountOn::ThisDevice => "this".into(),
            AccountOn::Device { name } => name.clone(),
            AccountOn::Sandboxes => "sandboxes".into(),
        });
        let read: Vec<String> = read.collect();
        assert_eq!(read, ["a@b.c", "b@b.c", "this", "box", "zoo"], "{plan}");
    }
}

#[test]
fn a_window_is_paced_by_what_it_used_since_it_started() {
    let only = |window: LimitWindow| {
        let of = account("claude", MAC, person("a@b.c"), vec![window], 1);
        mac(vec![offers("claude", vec![of])]).accounts[0].limits[0].clone()
    };
    // Four of five hours gone with 71% used: another 29% takes 98 minutes
    // and the window resets in 60, so it lasts.
    let pace = only(window(300, 71.0, HOUR)).pace.unwrap();
    assert_eq!((pace.even_left_percent, pace.empties_at_ms), (20, None));
    // Half gone with three quarters used: empty two thirds of the way.
    let pace = only(window(300, 75.0, 150 * 60_000)).pace.unwrap();
    assert_eq!(pace.even_left_percent, 50);
    assert_eq!(pace.empties_at_ms, Some(NOW + 50 * 60_000));
    // A reading from half an hour ago gives the rate as of then.
    let mut read = window(300, 75.0, 120 * 60_000);
    read.observed_at_ms = NOW - 30 * 60_000;
    assert_eq!(
        only(read).pace.unwrap().empties_at_ms,
        Some(NOW + 20 * 60_000)
    );
    // One turn in the first minutes is no rate to go by.
    let pace = only(window(300, 4.0, 295 * 60_000)).pace.unwrap();
    assert_eq!(pace.empties_at_ms, None);
    // A window past its reset is whole again, and not running.
    let reset = only(window(300, 99.0, -1));
    assert_eq!((reset.left_percent, reset.pace), (100, None));
    assert_eq!(reset.resets_at_ms, None);
}

fn at(zone: &TimeZone, local: &str) -> i64 {
    let local: jiff::civil::DateTime = local.parse().unwrap();
    local
        .to_zoned(zone.clone())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

#[test]
fn bars_start_on_the_persons_own_hours_and_days_when_the_clocks_change() {
    let zone = TimeZone::get("Europe/Amsterdam").unwrap();
    for (noon, hours) in [
        ("2026-03-28T12:00", 24),
        ("2026-03-29T12:00", 23),
        ("2026-10-25T12:00", 25),
    ] {
        let edges = activity_edges(ActivityRange::Today, at(&zone, noon), &zone);
        assert_eq!(edges.len() - 1, hours, "{noon}");
    }
    let edges = activity_edges(ActivityRange::Week, at(&zone, "2026-03-31T09:30"), &zone);
    let midnights: Vec<i64> = [
        "2026-03-25T00:00",
        "2026-03-26T00:00",
        "2026-03-27T00:00",
        "2026-03-28T00:00",
        "2026-03-29T00:00",
        "2026-03-30T00:00",
        "2026-03-31T00:00",
        "2026-04-01T00:00",
    ]
    .map(|day| at(&zone, day))
    .to_vec();
    assert_eq!(edges, midnights);
    assert_eq!(edges[5] - edges[4], 23 * HOUR);
    let month = activity_edges(ActivityRange::Month, at(&zone, "2026-03-31T09:30"), &zone);
    assert_eq!(month.len() - 1, 30);
}

fn agent(id: &[u8], provider: &str, name: &str, repository: &str) -> ActivityAgent {
    ActivityAgent {
        agent_id: id.to_vec(),
        provider: provider.into(),
        name: name.into(),
        repository: repository.into(),
        ..Default::default()
    }
}

fn row(bucket: u32, account: &[u8], agent: u32, model: &str, tokens: u64) -> ActivityRow {
    ActivityRow {
        bucket,
        account_key: account.to_vec(),
        agent,
        model: model.into(),
        input_tokens: tokens / 10,
        cache_read_tokens: tokens * 8 / 10,
        output_tokens: tokens / 10,
        cost_micros: Some(tokens),
        ..Default::default()
    }
}

#[test]
fn activity_adds_up_across_hosts_and_folds_every_way() {
    let fleet = fleet(vec![
        host(MAC, true, vec![]),
        host(BOX, true, vec![]),
        host(b"away", false, vec![]),
    ]);
    let edges = [0, HOUR, 2 * HOUR];
    let mut deleted = agent(b"1", "codex", "Rotate the certs", "github.com/a/infra");
    deleted.deleted = true;
    let mut worked = row(0, b"c", 0, "", 0);
    worked.work_ms = 60_000;
    worked.cost_micros = None;
    let mut unpriced = row(1, b"x", 0, "gpt-reserve", 1_000);
    unpriced.cost_micros = None;
    let answers = HashMap::from([
        (
            MAC.to_vec(),
            GetActivityResponse {
                agents: vec![
                    agent(b"1", "claude", "Ship it", "github.com/a/amux"),
                    agent(b"2", "claude", "Fix it", "github.com/a/amux"),
                ],
                rows: vec![
                    row(0, b"c", 0, "claude-opus-5-5", 2_000),
                    row(1, b"c", 1, "claude-opus-5-5[1m]", 3_000),
                    worked,
                ],
            },
        ),
        (
            BOX.to_vec(),
            GetActivityResponse {
                agents: vec![deleted],
                rows: vec![unpriced, row(1, b"x", 0, "gpt-6.2-sol", 500)],
            },
        ),
    ]);
    let view = activity_view(&fleet, MAC, ActivityRange::Today, &edges, &answers);
    assert_eq!(
        (view.devices, &view.missing[..]),
        (3, &["away".to_owned()][..])
    );

    let all = &view.all;
    assert_eq!(all.used.tokens, 6_500);
    assert_eq!(all.used.cached_percent, Some(89));
    assert_eq!(all.used.work_ms, 60_000);
    // What has no price is left out, and said to be.
    assert_eq!(
        (all.used.cost_micros, all.used.unpriced),
        (Some(5_500), true)
    );

    let models: Vec<_> = all
        .models
        .iter()
        .map(|model| {
            (
                model.name.as_str(),
                model.used.tokens,
                model.used.cost_micros,
            )
        })
        .collect();
    assert_eq!(
        models,
        [
            ("Opus 5.5", 5_000, Some(5_000)),
            ("GPT Reserve", 1_000, None),
            ("GPT-6.2 Sol", 500, Some(500)),
        ]
    );
    let repositories: Vec<_> = all
        .repositories
        .iter()
        .map(|of| (of.repository.name.as_str(), of.agents, of.used.tokens))
        .collect();
    assert_eq!(repositories, [("amux", 2, 5_000), ("infra", 1, 1_500)]);
    let bars: Vec<Vec<_>> = all
        .bars
        .iter()
        .map(|bar| {
            bar.parts
                .iter()
                .map(|part| (part.provider_name.as_str(), part.used.tokens))
                .collect()
        })
        .collect();
    assert_eq!(
        bars,
        [
            vec![("Claude", 2_000)],
            vec![("Claude", 3_000), ("Codex", 1_500)],
        ]
    );
    let providers: Vec<_> = all
        .providers
        .iter()
        .map(|of| (of.provider_name.as_str(), of.used.tokens))
        .collect();
    assert_eq!(providers, [("Claude", 5_000), ("Codex", 1_500)]);
    // Two hosts' agents with one id are two agents.
    let agents: Vec<_> = all
        .agents
        .iter()
        .map(|of| (of.name.as_str(), of.device.as_deref(), of.deleted))
        .collect();
    assert_eq!(
        agents,
        [
            ("Fix it", None, false),
            ("Ship it", None, false),
            ("Rotate the certs", Some("box"), true),
        ]
    );
    let codex = view.of(&wire::ByteKey(b"x".to_vec())).unwrap();
    assert_eq!((codex.used.tokens, codex.agents.len()), (1_500, 1));
    assert_eq!(codex.bars.len(), 2);
}

/// A sandbox of the person's, asleep, whose Claude does not say whose it is.
fn sandbox(id: &[u8], limits: Vec<LimitWindow>) -> HostEntry {
    let unnamed = account("claude", id, ProviderAccount::default(), limits, 1_000_000);
    let mut host = host(id, false, vec![offers("claude", vec![unnamed])]);
    if let Some(host_entry::Standing::Trusted(trusted)) = &mut host.standing {
        trusted.sandbox = true;
        trusted.reach = Some(trusted::Reach::Asleep(wire::Asleep::default()));
    }
    host
}

/// What a device answers that holds what an agent used in a sandbox.
fn holds(sandbox: &[u8], own: u64, theirs: u64) -> GetActivityResponse {
    let claude = ProviderAccount::default().key_in_sandboxes("claude");
    GetActivityResponse {
        agents: vec![
            agent(b"1", "claude", "Ship it", "github.com/a/amux"),
            ActivityAgent {
                sandbox_id: sandbox.to_vec(),
                deleted: true,
                ..agent(b"2", "claude", "Try it", "github.com/a/amux")
            },
        ],
        rows: vec![
            row(0, b"c", 0, "claude-opus-5-5", own),
            row(0, &claude, 1, "claude-opus-5-5", theirs),
        ],
    }
}

/// Both devices hold what one sandbox used, each less of some of it. A sandbox
/// is no device, whether it is there still or not.
#[test]
fn a_sandbox_counts_once_whoever_holds_what_it_used() {
    let gone = b"gone";
    let fleet = fleet(vec![
        host(MAC, true, vec![]),
        host(BOX, true, vec![]),
        sandbox(b"other", vec![]),
    ]);
    let mut answers = HashMap::from([
        (MAC.to_vec(), holds(gone, 1_000, 500)),
        (BOX.to_vec(), holds(gone, 2_000, 700)),
    ]);
    let mac = answers.get_mut(MAC).unwrap();
    let account = mac.rows[1].account_key.clone();
    mac.rows.push(row(1, &account, 1, "claude-opus-5-5", 40));
    let edges = [0, HOUR, 2 * HOUR];
    let view = activity_view(&fleet, MAC, ActivityRange::Today, &edges, &answers);
    assert_eq!(view.all.used.tokens, 1_000 + 2_000 + 700 + 40);
    assert_eq!((view.devices, &view.missing[..]), (2, &[][..]));
    assert_eq!(view.all.agents.len(), 3);
}

/// A provider doesn't say in a sandbox whose sign-in it works on. It is the
/// one account a device of the person's is signed in to.
#[test]
fn what_sandboxes_work_on_is_the_account_their_devices_have() {
    let mut used = account("claude", MAC, person("a@b.c"), vec![], 10);
    used.sandbox_tokens_7d = 700;
    let mut also = account("claude", BOX, person("a@b.c"), vec![], 20);
    also.sandbox_tokens_7d = 500;
    let sandboxes = || {
        [
            sandbox(b"one", vec![window(300, 20.0, HOUR)]),
            sandbox(b"two", vec![]),
        ]
    };
    let devices = [
        host(MAC, true, vec![offers("claude", vec![used.clone()])]),
        host(BOX, true, vec![offers("claude", vec![also])]),
    ];
    let all = fleet(devices.into_iter().chain(sandboxes()).collect());
    let [account] = &usage_view(&all, MAC, NOW).accounts[..] else {
        panic!("they are one account");
    };
    assert_eq!((&*account.email, account.tokens_7d), ("a@b.c", 730));
    assert_eq!(account.limits[0].left_percent, 80);
    // What was used there is on its page.
    let answers = HashMap::from([(MAC.to_vec(), holds(b"one", 0, 700))]);
    let view = activity_view(&all, MAC, ActivityRange::Today, &[0, HOUR], &answers);
    assert_eq!(view.of(&account.key).unwrap().used.tokens, 700);

    // Somebody with a phone alone has just the sandboxes' account.
    let mut phone = host(b"phone", true, vec![]);
    phone.host.as_mut().unwrap().platform = wire::Platform::Ios as i32;
    let alone = fleet([phone].into_iter().chain(sandboxes()).collect());
    let [account] = &usage_view(&alone, b"phone", NOW).accounts[..] else {
        panic!("they are one account");
    };
    assert_eq!(
        (&account.on, account.signed_in),
        (&AccountOn::Sandboxes, true)
    );
}

#[test]
fn a_company_says_what_is_left_or_spent_and_nothing_it_does_not_know_now() {
    const DAY: i64 = 24 * HOUR;
    let today = NOW - 6 * HOUR;
    let read = |at_ms| SandboxProviderUsage {
        read_at_ms: at_ms,
        ..Default::default()
    };
    let spent = |at_ms, today, month| SandboxProviderUsage {
        spent_today_micros: today,
        spent_week_micros: Some(4_100_000),
        spent_month_micros: month,
        ..read(at_ms)
    };
    let hours = |hours_left, renews_at_ms| SandboxProviderUsage {
        allowance: Some(SandboxAllowance {
            hours_left,
            hours: 555.56,
            renews_at_ms,
        }),
        ..spent(NOW, Some(0), None)
    };
    let said = |usage: &SandboxProviderUsage| match charged(usage, today, NOW) {
        Charged::Nothing => "nothing".to_owned(),
        Charged::Spent { today, week, month } => {
            let each = [today, week, month].map(|it| it.unwrap_or("-".into()));
            each.join(" ")
        }
        Charged::Hours(left) => {
            let standing = left.window.standing;
            format!("{} {standing:?} {}", left.left, left.of)
        }
    };
    let of = "Of the 555 hours in your plan";
    for (what, usage, says) in [
        (
            "never read",
            SandboxProviderUsage::default(),
            "nothing".to_owned(),
        ),
        ("it said nothing", read(NOW), "nothing".to_owned()),
        (
            "spent",
            spent(NOW, Some(600_000), Some(9_720_000)),
            "$0.60 $4.10 $9.72".to_owned(),
        ),
        (
            "no month is kept",
            spent(NOW, Some(0), None),
            "$0.00 $4.10 -".to_owned(),
        ),
        (
            "next to nothing",
            spent(NOW, Some(3), None),
            "<$0.01 $4.10 -".to_owned(),
        ),
        (
            "read yesterday",
            spent(today - 1, Some(1), None),
            "nothing".to_owned(),
        ),
        (
            "read long ago",
            spent(NOW - 2 * HOUR, Some(1), None),
            "nothing".to_owned(),
        ),
        // Hours come before what they are worth.
        (
            "left",
            hours(212.4, NOW + 5 * DAY),
            format!("212 h left Fine {of}"),
        ),
        // A tenth of them, and three days: they last.
        (
            "few left",
            hours(55.0, NOW + 2 * DAY),
            format!("55 h left Fine {of}"),
        ),
        (
            "gone too soon",
            hours(55.0, NOW + 15 * DAY),
            format!("55 h left NearlyOut {of}"),
        ),
        (
            "none left",
            hours(0.0, NOW + 5 * DAY),
            format!("Used up NearlyOut {of}"),
        ),
        ("renewed since", hours(3.0, NOW - 1), "nothing".to_owned()),
    ] {
        assert_eq!(said(&usage), says, "{what}");
    }
}
