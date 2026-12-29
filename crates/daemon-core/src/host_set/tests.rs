//! What the device list says of hosts nobody paired, and when a paired one
//! was last seen.

use store::Sqlite;
use wire::link_message::Body;

use super::*;
use crate::io::Input;
use crate::payload::ClientRequest;
use crate::trust::TrustStore;
use crate::{LinkId, StartOptions, StepBudget};

const DESK: HostId = HostId([1; 16]);
const RELAY: HostId = HostId([9; 16]);

fn daemon(trusted: &[HostId]) -> Daemon {
    let mut daemon = Daemon::new(
        Sqlite::open_in_memory([7; 16]).expect("a store opens"),
        StartOptions {
            budget: StepBudget::UNLIMITED,
            ..StartOptions::default()
        },
    );
    daemon.trust_for_test(TrustStore::of_hosts(trusted.iter().copied()));
    step(&mut daemon, Input::Started);
    daemon
}

fn step(daemon: &mut Daemon, input: Input) -> Vec<Output> {
    let mut out = Vec::new();
    daemon.step(input, &mut out);
    assert!(
        !out.iter()
            .any(|output| matches!(output, Output::Dump { .. })),
        "no step breaks an invariant: {out:?}"
    );
    out
}

/// Discovery finds exactly the hosts numbered in `nearby`.
fn finds(daemon: &mut Daemon, nearby: &[u8]) {
    let found = nearby
        .iter()
        .map(|n| Candidate {
            host: HostId([*n; 16]),
            name: format!("host {n}"),
            addrs: vec![format!("192.168.1.{n}:4000")],
            platform: wire::Platform::Macos,
        })
        .collect();
    step(daemon, Input::Candidates { found });
}

/// The relay's link comes up, and it reaches `hosts`, which are on this
/// machine's account.
fn relay_reaches(daemon: &mut Daemon, hosts: &[HostId]) {
    link(daemon, 1, RELAY, CarrierKind::Relay);
    let host = |id: &HostId| wire::Host {
        host_id: id.0.to_vec(),
        ..Default::default()
    };
    step(
        daemon,
        Input::LinkControl {
            link: LinkId(1),
            frame: wire::LinkMessage {
                body: Some(Body::Hello(wire::Hello {
                    host: Some(wire::Host {
                        capabilities: Some(wire::HostCapabilities {
                            cloud_relay: true,
                            ..wire::HostCapabilities::default()
                        }),
                        ..host(&RELAY)
                    }),
                    neighbors: hosts.iter().map(host).collect(),
                    ..Default::default()
                })),
            },
        },
    );
}

fn link(daemon: &mut Daemon, link: u64, peer: HostId, kind: CarrierKind) {
    step(
        daemon,
        Input::LinkUp {
            link: LinkId(link),
            peer,
            kind,
            lan: false,
            resumed: None,
        },
    );
}

fn call(daemon: &mut Daemon, request: ClientRequest) {
    let out = step(
        daemon,
        Input::ClientCall {
            call: CallId(1),
            request,
        },
    );
    assert!(
        out.iter().any(|output| matches!(
            output,
            Output::EndCall {
                status: Status::Ok,
                ..
            }
        )),
        "{out:?}"
    );
}

fn ignore(daemon: &mut Daemon, n: u8, ignored: bool) {
    let host = HostId([n; 16]);
    call(daemon, ClientRequest::SetIgnored { host, ignored });
}

fn fresh(daemon: &Daemon) -> Vec<u8> {
    daemon
        .host_set()
        .iter()
        .filter(|entry| entry.fresh)
        .map(|entry| entry.host_id()[0])
        .collect()
}

fn entry(daemon: &Daemon, n: u8) -> Option<&HostEntry> {
    daemon
        .host_set()
        .iter()
        .find(|entry| entry.host_id() == [n; 16])
}

fn ignored(daemon: &Daemon, n: u8) -> bool {
    entry(daemon, n)
        .and_then(HostEntry::candidate)
        .is_some_and(|candidate| candidate.ignored)
}

fn last_seen(daemon: &Daemon) -> Option<i64> {
    entry(daemon, 1).unwrap().trusted().unwrap().last_seen_ms
}

#[test]
fn a_device_is_new_once_until_the_list_is_looked_at() {
    let mut daemon = daemon(&[]);
    finds(&mut daemon, &[2, 3]);
    assert_eq!(fresh(&daemon), [2, 3]);

    call(&mut daemon, ClientRequest::DevicesSeen);
    assert!(fresh(&daemon).is_empty());
    // Gone and found again, it is still no news.
    finds(&mut daemon, &[]);
    finds(&mut daemon, &[2, 3, 4]);
    assert_eq!(fresh(&daemon), [4]);
}

/// In an office the strangers' machines are no news, and looking keeps
/// nothing of them; the person's own machines still are.
#[test]
fn with_many_devices_nearby_only_those_on_the_account_are_new() {
    let mut daemon = daemon(&[]);
    relay_reaches(&mut daemon, &[HostId([2; 16])]);
    finds(&mut daemon, &[2, 3, 4, 5]);
    assert_eq!(fresh(&daemon), [2]);

    call(&mut daemon, ClientRequest::DevicesSeen);
    assert!(fresh(&daemon).is_empty());
    finds(&mut daemon, &[3]);
    assert_eq!(fresh(&daemon), [3], "a stranger's was never looked at");
}

#[test]
fn an_ignored_device_is_listed_apart_whether_or_not_it_is_around() {
    let mut daemon = daemon(&[]);
    finds(&mut daemon, &[2]);
    ignore(&mut daemon, 2, true);
    assert!(ignored(&daemon, 2));
    assert!(fresh(&daemon).is_empty());

    finds(&mut daemon, &[]);
    let gone = entry(&daemon, 2).expect("still listed");
    assert_eq!(gone.name(), "host 2");
    assert_eq!(gone.platform(), wire::Platform::Macos);
    assert!(ignored(&daemon, 2));

    // Restored, one that is not around has nothing to offer, and one that
    // comes back is no news: the person has just acted on it.
    ignore(&mut daemon, 2, false);
    assert_eq!(entry(&daemon, 2), None);
    finds(&mut daemon, &[2]);
    assert!(!ignored(&daemon, 2));
    assert!(fresh(&daemon).is_empty());
}

/// A sandbox started on another device can reach this one's relay before
/// the two devices have met: it is no computer to pair with meanwhile.
#[test]
fn a_sandbox_is_never_offered_for_pairing() {
    let mut daemon = daemon(&[]);
    relay_reaches(&mut daemon, &[HostId([2; 16])]);
    step(
        &mut daemon,
        Input::LinkControl {
            link: LinkId(1),
            frame: wire::LinkMessage {
                body: Some(Body::NeighborUp(wire::NeighborUp {
                    host: Some(wire::Host {
                        host_id: vec![3; 16],
                        capabilities: Some(wire::HostCapabilities {
                            sandbox: true,
                            ..wire::HostCapabilities::default()
                        }),
                        ..Default::default()
                    }),
                })),
            },
        },
    );
    assert!(entry(&daemon, 2).is_some());
    assert_eq!(entry(&daemon, 3), None);
}

#[test]
fn another_profile_of_this_machine_is_not_a_device_to_pair_with() {
    let mut daemon = daemon(&[]);
    finds(&mut daemon, &[2, 3]);
    step(
        &mut daemon,
        Input::OwnProfiles {
            hosts: vec![HostId([2; 16])],
        },
    );
    assert_eq!(entry(&daemon, 2), None);
    assert!(entry(&daemon, 3).is_some());
}

/// A device only the relay reaches needs Pro once the relay has said the
/// account does not pay, and not before.
#[test]
fn a_device_only_the_relay_reaches_needs_pro_on_the_free_plan() {
    let mut daemon = daemon(&[]);
    relay_reaches(&mut daemon, &[HostId([2; 16]), HostId([3; 16])]);
    finds(&mut daemon, &[3]);
    let needs_pro = |daemon: &Daemon, n| {
        let entry = entry(daemon, n).unwrap();
        entry.candidate().unwrap().needs_pro
    };
    assert!(!needs_pro(&daemon, 2));
    step(&mut daemon, Input::Plan { pays: false });
    assert!(needs_pro(&daemon, 2));
    assert!(
        !needs_pro(&daemon, 3),
        "this network reaches it on any plan"
    );
    step(&mut daemon, Input::Plan { pays: true });
    assert!(!needs_pro(&daemon, 2));
}

/// A paired device was last seen when its last link went down, and while
/// nobody has connected to it since it was paired it was never seen.
#[test]
fn a_paired_device_was_last_seen_when_its_link_went_down() {
    let mut daemon = daemon(&[]);
    step(
        &mut daemon,
        Input::Tick {
            now_ms: 1_000,
            link_ms: 1_000,
        },
    );
    step(
        &mut daemon,
        Input::ChangeTrust(TrustChange::Pair {
            host: Uuid::from_bytes(DESK.0),
            pubkey: vec![1; core_ring::trust::PUBKEY_LEN],
            name: "desk".into(),
            platform: wire::Platform::Unspecified,
            reachability: None,
            introduced_by: None,
        }),
    );
    let paired = entry(&daemon, 1).unwrap().trusted().unwrap().paired_at_ms;
    assert_eq!((paired, last_seen(&daemon)), (1_000, None));

    step(
        &mut daemon,
        Input::Tick {
            now_ms: 2_000,
            link_ms: 2_000,
        },
    );
    link(&mut daemon, 1, DESK, CarrierKind::Direct);
    assert_eq!(last_seen(&daemon), Some(2_000));

    step(
        &mut daemon,
        Input::Tick {
            now_ms: 9_000,
            link_ms: 9_000,
        },
    );
    step(
        &mut daemon,
        Input::LinkDown {
            link: LinkId(1),
            reason: wire::LinkCloseReason::UserShutdown,
        },
    );
    assert_eq!(last_seen(&daemon), Some(9_000));
}

#[test]
fn a_device_off_the_account_and_any_server_is_asked_about_once() {
    use wire::Platform::{Ios, Linux, Macos};
    for (said, on_account, platform, expected) in [
        (None, true, Ios, Some(true)),
        (None, true, Macos, Some(true)),
        (None, true, Linux, None),
        (None, false, Macos, None),
        (Some(true), false, Linux, Some(true)),
        (Some(false), true, Macos, Some(false)),
    ] {
        assert_eq!(super::is_yours(said, on_account, platform), expected);
    }
}
