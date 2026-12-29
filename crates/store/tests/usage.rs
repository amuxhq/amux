//! What agents used: each journal frame counted once, kept past the agent
//! and forgotten after its ninety days.

use store::usage::{KEPT_MS, STRETCH_MS};
use store::{AgentKey, AgentRow, CommitClock, Sqlite};
use wire::{
    ActivityAccount, ActivityAgent, ActivityRow, FollowActivityResponse, LimitWindow, Limits,
    ProviderAccount, Spent, Step, UsageReport,
};

const OWN: &[u8] = b"own-host";
const CLOCK: CommitClock = CommitClock {
    now_ms: 0,
    notify_delay_ms: 0,
};
const DAY: i64 = 24 * 3_600_000;
/// A time on a stretch's edge, long after the epoch.
const T: i64 = 2_000 * DAY;

fn account(email: &str) -> ProviderAccount {
    ProviderAccount {
        email: email.into(),
        ..Default::default()
    }
}

fn window(used: f64, at_ms: i64) -> Limits {
    Limits {
        windows: vec![LimitWindow {
            minutes: 300,
            used_percent: used,
            observed_at_ms: at_ms,
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// A step that used `input` tokens of `model` at `at_ms`.
fn used(at_ms: i64, account: Option<ProviderAccount>, model: &str, input: u64) -> Step {
    Step {
        usage: Some(UsageReport {
            at_ms,
            account,
            spent: vec![Spent {
                model: model.into(),
                input_tokens: input,
                cost_micros: (model == "priced").then_some(input * 2),
                ..Default::default()
            }],
            work_ms: 1_000,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn store_with(agents: &[&[u8]]) -> (Sqlite, Vec<AgentKey>) {
    let mut store = Sqlite::open_in_memory(OWN).unwrap();
    let keys: Vec<_> = agents
        .iter()
        .map(|agent| AgentKey::new(OWN, agent.to_vec()))
        .collect();
    for key in &keys {
        let mut row = AgentRow::new(key.clone(), wire::Kind::Claude, "/code/amux");
        row.name = String::from_utf8(key.agent.clone()).unwrap();
        row.provider = "claude".into();
        store.put_agent(&row).unwrap();
    }
    (store, keys)
}

#[test]
fn a_frame_counts_once_with_its_cursor() {
    let (mut store, keys) = store_with(&[b"one"]);
    let frames = [
        (10, used(T, Some(account("a@b.c")), "priced", 5)),
        (20, used(T + 1, Some(account("A@b.c ")), "priced", 7)),
    ];
    let committed = store.commit(&keys[0], &frames, CLOCK).unwrap();
    assert!(committed.usage);
    // What the daemon reads again after it stopped starts at the cursor.
    assert_eq!(store.cursor(&keys[0]).unwrap(), 20);
    let (rows, agents) = store.activity(&[T, T + STRETCH_MS]).unwrap();
    let said: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row.model.as_str(),
                row.input_tokens,
                row.work_ms,
                row.cost_micros,
            )
        })
        .collect();
    assert_eq!(said, [("", 0, 2_000, None), ("priced", 12, 0, Some(24))]);
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].name, "one");
    assert_eq!(agents[0].repository, "/code/amux");
}

#[test]
fn activity_is_added_up_between_the_edges_asked_for() {
    let (mut store, keys) = store_with(&[b"one", b"two"]);
    let key = |email: &str| Some(account(email));
    let commit = |store: &mut Sqlite, at: usize, offset, step| {
        store.commit(&keys[at], &[(offset, step)], CLOCK).unwrap();
    };
    commit(&mut store, 0, 1, used(T - 1, key("a"), "m", 1));
    commit(&mut store, 0, 2, used(T, key("a"), "m", 10));
    commit(&mut store, 1, 1, used(T + DAY - 1, key("a"), "m", 100));
    commit(&mut store, 1, 2, used(T + DAY, key("b"), "m", 1_000));
    commit(&mut store, 1, 3, used(T + 2 * DAY, key("b"), "m", 10_000));
    let (rows, _) = store.activity(&[T, T + DAY, T + 2 * DAY]).unwrap();
    let tokens: Vec<_> = rows
        .iter()
        .filter(|row| !row.model.is_empty())
        .map(|row| (row.stretch, row.agent.as_slice(), row.input_tokens))
        .collect();
    assert_eq!(
        tokens,
        [(0, &b"one"[..], 10), (0, b"two", 100), (1, b"two", 1_000)]
    );
    // A provider that prices nothing leaves the cost unsaid.
    assert!(
        rows.iter()
            .all(|row| row.model.is_empty() || row.cost_micros.is_none())
    );
    let since = store.tokens_since(T, false).unwrap();
    assert_eq!(since[&account("a").key("claude", OWN)], 110);
    assert_eq!(since[&account("b").key("claude", OWN)], 11_000);
}

#[test]
fn a_deleted_agents_activity_stays_under_its_name() {
    let (mut store, keys) = store_with(&[b"one"]);
    store
        .commit(&keys[0], &[(1, used(T, None, "m", 1))], CLOCK)
        .unwrap();
    store.delete_agent(&keys[0]).unwrap();
    let (rows, agents) = store.activity(&[T, T + STRETCH_MS]).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!((agents[0].name.as_str(), agents[0].deleted), ("one", true));
}

#[test]
fn activity_is_forgotten_after_ninety_days() {
    let (mut store, keys) = store_with(&[b"one", b"two"]);
    store
        .commit(
            &keys[0],
            &[(1, used(T, Some(account("old")), "m", 1))],
            CLOCK,
        )
        .unwrap();
    store
        .commit(
            &keys[1],
            &[(1, used(T + DAY, Some(account("new")), "m", 1))],
            CLOCK,
        )
        .unwrap();
    let emails = |store: &Sqlite| -> Vec<String> {
        let accounts = store.accounts().unwrap();
        let mut emails: Vec<_> = accounts
            .into_iter()
            .map(|held| held.account.email)
            .collect();
        emails.sort();
        emails
    };
    store.forget_old_activity(T + KEPT_MS).unwrap();
    assert_eq!(emails(&store), ["new", "old"]);
    store.forget_old_activity(T + KEPT_MS + STRETCH_MS).unwrap();
    assert_eq!(emails(&store), ["new"]);
    let (_, agents) = store.activity(&[T - DAY, T + 2 * DAY]).unwrap();
    assert_eq!(agents.len(), 1);
    // An account the provider is signed in to stays, used or not.
    store
        .signed_in_to("claude", Some(&account("new")), None)
        .unwrap();
    store.forget_old_activity(T + 2 * KEPT_MS).unwrap();
    assert_eq!(emails(&store), ["new"]);
}

#[test]
fn an_unnamed_account_is_the_one_the_provider_is_signed_in_to() {
    let (mut store, keys) = store_with(&[b"one"]);
    store
        .signed_in_to("claude", Some(&account("a")), Some(&window(10.0, T)))
        .unwrap();
    let mut step = used(T, None, "m", 1);
    step.usage.as_mut().unwrap().limits = Some(window(20.0, T + 1));
    store.commit(&keys[0], &[(1, step)], CLOCK).unwrap();
    let held = store.accounts().unwrap();
    assert_eq!(held.len(), 1);
    assert!(held[0].current);
    assert_eq!(
        held[0].limits.as_ref().unwrap().windows[0].used_percent,
        20.0
    );
    // Signed in to another: both are held, the new one current.
    store
        .signed_in_to("claude", Some(&account("b")), None)
        .unwrap();
    let current = |store: &Sqlite| -> Vec<(String, bool)> {
        let accounts = store.accounts().unwrap();
        let mut held: Vec<_> = accounts
            .into_iter()
            .map(|held| (held.account.email, held.current))
            .collect();
        held.sort();
        held
    };
    assert_eq!(
        current(&store),
        [("a".to_owned(), false), ("b".to_owned(), true)]
    );
    store.signed_in_to("claude", None, None).unwrap();
    assert!(current(&store).iter().all(|(_, current)| !current));
}

#[test]
fn what_was_used_before_the_account_was_known_is_on_it_once_it_is() {
    let (mut store, keys) = store_with(&[b"one"]);
    let step = used(T, None, "m", 1);
    store.commit(&keys[0], &[(1, step)], CLOCK).unwrap();
    store
        .signed_in_to("claude", Some(&account("a")), None)
        .unwrap();
    let on = |store: &Sqlite| -> Vec<Vec<u8>> {
        let (rows, _) = store.activity(&[T, T + STRETCH_MS]).unwrap();
        rows.into_iter().map(|row| row.account).collect()
    };
    let a = account("a").key("claude", OWN);
    assert_eq!(on(&store), [a.clone(), a.clone()]);
    // Signing in to another account takes nothing with it.
    store
        .signed_in_to("claude", Some(&account("b")), None)
        .unwrap();
    assert_eq!(on(&store), [a.clone(), a]);
}

#[test]
fn an_account_is_held_once_when_it_is_learned_after_its_first_use() {
    let (mut store, keys) = store_with(&[b"one"]);
    let paid = ProviderAccount {
        plan: "API key".into(),
        ..Default::default()
    };
    let mut step = used(T, None, "m", 1);
    step.usage.as_mut().unwrap().limits = Some(window(20.0, T));
    store.commit(&keys[0], &[(1, step)], CLOCK).unwrap();
    store.signed_in_to("claude", Some(&paid), None).unwrap();
    let held = store.accounts().unwrap();
    assert_eq!(held.len(), 1);
    assert!(held[0].current);
    assert_eq!(held[0].account, paid);
    let windows = &held[0].limits.as_ref().unwrap().windows;
    assert_eq!(windows[0].used_percent, 20.0);
    // Signed out for a while and in again, all within a quarter of an hour.
    store.signed_in_to("claude", None, None).unwrap();
    let step = used(T, None, "m", 2);
    store.commit(&keys[0], &[(2, step)], CLOCK).unwrap();
    store.signed_in_to("claude", Some(&paid), None).unwrap();
    assert_eq!(store.accounts().unwrap().len(), 1);
    let (rows, _) = store.activity(&[T, T + STRETCH_MS]).unwrap();
    assert!(rows.iter().all(|row| row.account == held[0].key));
    assert_eq!(rows.iter().map(|row| row.input_tokens).sum::<u64>(), 3);
}

#[test]
fn time_worked_says_nothing_of_a_price() {
    let (mut store, keys) = store_with(&[b"one"]);
    let steps = [(1, used(T, None, "m", 1)), (2, used(T, None, "m", 1))];
    store.commit(&keys[0], &steps, CLOCK).unwrap();
    let (rows, _) = store.activity(&[T, T + STRETCH_MS]).unwrap();
    assert!(rows.iter().all(|row| row.cost_micros.is_none()));
    assert_eq!(rows.iter().map(|row| row.work_ms).sum::<u64>(), 2_000);
}

#[test]
fn deleted_agent_keeps_its_title_in_activity() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Sqlite::open(&dir.path().join("store.sqlite"), OWN).unwrap();
    let key = AgentKey::new(OWN, b"titled".to_vec());
    let mut row = AgentRow::new(key.clone(), wire::Kind::Claude, "/repo");
    row.name = "slug-name".into();
    row.title = Some("Fix the login bug".into());
    store.put_agent(&row).unwrap();
    store
        .commit(&key, &[(1, used(T, Some(account("a")), "m", 10))], CLOCK)
        .unwrap();
    store.delete_agent(&key).unwrap();
    let (_, agents) = store.activity(&[T, T + STRETCH_MS]).unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].name, "Fix the login bug");
    assert!(agents[0].deleted);
}

/// A sandbox says again what it used in the quarter of an hour it is in, whole
/// each time. None of it is this host's own, nor another sandbox's, whatever
/// the agents there are called.
#[test]
fn what_a_sandbox_says_stands_in_place_of_what_it_said_of_the_same_time() {
    let (mut store, keys) = store_with(&[b"one"]);
    let own = used(T, Some(account("a@b.c")), "m", 5);
    store.commit(&keys[0], &[(1, own)], CLOCK).unwrap();
    let says = |from_ms, rows: &[(u32, u64)]| FollowActivityResponse {
        from_ms,
        rows: rows
            .iter()
            .map(|(bucket, tokens)| ActivityRow {
                bucket: *bucket,
                account_key: b"there".to_vec(),
                model: "m".into(),
                input_tokens: *tokens,
                ..Default::default()
            })
            .collect(),
        agents: vec![ActivityAgent {
            agent_id: b"one".to_vec(),
            provider: "claude".into(),
            name: "theirs".into(),
            ..Default::default()
        }],
        accounts: vec![ActivityAccount {
            key: b"there".to_vec(),
            provider: "claude".into(),
            account: Some(account("a@b.c")),
        }],
    };
    assert_eq!(store.heard_of_sandbox(b"box").unwrap(), None);
    let mut keep = |of: &[u8], said| store.keep_sandbox_activity(of, &said).unwrap();
    keep(b"box", says(T, &[(0, 10), (1, 20)]));
    keep(b"other", says(T, &[(0, 7)]));
    keep(b"box", says(T + STRETCH_MS, &[(0, 30), (1, 40)]));
    let newest = store.heard_of_sandbox(b"box").unwrap();
    assert_eq!(newest, Some(T + 2 * STRETCH_MS));

    let (rows, agents) = store.activity(&[T, T + DAY]).unwrap();
    let mut tokens: Vec<_> = rows.iter().map(|row| row.input_tokens).collect();
    tokens.sort_unstable();
    assert_eq!(tokens, [0, 5, 7, 80]);
    let who: Vec<_> = agents
        .iter()
        .map(|by| (by.sandbox.as_deref(), &*by.name, by.deleted))
        .collect();
    assert_eq!(
        who,
        [
            (None, "one", false),
            (Some(&b"box"[..]), "theirs", true),
            (Some(&b"other"[..]), "theirs", true),
        ]
    );
    // One account, whoever is signed in to it.
    let key = account("a@b.c").key("claude", OWN);
    let since = |in_sandboxes| store.tokens_since(T, in_sandboxes).unwrap()[&key];
    assert_eq!((since(false), since(true)), (5, 87));
}
