use std::collections::BTreeSet;

use store::Sqlite;
use wire::inventory_event;

use super::*;
use crate::payload::{CarrierKind, ClientRequest, JobResult, PeerFailure, Status};
use crate::trust::{PUBKEY_LEN, TrustEntry, TrustStore};
use crate::{Input, Job, LinkId, StartOptions, StepBudget};

const LAPTOP: u8 = 1;
const STUDIO: u8 = 2;
const PHONE: u8 = 3;
const WINVM: u8 = 4;
const TABLET: u8 = 5;

fn platform(host: u8) -> wire::Platform {
    match host {
        PHONE | TABLET => wire::Platform::Ios,
        WINVM => wire::Platform::Windows,
        _ => wire::Platform::Macos,
    }
}

fn id(host: u8) -> HostId {
    HostId([host; 16])
}

fn identity(host: u8) -> PairingIdentity {
    PairingIdentity {
        host_id: vec![host; 16],
        pubkey: vec![host; PUBKEY_LEN],
        name: format!("host {host}"),
        platform: platform(host) as i32,
    }
}

struct Host {
    daemon: Daemon,
    out: Vec<Output>,
    links: u64,
}

impl Host {
    /// A host paired with each of `trusts`.
    fn new(host: u8, trusts: &[u8]) -> Host {
        let mut paired = TrustStore::default();
        for other in trusts {
            let mut entry =
                TrustEntry::paired(vec![*other; PUBKEY_LEN], format!("host {other}"), None);
            entry.platform = platform(*other);
            paired.insert_for_test(Uuid::from_bytes([*other; 16]), entry);
        }
        let mut daemon = Daemon::new(
            Sqlite::open_in_memory(vec![host; 16]).expect("a store opens"),
            StartOptions {
                generation: 1,
                budget: StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        );
        daemon.trust_for_test(paired);
        let mut host = Host {
            daemon,
            out: Vec::new(),
            links: 0,
        };
        host.step(Input::Started);
        let own = identity(host.id());
        host.step(Input::OwnHost(Box::new(wire::HostEntry {
            host: Some(wire::Host {
                host_id: own.host_id,
                name: own.name,
                platform: own.platform,
                ..wire::Host::default()
            }),
            ..wire::HostEntry::default()
        })));
        host
    }

    fn id(&self) -> u8 {
        self.daemon.store.own_host()[0]
    }

    fn step(&mut self, input: Input) {
        let mut out = Vec::new();
        self.daemon.step(input, &mut out);
        assert!(
            !out.iter()
                .any(|output| matches!(output, Output::Dump { .. })),
            "no step breaks an invariant: {out:?}"
        );
        let checkpoint = out.iter().find_map(|output| match output {
            Output::Job {
                id,
                op: Job::CheckpointWal,
            } => Some(*id),
            _ => None,
        });
        self.out.extend(out);
        // Unpairing moves the store's log into its file, and what comes
        // meanwhile waits.
        if let Some(job) = checkpoint {
            self.step(Input::JobDone {
                job,
                result: JobResult::Done,
            });
            self.step(Input::Checkpointed);
        }
    }

    /// This host paired `new`, and its person said to bring `others` along.
    fn introduces(&mut self, new: u8, others: &[u8]) {
        self.pairs(new);
        let others: Vec<HostId> = others.iter().copied().map(id).collect();
        self.daemon.introduce(id(new), &others);
    }

    fn pairs(&mut self, new: u8) {
        let identity = identity(new);
        self.step(Input::ChangeTrust(TrustChange::Pair {
            host: Uuid::from_bytes([new; 16]),
            platform: identity.platform(),
            pubkey: identity.pubkey,
            name: identity.name,
            reachability: None,
            introduced_by: None,
        }));
    }

    fn unpairs(&mut self, host: u8, others_too: bool) {
        self.step(Input::ChangeTrust(TrustChange::Remove {
            host: Uuid::from_bytes([host; 16]),
            others_too,
        }));
    }

    fn trusts(&self) -> BTreeSet<u8> {
        self.daemon
            .trust()
            .entries()
            .map(|(host, _)| host.as_bytes()[0])
            .collect()
    }

    /// What this host still has to tell: who, about whom, and whether to
    /// forget it.
    fn owes(&self) -> Vec<(u8, u8, bool)> {
        self.daemon
            .introductions()
            .into_iter()
            .map(|row| (row.told.0[0], row.about.0[0], row.forget))
            .collect()
    }

    /// The next call it makes of `host`, taken off what it has said.
    fn call_of(&mut self, host: u8) -> Option<(CallId, PeerRequest)> {
        let at = self.out.iter().position(
            |output| matches!(output, Output::Call { host: called, .. } if *called == id(host)),
        )?;
        match self.out.remove(at) {
            Output::Call { call, request, .. } => Some((call, request)),
            _ => unreachable!(),
        }
    }

    /// A link to `host` comes up, and its inventory is read to the end.
    fn links(&mut self, host: u8) {
        self.links += 1;
        self.step(Input::LinkUp {
            link: LinkId(self.links),
            peer: id(host),
            kind: CarrierKind::Direct,
            lan: false,
            resumed: None,
        });
        self.step(Input::Timer {
            id: TimerId::Follow(id(host)),
        });
        let called = self.call_of(host);
        let Some((call, PeerRequest::FollowAgents)) = called else {
            panic!("it follows the host it linked: {called:?}");
        };
        self.step(Input::PeerAnswer {
            call,
            answer: Answer::Inventory(wire::InventoryEvent {
                of: Some(inventory_event::Of::CaughtUp(wire::CaughtUp::default())),
            }),
        });
    }

    /// The link drops, and with it every call still out.
    fn unlinks(&mut self) {
        self.step(Input::LinkDown {
            link: LinkId(self.links),
            reason: wire::LinkCloseReason::UserShutdown,
        });
        let out: Vec<CallId> = self.daemon.pending.peers.waiting.keys().copied().collect();
        for call in out {
            self.step(Input::PeerAnswer {
                call,
                answer: Answer::Failed(PeerFailure::Uncertain),
            });
        }
        self.out.clear();
    }

    /// What `from` was answered, calling this host.
    fn answers(&mut self, from: u8, request: PeerRequest) -> Answer {
        const CALL: CallId = CallId(7);
        let introduced = match request.read() {
            Ok(read) => read,
            Err(crate::payload::PeerWrite::Unpair {
                host,
                unpaired_at_ms,
            }) => {
                self.step(Input::ChangeTrust(TrustChange::Forget {
                    host: Uuid::from_bytes(host.0),
                    by: id(from),
                    unpaired_at_ms,
                }));
                return Answer::Reply(Box::new(PeerReply::Done));
            }
            other => panic!("only introductions are carried here: {other:?}"),
        };
        self.out.clear();
        self.step(Input::PeerCall {
            from: id(from),
            call: CALL,
            request: introduced,
        });
        self.out
            .iter()
            .find_map(|output| match output {
                Output::Answer {
                    call: CALL,
                    response: Response::Introduced(answer),
                } => Some(Answer::Reply(Box::new(PeerReply::Introduced(
                    answer.outcome(),
                )))),
                _ => None,
            })
            .unwrap_or_else(|| panic!("an introduction is answered: {:?}", self.out))
    }

    /// Links to `other` and tells it everything there is, until there is no
    /// more.
    fn meets(&mut self, other: &mut Host) {
        self.links(other.id());
        while let Some((call, request)) = self.call_of(other.id()) {
            let answer = other.answers(self.id(), request);
            self.step(Input::PeerAnswer { call, answer });
        }
        self.unlinks();
    }
}

fn hosts() -> [Host; 3] {
    [
        Host::new(LAPTOP, &[WINVM]),
        Host::new(STUDIO, &[LAPTOP]),
        Host::new(WINVM, &[LAPTOP]),
    ]
}

/// Each of the two is told when it is next reached, in either order, and
/// says who introduced the other.
#[test]
fn the_others_pair_with_a_new_device_whichever_is_on_first() {
    for studio_first in [true, false] {
        let [mut laptop, mut studio, mut winvm] = hosts();
        laptop.introduces(STUDIO, &[WINVM]);
        let mut order = [&mut studio, &mut winvm];
        if !studio_first {
            order.reverse();
        }
        for host in order {
            assert!(!laptop.owes().is_empty());
            laptop.meets(host);
        }
        assert_eq!(studio.trusts(), BTreeSet::from([LAPTOP, WINVM]));
        assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP, STUDIO]));
        assert_eq!(laptop.owes(), [], "nothing is left to tell");
        let listed = winvm
            .daemon
            .host_set()
            .iter()
            .find(|entry| entry.host_id() == [STUDIO; 16])
            .cloned()
            .expect("the new device is listed");
        assert_eq!(listed.trusted().unwrap().introduced_by, "host 1");
        assert!(listed.fresh, "it is news to the person at winvm");
    }
}

/// A host that is off is told when it comes back, and one whose answer was
/// lost is told again.
#[test]
fn a_host_is_told_until_it_answers() {
    let [mut laptop, mut studio, mut winvm] = hosts();
    laptop.introduces(STUDIO, &[WINVM]);
    laptop.meets(&mut studio);
    laptop.links(WINVM);
    let (call, request) = laptop.call_of(WINVM).expect("winvm is told");
    winvm.answers(LAPTOP, request);
    laptop.step(Input::PeerAnswer {
        call,
        answer: Answer::Failed(PeerFailure::Uncertain),
    });
    assert_eq!(laptop.call_of(WINVM), None, "not at once");
    laptop.step(Input::Timer {
        id: TimerId::Deliveries,
    });
    let (call, request) = laptop.call_of(WINVM).expect("winvm is told again");
    let answer = winvm.answers(LAPTOP, request);
    assert_eq!(
        answer,
        Answer::Reply(Box::new(PeerReply::Introduced(Outcome::Stored)))
    );
    laptop.step(Input::PeerAnswer { call, answer });
    assert_eq!(laptop.owes(), []);
    assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP, STUDIO]));
}

/// If either ignored the other, neither is left with the other's key,
/// whichever was told first.
#[test]
fn a_refusal_leaves_neither_paired() {
    for (studio_first, studio_refuses) in
        [(true, true), (true, false), (false, true), (false, false)]
    {
        let [mut laptop, mut studio, mut winvm] = hosts();
        let (refuses, other) = match studio_refuses {
            true => (&mut studio, WINVM),
            false => (&mut winvm, STUDIO),
        };
        refuses
            .daemon
            .know(id(other), format!("host {other}"), platform(other), true)
            .unwrap();
        laptop.introduces(STUDIO, &[WINVM]);
        for _ in 0..2 {
            for first in [studio_first, !studio_first] {
                laptop.meets(match first {
                    true => &mut studio,
                    false => &mut winvm,
                });
            }
        }
        assert_eq!(studio.trusts(), BTreeSet::from([LAPTOP]));
        assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP]));
        assert_eq!(laptop.owes(), []);
    }
}

/// Two that were paired some other way stay paired when one refuses, and an
/// introduction of them changes nothing.
#[test]
fn a_pairing_made_some_other_way_is_left_alone() {
    let mut laptop = Host::new(LAPTOP, &[WINVM]);
    let mut studio = Host::new(STUDIO, &[LAPTOP]);
    let mut winvm = Host::new(WINVM, &[LAPTOP, STUDIO]);
    studio
        .daemon
        .know(id(WINVM), "host 4".into(), platform(WINVM), true)
        .unwrap();
    laptop.introduces(STUDIO, &[WINVM]);
    laptop.meets(&mut winvm);
    laptop.meets(&mut studio);
    laptop.meets(&mut winvm);
    assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP, STUDIO]));
    assert_eq!(studio.trusts(), BTreeSet::from([LAPTOP]));
    assert_eq!(laptop.owes(), []);

    let mut studio = Host::new(STUDIO, &[LAPTOP, WINVM]);
    laptop.introduces(STUDIO, &[WINVM]);
    laptop.meets(&mut winvm);
    laptop.meets(&mut studio);
    assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP, STUDIO]));
    assert_eq!(studio.trusts(), BTreeSet::from([LAPTOP, WINVM]));
    assert_eq!(laptop.owes(), []);
}

/// Unpairing one of the two here, with only one of them told, has the other
/// forget what it stored, even when its answer was still on the way.
#[test]
fn unpairing_one_before_both_were_told_undoes_the_half_that_was() {
    for answer_lands_first in [true, false] {
        let [mut laptop, _, mut winvm] = hosts();
        laptop.introduces(STUDIO, &[WINVM]);
        laptop.links(WINVM);
        let (call, request) = laptop.call_of(WINVM).expect("winvm is told");
        let answer = winvm.answers(LAPTOP, request);
        assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP, STUDIO]));
        if !answer_lands_first {
            laptop.unpairs(STUDIO, false);
        }
        laptop.step(Input::PeerAnswer { call, answer });
        if answer_lands_first {
            laptop.unpairs(STUDIO, false);
        }
        laptop.unlinks();
        laptop.meets(&mut winvm);
        assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP]));
        assert_eq!(laptop.owes(), []);
    }
}

/// A lost phone is dropped by each of the others as it comes on; found and
/// paired again before that, the newer word is the one that counts.
#[test]
fn the_others_forget_a_device_and_pair_with_it_again() {
    let mut laptop = Host::new(LAPTOP, &[PHONE, WINVM, TABLET]);
    let mut winvm = Host::new(WINVM, &[LAPTOP, PHONE]);
    laptop.unpairs(PHONE, true);
    assert_eq!(
        laptop.owes(),
        [(WINVM, PHONE, true)],
        "a tablet never had the phone"
    );
    laptop.meets(&mut winvm);
    assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP]));
    assert_eq!(laptop.owes(), []);

    let mut phone = Host::new(PHONE, &[LAPTOP]);
    laptop.introduces(PHONE, &[WINVM]);
    laptop.unpairs(PHONE, true);
    laptop.introduces(PHONE, &[WINVM]);
    laptop.meets(&mut winvm);
    laptop.meets(&mut phone);
    assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP, PHONE]));
    assert_eq!(phone.trusts(), BTreeSet::from([LAPTOP, WINVM]));
    assert_eq!(laptop.owes(), []);
}

/// Word that a device was unpaired arrives late: the person has paired it
/// there again since, by hand, and that pairing is theirs to keep.
#[test]
fn a_pairing_newer_than_the_unpairing_stays() {
    let mut laptop = Host::new(LAPTOP, &[PHONE, WINVM]);
    let mut winvm = Host::new(WINVM, &[LAPTOP, PHONE]);
    laptop.step(Input::Tick {
        now_ms: 1_000,
        link_ms: 1_000,
    });
    laptop.unpairs(PHONE, true);
    winvm.step(Input::Tick {
        now_ms: 2_000,
        link_ms: 2_000,
    });
    winvm.unpairs(PHONE, false);
    winvm.pairs(PHONE);
    laptop.meets(&mut winvm);
    assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP, PHONE]));
    assert_eq!(laptop.owes(), []);
}

/// A device introduced here and then paired by hand is the person's own
/// pairing: the introduction coming to nothing doesn't undo it.
#[test]
fn pairing_by_hand_takes_a_device_off_its_introducer() {
    let mut laptop = Host::new(LAPTOP, &[WINVM]);
    let mut winvm = Host::new(WINVM, &[LAPTOP]);
    laptop.introduces(PHONE, &[WINVM]);
    laptop.meets(&mut winvm);
    winvm.pairs(PHONE);
    laptop.unpairs(PHONE, false);
    laptop.meets(&mut winvm);
    assert_eq!(winvm.trusts(), BTreeSet::from([LAPTOP, PHONE]));
    assert_eq!(laptop.owes(), []);
}

/// What a host is told for itself: never itself, never a phone for a phone,
/// never a key in place of the one it holds.
#[test]
fn a_host_refuses_what_it_could_not_pair_with() {
    let refused = Answer::Reply(Box::new(PeerReply::Introduced(Outcome::Refused)));
    let mut phone = Host::new(PHONE, &[LAPTOP, STUDIO]);
    for device in [identity(PHONE), identity(TABLET), {
        PairingIdentity {
            pubkey: vec![9; PUBKEY_LEN],
            ..identity(STUDIO)
        }
    }] {
        assert_eq!(
            phone.answers(LAPTOP, PeerRequest::Introduce(device)),
            refused
        );
    }
    let mut studio = Host::new(STUDIO, &[LAPTOP]);
    studio.step(Input::OwnProfiles {
        hosts: vec![id(WINVM)],
    });
    assert_eq!(
        studio.answers(LAPTOP, PeerRequest::Introduce(identity(WINVM))),
        refused,
        "another profile of this machine is this person's already"
    );
}

/// The offer names a device's others by name, no phone for a phone, and
/// starts switched off for a computer that is not on the account of a
/// profile that is signed in.
#[test]
fn the_offer_starts_off_for_a_computer_not_on_the_account() {
    let mut laptop = Host::new(LAPTOP, &[WINVM, PHONE]);
    let offered = |laptop: &Host, peer: u8| {
        let others = laptop.daemon.others(Some(id(peer)), platform(peer));
        laptop.daemon.offered(Some(&identity(peer)), &others)
    };
    let offer = offered(&laptop, STUDIO);
    assert_eq!(offer.names, ["host 3", "host 4"]);
    assert!(offer.on, "there is no account to be on");
    laptop.step(Input::OwnHost(Box::new(wire::HostEntry {
        host: Some(wire::Host {
            account_signed_in: Some(true),
            ..wire::Host::default()
        }),
        ..wire::HostEntry::default()
    })));
    assert!(!offered(&laptop, STUDIO).on);
    let offer = offered(&laptop, TABLET);
    assert_eq!((offer.names, offer.on), (vec!["host 4".to_string()], true));
}

/// Unpairing as a client asks for it.
#[test]
fn a_client_unpairs_everywhere_in_one_call() {
    let mut laptop = Host::new(LAPTOP, &[STUDIO, WINVM]);
    laptop.step(Input::ClientCall {
        call: CallId(1),
        request: ClientRequest::ChangeTrust(TrustChange::Remove {
            host: Uuid::from_bytes([STUDIO; 16]),
            others_too: true,
        }),
    });
    assert!(laptop.out.iter().any(|output| matches!(
        output,
        Output::EndCall {
            status: Status::Ok,
            ..
        }
    )));
    assert_eq!(laptop.owes(), [(WINVM, STUDIO, true)]);
}
