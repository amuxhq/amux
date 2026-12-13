use store::Sqlite;

use super::*;
use crate::payload::ClientRequest;
use crate::{Input, StartOptions, StepBudget};

const LAPTOP: u8 = 1;
const STUDIO: u8 = 2;
const PHONE: u8 = 3;
const FIRST: PairingId = PairingId(1);
const SECOND: PairingId = PairingId(2);
const SECRET: [u8; INVITATION_SECRET_LEN] = [42; INVITATION_SECRET_LEN];

fn identity(host: u8) -> PairingIdentity {
    PairingIdentity {
        host_id: vec![host; 16],
        pubkey: vec![host; PUBKEY_LEN],
        name: format!("host {host}"),
        platform: match host {
            PHONE => wire::Platform::Ios as i32,
            _ => wire::Platform::Macos as i32,
        },
    }
}

/// One host's core, with what it has said since last asked.
struct Host {
    daemon: Daemon,
    out: Vec<Output>,
}

impl Host {
    fn new(host: u8) -> Host {
        let store = Sqlite::open_in_memory(vec![host; 16]).expect("a store opens");
        let daemon = Daemon::new(
            store,
            StartOptions {
                budget: StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        );
        let mut host = Host {
            daemon,
            out: Vec::new(),
        };
        host.at(1_000_000);
        let seed = host.id().wrapping_mul(31);
        host.step(Input::Entropy([seed; 32]));
        host.step(Input::Started);
        host.out.clear();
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
        self.out.extend(out);
    }

    fn at(&mut self, now_ms: u64) {
        self.step(Input::Tick {
            now_ms,
            link_ms: now_ms,
        });
    }

    fn later(&mut self, by_ms: u64) {
        self.at(self.daemon.timers.now_ms + by_ms);
    }

    fn call(&mut self, call: u64, request: ClientRequest) {
        self.step(Input::ClientCall {
            call: CallId(call),
            request,
        });
    }

    fn press(&mut self, call: u64, token: &[u8], press: Press) {
        self.call(
            call,
            ClientRequest::AnswerAsk {
                token: token.to_vec(),
                press,
            },
        );
    }

    fn ask(&mut self, call: u64, host: u8) {
        self.call(
            call,
            ClientRequest::AskToPair {
                host: Some(HostId([host; 16])),
                addrs: Vec::new(),
            },
        );
    }

    fn invite(&mut self, call: u64, reusable: bool) {
        self.call(
            call,
            ClientRequest::Invite {
                secret: Secret(SECRET.to_vec()),
                reusable,
                introduce: true,
            },
        );
    }

    fn dialled(&mut self, session: PairingId, call: u64, secret: Option<&[u8]>) {
        self.step(Input::PairingOpened {
            session,
            opened: Opened::Asker(Box::new(Asking {
                call: CallId(call),
                local: identity(self.id()),
                secret: secret.map(|secret| Secret(secret.to_vec())),
                reachability: Some(Reachability::Cloud),
            })),
        });
    }

    fn arrived(&mut self, session: PairingId, admitted: bool) {
        self.step(Input::PairingOpened {
            session,
            opened: Opened::Asked {
                local: identity(self.id()),
                reachability: None,
                admitted,
            },
        });
    }

    fn hears(&mut self, session: PairingId, body: Body) {
        self.step(Input::PairingMessage {
            session,
            message: message(body),
        });
    }

    fn trusts(&self, host: u8) -> bool {
        self.daemon
            .trust()
            .entry(Uuid::from_bytes([host; 16]))
            .is_some()
    }

    fn entry(&self, host: u8) -> crate::trust::TrustEntry {
        let trust = self.daemon.trust();
        trust.entry(Uuid::from_bytes([host; 16])).unwrap().clone()
    }

    /// The ask its clients show.
    fn waiting(&self) -> Option<WaitingAsk> {
        self.daemon.pairing().status().ask.clone()
    }

    fn news(&self, call: u64) -> Vec<PairNews> {
        self.out
            .iter()
            .filter_map(|output| match output {
                Output::Answer {
                    call: answered,
                    response: Response::Pairing(news),
                } if *answered == CallId(call) => Some(news.clone()),
                _ => None,
            })
            .collect()
    }

    /// The token and the number `call` was shown.
    fn shown(&self, call: u64) -> (Vec<u8>, Option<u32>) {
        self.news(call)
            .into_iter()
            .find_map(|news| match news {
                PairNews::Compare { token, number, .. } => Some((token, number)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("nothing to compare: {:?}", self.out))
    }

    fn paired(&self, call: u64) -> bool {
        self.news(call)
            .iter()
            .any(|news| matches!(news, PairNews::Paired(_)))
    }

    /// Why `call` ended, if it failed.
    fn failed(&self, call: u64) -> Option<Reason> {
        self.out.iter().find_map(|output| match output {
            Output::EndCall {
                call: ended,
                status: Status::Failed(CallError::Pairing(failure)),
            } if *ended == CallId(call) => Some(failure.reason),
            _ => None,
        })
    }

    /// Why the conversation ended on this side, once it did.
    fn ended(&self, session: PairingId) -> Option<Option<PairFailure>> {
        self.out.iter().find_map(|output| match output {
            Output::PairEnded {
                session: ended,
                failure,
            } if *ended == session => Some(failure.clone()),
            _ => None,
        })
    }

    fn refused(&self, session: PairingId) -> Reason {
        self.ended(session)
            .flatten()
            .unwrap_or_else(|| panic!("not refused: {:?}", self.out))
            .reason
    }

    /// Fires the conversation's timer at its time.
    fn runs_out(&mut self, session: PairingId, after_ms: u64) {
        self.later(after_ms);
        self.step(Input::Timer {
            id: TimerId::Pairing(session),
        });
    }
}

/// The wire between two hosts: what each said, carried to the other, with
/// how far through each side's outputs that went.
struct Wire {
    carried: [usize; 2],
    /// Nothing more gets through.
    cut: bool,
}

impl Wire {
    fn new() -> Wire {
        Wire {
            carried: [0, 0],
            cut: false,
        }
    }

    /// Carries each side's messages to the other until neither says more.
    fn converse(&mut self, one: &mut Host, other: &mut Host) {
        while self.carry(one, other, 0) | self.carry(other, one, 1) {}
    }

    fn carry(&mut self, from: &mut Host, to: &mut Host, side: usize) -> bool {
        let said: Vec<Output> = from.out[self.carried[side]..].to_vec();
        self.carried[side] = from.out.len();
        for output in &said {
            match output {
                _ if self.cut => {}
                Output::Pair { session, message } => to.step(Input::PairingMessage {
                    session: *session,
                    message: message.clone(),
                }),
                Output::PairEnded { session, failure } => to.step(Input::PairingClosed {
                    session: *session,
                    status: failure.clone(),
                }),
                _ => {}
            }
        }
        !said.is_empty()
    }
}

/// `asker` has asked `asked` on call 1, and both show the number.
fn asking(asker: &mut Host, asked: &mut Host, wire: &mut Wire) -> (Vec<u8>, Vec<u8>) {
    asker.ask(1, asked.id());
    assert!(matches!(asker.news(1)[..], [PairNews::Dial(_)]));
    asked.arrived(FIRST, true);
    asker.dialled(FIRST, 1, None);
    wire.converse(asker, asked);
    let (theirs, number) = asker.shown(1);
    let ask = asked.waiting().expect("an ask waits");
    assert_eq!(Some(ask.number), number);
    assert_eq!((ask.host, ask.answered), (HostId([asker.id(); 16]), false));
    (theirs, ask.token)
}

/// Both screens show one number, and nothing is stored until both people
/// said yes, whichever is first. Each yes is answered once the two are
/// paired.
#[test]
fn two_devices_pair_once_both_people_say_the_numbers_match() {
    for asker_first in [true, false] {
        let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
        let mut wire = Wire::new();
        let (here, there) = asking(&mut laptop, &mut studio, &mut wire);

        if asker_first {
            laptop.press(2, &here, Press::Pair { introduce: false });
        } else {
            studio.press(2, &there, Press::Pair { introduce: false });
        }
        wire.converse(&mut laptop, &mut studio);
        assert!(!laptop.trusts(STUDIO) && !studio.trusts(LAPTOP));
        assert_eq!(studio.waiting().unwrap().answered, !asker_first);

        if asker_first {
            studio.press(2, &there, Press::Pair { introduce: false });
        } else {
            laptop.press(2, &here, Press::Pair { introduce: false });
        }
        wire.converse(&mut laptop, &mut studio);
        assert!(laptop.trusts(STUDIO) && studio.trusts(LAPTOP));
        assert!(laptop.paired(1) && laptop.paired(2) && studio.paired(2));
        assert_eq!(studio.waiting(), None);
        let stored = studio.daemon.trust().entry(Uuid::from_bytes([LAPTOP; 16]));
        assert_eq!(stored.unwrap().platform, wire::Platform::Macos);
    }
}

/// Each side's yes may bring that side's own others along, and only those
/// it was offered as it compared. Neither introduces anybody without a yes
/// that says so.
#[test]
fn a_yes_brings_the_others_offered_along() {
    for introduce in [true, false] {
        let (mut phone, mut studio) = (Host::new(PHONE), Host::new(STUDIO));
        trusting(&mut studio, LAPTOP, "host 1");
        let mut wire = Wire::new();
        let (here, there) = asking(&mut phone, &mut studio, &mut wire);
        let offered = studio.waiting().unwrap().others;
        assert_eq!((offered.names, offered.on), (vec!["host 1".into()], true));
        studio.press(2, &there, Press::Pair { introduce });
        phone.press(2, &here, Press::Pair { introduce });
        wire.converse(&mut phone, &mut studio);
        assert!(studio.trusts(PHONE));
        let told: Vec<u8> = studio
            .daemon
            .store
            .introductions()
            .unwrap()
            .iter()
            .map(|row| row.told[0])
            .collect();
        assert_eq!(
            told,
            if introduce {
                vec![LAPTOP, PHONE]
            } else {
                vec![]
            }
        );
        assert!(phone.daemon.store.introductions().unwrap().is_empty());
    }
}

/// Whoever pairs by a code is introduced to what the code offered, which is
/// never a phone, since a phone may pair by it.
#[test]
fn a_code_brings_the_others_along() {
    let (mut phone, mut mac) = (Host::new(PHONE), Host::new(STUDIO));
    trusting(&mut mac, LAPTOP, "host 1");
    mac.invite(1, false);
    let [PairNews::Showing(others)] = &mac.news(1)[..] else {
        panic!("the code is on show: {:?}", mac.out);
    };
    assert_eq!(others.names, ["host 1"]);
    assert!(others.on);
    scan(&mut phone, &mut mac, FIRST, &SECRET, true);
    finish_scan(&mut phone, &mut mac);
    let told: Vec<u8> = mac
        .daemon
        .store
        .introductions()
        .unwrap()
        .iter()
        .map(|row| row.told[0])
        .collect();
    assert_eq!(told, [LAPTOP, PHONE]);
}

/// The asked side stores first, so its no, or the asker's, leaves neither
/// with a key, and the other person is told.
#[test]
fn a_no_on_either_side_ends_it_for_both() {
    for asker_says_it in [true, false] {
        let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
        let mut wire = Wire::new();
        let (here, there) = asking(&mut laptop, &mut studio, &mut wire);
        let no = Press::No { ignore: false };
        if asker_says_it {
            studio.press(2, &there, Press::Pair { introduce: false });
            laptop.press(2, &here, no);
        } else {
            laptop.press(2, &here, Press::Pair { introduce: false });
            studio.press(2, &there, no);
        }
        wire.converse(&mut laptop, &mut studio);
        assert!(!laptop.trusts(STUDIO) && !studio.trusts(LAPTOP));
        assert_eq!(laptop.failed(1), Some(Reason::Declined));
        assert_eq!(studio.waiting(), None);
        // The yes on the other side hears what it came to.
        let (pressed, why) = match asker_says_it {
            true => (studio.failed(2), Reason::Withdrawn),
            false => (laptop.failed(2), Reason::Declined),
        };
        assert_eq!(pressed, Some(why));
    }
}

/// A second client on the same machine: the first answer counts, and one
/// that comes after the ask ended is told so.
#[test]
fn an_answer_after_the_ask_is_over_is_refused() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    let mut wire = Wire::new();
    let (_, there) = asking(&mut laptop, &mut studio, &mut wire);
    studio.press(2, &there, Press::No { ignore: false });
    studio.press(3, &there, Press::Pair { introduce: false });
    assert_eq!(studio.failed(3), Some(Reason::Withdrawn));
    studio.press(4, &[], Press::Pair { introduce: false });
    assert_eq!(studio.failed(4), Some(Reason::Withdrawn));
}

/// The client that asked goes away: the ask goes with it, on both sides.
#[test]
fn closing_the_call_withdraws_the_ask() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    let mut wire = Wire::new();
    let (_, there) = asking(&mut laptop, &mut studio, &mut wire);
    studio.press(2, &there, Press::Pair { introduce: false });
    laptop.step(Input::CallCancelled { call: CallId(1) });
    wire.converse(&mut laptop, &mut studio);
    assert_eq!(studio.waiting(), None);
    assert_eq!(studio.failed(2), Some(Reason::Withdrawn));
    assert!(!studio.trusts(LAPTOP));
}

/// Both people have two minutes together.
#[test]
fn an_ask_nobody_answers_ends_on_both_sides() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    let mut wire = Wire::new();
    let (here, _) = asking(&mut laptop, &mut studio, &mut wire);
    laptop.press(2, &here, Press::Pair { introduce: false });
    studio.runs_out(FIRST, COMPARING_MS);
    wire.converse(&mut laptop, &mut studio);
    assert_eq!(laptop.failed(1), Some(Reason::Timeout));
    assert!(!laptop.trusts(STUDIO) && !studio.trusts(LAPTOP));
}

/// Before any number, an attempt that breaks off says nothing to the person:
/// the driver has other addresses to try. After it, the person hears.
#[test]
fn a_connection_lost_before_the_number_leaves_the_call_waiting() {
    let mut laptop = Host::new(LAPTOP);
    laptop.ask(1, STUDIO);
    laptop.dialled(FIRST, 1, None);
    laptop.step(Input::PairingClosed {
        session: FIRST,
        status: None,
    });
    assert_eq!(laptop.refused(FIRST), Reason::Unreachable);
    assert_eq!(laptop.failed(1), None);

    let mut studio = Host::new(STUDIO);
    laptop.out.clear();
    let mut wire = Wire::new();
    studio.arrived(SECOND, true);
    laptop.dialled(SECOND, 1, None);
    wire.converse(&mut laptop, &mut studio);
    laptop.shown(1);
    laptop.step(Input::PairingClosed {
        session: SECOND,
        status: None,
    });
    assert_eq!(laptop.failed(1), Some(Reason::Unreachable));
}

/// Once its own person and the other side said yes, the asker stores the key
/// even if the end never arrives: the other side may have stored it.
#[test]
fn a_connection_lost_after_both_yeses_still_stores_the_key() {
    for silent in [true, false] {
        let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
        let mut wire = Wire::new();
        let (here, there) = asking(&mut laptop, &mut studio, &mut wire);
        studio.press(2, &there, Press::Pair { introduce: false });
        wire.converse(&mut laptop, &mut studio);
        wire.cut = true;
        laptop.press(2, &here, Press::Pair { introduce: false });
        assert!(!laptop.trusts(STUDIO));
        if silent {
            laptop.runs_out(FIRST, STEP_MS);
        } else {
            laptop.step(Input::PairingClosed {
                session: FIRST,
                status: None,
            });
        }
        assert!(laptop.trusts(STUDIO) && laptop.paired(1));
    }
}

/// The other side refused after both said yes: nothing is stored here.
#[test]
fn a_refusal_after_both_yeses_stores_nothing() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    let mut wire = Wire::new();
    let (here, there) = asking(&mut laptop, &mut studio, &mut wire);
    studio.press(2, &there, Press::Pair { introduce: false });
    wire.converse(&mut laptop, &mut studio);
    laptop.press(2, &here, Press::Pair { introduce: false });
    laptop.step(Input::PairingClosed {
        session: FIRST,
        status: Some(PairFailure::already_paired("laptop")),
    });
    assert!(!laptop.trusts(STUDIO));
    assert_eq!(laptop.failed(1), Some(Reason::AlreadyPaired));
}

/// Both press Pair before either ask arrives. The asks cross; one stands,
/// and both screens show its number.
#[test]
fn two_asks_that_cross_become_one() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    laptop.ask(1, STUDIO);
    studio.ask(1, LAPTOP);
    laptop.dialled(FIRST, 1, None);
    studio.dialled(SECOND, 1, None);
    laptop.arrived(SECOND, true);
    studio.arrived(FIRST, true);
    let mut wire = Wire::new();
    wire.converse(&mut laptop, &mut studio);

    let ((here, laptop_shows), (there, studio_shows)) = (laptop.shown(1), studio.shown(1));
    assert_eq!(laptop_shows, studio_shows);
    laptop.press(2, &here, Press::Pair { introduce: false });
    studio.press(2, &there, Press::Pair { introduce: false });
    wire.converse(&mut laptop, &mut studio);
    assert!(laptop.trusts(STUDIO) && studio.trusts(LAPTOP));
    assert!(laptop.paired(1) && studio.paired(1));
}

/// The other side's ask is here, its number still being worked out, as this
/// side's dial gets through: theirs stands, and both screens show it.
#[test]
fn an_ask_on_its_way_here_takes_the_place_of_ones_own() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    laptop.ask(1, STUDIO);
    studio.ask(1, LAPTOP);
    let mut wire = Wire::new();
    studio.arrived(FIRST, true);
    laptop.dialled(FIRST, 1, None);
    wire.carry(&mut laptop, &mut studio, 0);
    studio.dialled(SECOND, 1, None);
    assert_eq!(studio.refused(SECOND), Reason::Crossed);
    wire.converse(&mut laptop, &mut studio);
    assert_eq!(laptop.shown(1).1, studio.shown(1).1);
}

/// Pressing Pair on a device whose ask already waits here opens that ask,
/// and closing it leaves the ask waiting: it was not this call's.
#[test]
fn pressing_pair_on_a_device_that_is_asking_opens_its_ask() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    let mut wire = Wire::new();
    let (_, there) = asking(&mut laptop, &mut studio, &mut wire);
    studio.ask(5, LAPTOP);
    let (token, number) = studio.shown(5);
    assert_eq!((token, number), (there, laptop.shown(1).1));
    assert_eq!(studio.news(5).len(), 1, "it is not told to dial");
    studio.step(Input::CallCancelled { call: CallId(5) });
    assert!(studio.waiting().is_some());
}

/// A stranger in the middle that drops and starts over, to be shown another
/// number, gets one try each ten seconds.
#[test]
fn an_ask_that_came_to_nothing_is_followed_by_a_rest() {
    let mut studio = Host::new(STUDIO);
    let ask = |commitment: u8| {
        Body::Ask(PairAsk {
            identity: Some(identity(LAPTOP)),
            commitment: vec![commitment; RANDOM_LEN],
            invitation_proof: None,
        })
    };
    let mut tries = 0;
    let mut session = 0;
    let began = studio.daemon.timers.now_ms;
    while studio.daemon.timers.now_ms - began < COMPARING_MS {
        session += 1;
        studio.out.clear();
        studio.arrived(PairingId(session), true);
        studio.hears(PairingId(session), ask(1));
        match studio.ended(PairingId(session)) {
            None => {
                tries += 1;
                studio.step(Input::PairingClosed {
                    session: PairingId(session),
                    status: None,
                });
            }
            Some(refused) => {
                let refused = refused.expect("a refusal");
                assert_eq!(refused.reason, Reason::Resting);
                assert!((1..=REST_MS).contains(&refused.wait_ms));
                studio.later(500);
            }
        }
    }
    assert_eq!(tries, 12);
}

/// One ask with a number at a time, so a person is never shown two.
#[test]
fn a_second_device_asking_is_told_to_wait() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    let mut wire = Wire::new();
    asking(&mut laptop, &mut studio, &mut wire);
    let mut phone = Host::new(PHONE);
    phone.ask(1, STUDIO);
    studio.arrived(SECOND, true);
    phone.dialled(SECOND, 1, None);
    Wire::new().converse(&mut phone, &mut studio);
    assert_eq!(phone.refused(SECOND), Reason::Busy);
    assert_eq!(
        studio.waiting().map(|ask| ask.host),
        Some(HostId([LAPTOP; 16]))
    );
}

/// A value that is not the one committed to, as a machine in the middle
/// would send once it knew which one made the numbers match.
#[test]
fn a_value_that_was_not_committed_to_is_refused() {
    let mut studio = Host::new(STUDIO);
    studio.arrived(FIRST, true);
    studio.hears(
        FIRST,
        Body::Ask(PairAsk {
            identity: Some(identity(LAPTOP)),
            commitment: exchange::commitment(&[1; RANDOM_LEN]),
            invitation_proof: None,
        }),
    );
    studio.hears(
        FIRST,
        Body::Reveal(PairReveal {
            nonce: vec![2; RANDOM_LEN],
        }),
    );
    assert_eq!(studio.refused(FIRST), Reason::ProtocolViolation);
    assert_eq!(studio.waiting(), None);
}

/// A machine between the two that puts its own key in each ask: the two
/// people are shown different numbers.
#[test]
fn a_key_swapped_on_the_way_makes_the_numbers_differ() {
    const MIDDLE: u8 = 9;
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    let mut middle = Host::new(MIDDLE);
    // It answers laptop as studio with its own key, and asks studio as
    // laptop with it.
    let as_peer = |host: u8| PairingIdentity {
        pubkey: vec![MIDDLE; PUBKEY_LEN],
        ..identity(host)
    };
    laptop.ask(1, STUDIO);
    laptop.dialled(FIRST, 1, None);
    middle.step(Input::PairingOpened {
        session: FIRST,
        opened: Opened::Asked {
            local: as_peer(STUDIO),
            reachability: None,
            admitted: true,
        },
    });
    middle.ask(1, STUDIO);
    middle.step(Input::PairingOpened {
        session: SECOND,
        opened: Opened::Asker(Box::new(Asking {
            call: CallId(1),
            local: as_peer(LAPTOP),
            secret: None,
            reachability: None,
        })),
    });
    studio.arrived(SECOND, true);
    Wire::new().converse(&mut laptop, &mut middle);
    // What it said to laptop is not for studio.
    middle
        .out
        .retain(|output| !matches!(output, Output::Pair { session, .. } if *session == FIRST));
    Wire::new().converse(&mut middle, &mut studio);

    let shown = studio.waiting().expect("the ask waits");
    assert_eq!(shown.host, HostId([LAPTOP; 16]));
    assert_ne!(Some(shown.number), laptop.shown(1).1);
}

/// `phone` scans `mac`'s code, held on the mac's call 1.
fn scan(phone: &mut Host, mac: &mut Host, session: PairingId, secret: &[u8], admitted: bool) {
    phone.ask(1, mac.id());
    mac.arrived(session, admitted);
    phone.dialled(session, 1, Some(secret));
    Wire::new().converse(phone, mac);
}

fn finish_scan(phone: &mut Host, mac: &mut Host) {
    let (token, number) = phone.shown(1);
    assert_eq!(number, None, "a code has no number to compare");
    let mut wire = Wire {
        carried: [phone.out.len(), mac.out.len()],
        cut: false,
    };
    phone.press(2, &token, Press::Pair { introduce: false });
    wire.converse(phone, mac);
}

/// A phone that scanned and went away leaves the code as it was, and the
/// mac stops saying that it is pairing.
#[test]
fn a_scan_that_comes_to_nothing_leaves_the_code_on_show() {
    let (mut phone, mut mac) = (Host::new(PHONE), Host::new(STUDIO));
    mac.invite(1, false);
    scan(&mut phone, &mut mac, FIRST, &SECRET, true);
    assert!(matches!(mac.news(1).last(), Some(PairNews::Joining(_))));
    mac.step(Input::PairingClosed {
        session: FIRST,
        status: None,
    });
    assert_eq!(mac.news(1).last(), Some(&PairNews::Left));
    phone.step(Input::CallCancelled { call: CallId(1) });
    phone.out.clear();
    scan(&mut phone, &mut mac, SECOND, &SECRET, true);
    finish_scan(&mut phone, &mut mac);
    assert!(phone.trusts(STUDIO) && mac.trusts(PHONE));
}

/// The person at the mac is asked nothing: showing the code was their yes.
/// It works from anywhere, and once.
#[test]
fn a_code_pairs_with_one_press_and_then_no_more() {
    let (mut phone, mut mac) = (Host::new(PHONE), Host::new(STUDIO));
    mac.invite(1, false);
    assert!(mac.daemon.pairing().status().inviting);
    scan(&mut phone, &mut mac, FIRST, &SECRET, false);
    assert!(matches!(
        &mac.news(1)[..],
        [PairNews::Showing(_), PairNews::Joining(peer)] if peer.name == "host 3"
    ));
    assert_eq!(mac.waiting(), None, "there is nothing to answer here");
    assert!(!mac.trusts(PHONE), "until the phone's person says yes");

    finish_scan(&mut phone, &mut mac);
    assert!(phone.trusts(STUDIO) && mac.trusts(PHONE));
    assert!(mac.paired(1) && phone.paired(1));
    assert!(!mac.daemon.pairing().status().inviting);

    let mut another = Host::new(LAPTOP);
    scan(&mut another, &mut mac, SECOND, &SECRET, true);
    assert_eq!(another.refused(SECOND), Reason::BadInvitation);
}

/// A connection that drops before the code is used leaves it working.
#[test]
fn a_code_survives_a_scan_that_broke_off() {
    let (mut phone, mut mac) = (Host::new(PHONE), Host::new(STUDIO));
    mac.invite(1, false);
    scan(&mut phone, &mut mac, FIRST, &SECRET, true);
    for host in [&mut phone, &mut mac] {
        host.step(Input::PairingClosed {
            session: FIRST,
            status: None,
        });
        host.out.clear();
    }
    // At once: a scan never waits out a rest.
    scan(&mut phone, &mut mac, SECOND, &SECRET, true);
    finish_scan(&mut phone, &mut mac);
    assert!(phone.trusts(STUDIO) && mac.trusts(PHONE));
}

/// Two phones that scanned one code: the first whose person says yes has it.
#[test]
fn one_code_pairs_one_of_two_phones() {
    let (mut phone, mut mac) = (Host::new(PHONE), Host::new(STUDIO));
    let mut other = Host::new(LAPTOP);
    mac.invite(1, false);
    scan(&mut phone, &mut mac, FIRST, &SECRET, true);
    scan(&mut other, &mut mac, SECOND, &SECRET, true);
    finish_scan(&mut phone, &mut mac);
    assert!(mac.trusts(PHONE));
    other.step(Input::PairingClosed {
        session: SECOND,
        status: mac.ended(SECOND).flatten(),
    });
    assert!(!mac.trusts(LAPTOP) && !other.trusts(STUDIO));
    assert_eq!(other.failed(1), Some(Reason::BadInvitation));
}

#[test]
fn a_reusable_code_pairs_again_and_again() {
    let mut mac = Host::new(STUDIO);
    mac.invite(1, true);
    for (host, session) in [(PHONE, FIRST), (LAPTOP, SECOND)] {
        let mut device = Host::new(host);
        mac.out.clear();
        scan(&mut device, &mut mac, session, &SECRET, true);
        finish_scan(&mut device, &mut mac);
        assert!(mac.trusts(host) && mac.paired(1));
    }
    assert!(mac.daemon.pairing().status().inviting);
    mac.step(Input::CallCancelled { call: CallId(1) });
    assert!(!mac.daemon.pairing().status().inviting);
}

/// From an address asks are not taken from, only a proof of the code is
/// answered, and an ask without one gets nothing but a refusal.
#[test]
fn an_ask_from_elsewhere_needs_the_codes_proof() {
    let mut mac = Host::new(STUDIO);
    mac.invite(1, false);
    for (session, secret, why) in [
        (FIRST, None, Reason::NotAdmitted),
        (SECOND, Some(&[7; 32][..]), Reason::BadInvitation),
    ] {
        let mut laptop = Host::new(LAPTOP);
        laptop.ask(1, STUDIO);
        mac.out.clear();
        mac.arrived(session, false);
        laptop.dialled(session, 1, secret);
        Wire::new().converse(&mut laptop, &mut mac);
        assert_eq!(laptop.refused(session), why);
        assert!(
            !mac.out
                .iter()
                .any(|output| matches!(output, Output::Pair { .. })),
            "nothing of this host is said"
        );
    }
}

/// Somebody asking over and over while a person scans a code: one ask waits,
/// and the scan pairs past it.
#[test]
fn an_ask_waiting_does_not_hold_up_a_scan() {
    let (mut laptop, mut mac) = (Host::new(LAPTOP), Host::new(STUDIO));
    let mut wire = Wire::new();
    asking(&mut laptop, &mut mac, &mut wire);
    mac.invite(9, false);
    let mut phone = Host::new(PHONE);
    scan(&mut phone, &mut mac, SECOND, &SECRET, true);
    finish_scan(&mut phone, &mut mac);
    assert!(mac.trusts(PHONE) && phone.trusts(STUDIO));
    assert!(mac.waiting().is_some(), "the ask still waits");
}

/// A code put away while somebody is deciding on it no longer pairs them.
#[test]
fn a_code_put_away_ends_the_scans_of_it() {
    let (mut phone, mut mac) = (Host::new(PHONE), Host::new(STUDIO));
    mac.invite(1, false);
    scan(&mut phone, &mut mac, FIRST, &SECRET, true);
    mac.step(Input::CallCancelled { call: CallId(1) });
    assert_eq!(mac.refused(FIRST), Reason::BadInvitation);
}

/// The answer claims the code but proves nothing: whoever it is, it is not
/// the device whose code was scanned.
#[test]
fn an_answer_without_the_codes_proof_is_refused() {
    let mut phone = Host::new(PHONE);
    phone.ask(1, STUDIO);
    phone.dialled(FIRST, 1, Some(&SECRET));
    phone.hears(
        FIRST,
        Body::Answer(PairAnswer {
            identity: Some(identity(STUDIO)),
            nonce: vec![1; RANDOM_LEN],
            invitation_proof: None,
        }),
    );
    assert_eq!(phone.refused(FIRST), Reason::BadInvitation);
}

/// A phone asks; nobody asks a phone.
#[test]
fn a_phone_takes_no_asks() {
    let (mut laptop, mut phone) = (Host::new(LAPTOP), Host::new(PHONE));
    laptop.ask(1, PHONE);
    phone.arrived(FIRST, true);
    laptop.dialled(FIRST, 1, None);
    Wire::new().converse(&mut laptop, &mut phone);
    assert_eq!(laptop.refused(FIRST), Reason::NotAdmitted);
}

/// Some other machine answers at the address the device was found at.
#[test]
fn another_devices_answer_is_a_miss() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    laptop.ask(1, PHONE);
    studio.arrived(FIRST, true);
    laptop.dialled(FIRST, 1, None);
    Wire::new().converse(&mut laptop, &mut studio);
    assert_eq!(laptop.refused(FIRST), Reason::Unreachable);
    assert_eq!(laptop.failed(1), None, "there may be another address");
}

/// An ignored device's ask shows nothing here, and reads there as any no.
#[test]
fn an_ignored_device_is_declined_without_a_word() {
    let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
    let mut wire = Wire::new();
    let (_, there) = asking(&mut laptop, &mut studio, &mut wire);
    studio.press(2, &there, Press::No { ignore: true });
    studio.later(REST_MS);

    let mut laptop = Host::new(LAPTOP);
    laptop.ask(1, STUDIO);
    studio.out.clear();
    studio.arrived(SECOND, true);
    laptop.dialled(SECOND, 1, None);
    Wire::new().converse(&mut laptop, &mut studio);
    let refused = laptop.ended(SECOND).flatten().unwrap();
    assert_eq!(
        (refused.reason, refused.detail.as_str()),
        (Reason::Declined, "the answer was no")
    );
    assert_eq!(studio.waiting(), None);
}

/// `host` already trusts `peer`, as `name`, under another key than `peer`
/// presents now; that key is returned.
fn trusting(host: &mut Host, peer: u8, name: &str) -> Vec<u8> {
    let held = vec![peer ^ 0x55; PUBKEY_LEN];
    host.step(Input::ChangeTrust(TrustChange::Pair {
        host: Uuid::from_bytes([peer; 16]),
        pubkey: held.clone(),
        name: name.into(),
        platform: wire::Platform::Macos,
        reachability: None,
        introduced_by: None,
    }));
    host.out.clear();
    held
}

/// Pairing never replaces a key, whichever side holds the old one, and says
/// which device to unpair.
#[test]
fn a_paired_device_under_another_key_is_refused() {
    for asked_holds_it in [true, false] {
        let (mut laptop, mut studio) = (Host::new(LAPTOP), Host::new(STUDIO));
        let held = match asked_holds_it {
            true => trusting(&mut studio, LAPTOP, "laptop"),
            false => trusting(&mut laptop, STUDIO, "studio"),
        };
        laptop.ask(1, STUDIO);
        studio.arrived(FIRST, true);
        laptop.dialled(FIRST, 1, None);
        Wire::new().converse(&mut laptop, &mut studio);
        let refused = laptop.ended(FIRST).flatten().unwrap();
        assert_eq!(refused.reason, Reason::AlreadyPaired);
        let (holder, peer, name) = match asked_holds_it {
            true => (&studio, LAPTOP, "laptop"),
            false => (&laptop, STUDIO, "studio"),
        };
        assert_eq!(
            refused.detail,
            format!("Already paired with {name}. Unpair it first.")
        );
        let entry = holder.daemon.trust().entry(Uuid::from_bytes([peer; 16]));
        assert_eq!(entry.unwrap().pubkey, held);
        assert_eq!(studio.waiting(), None);
    }
}

/// A device that cannot pair with itself says so, whoever it asks.
#[test]
fn a_device_does_not_pair_with_itself() {
    let mut studio = Host::new(STUDIO);
    studio.arrived(FIRST, true);
    studio.hears(
        FIRST,
        Body::Ask(PairAsk {
            identity: Some(identity(STUDIO)),
            commitment: vec![0; RANDOM_LEN],
            invitation_proof: None,
        }),
    );
    assert_eq!(studio.refused(FIRST), Reason::SelfPairing);
}

/// Every message in every place it does not belong ends the conversation,
/// and a message for one that ended is nothing.
#[test]
fn a_message_out_of_turn_ends_the_conversation() {
    let accept = || Body::Accept(PairAccept {});
    let mut studio = Host::new(STUDIO);
    studio.arrived(FIRST, true);
    studio.hears(FIRST, accept());
    assert_eq!(studio.refused(FIRST), Reason::ProtocolViolation);
    studio.out.clear();
    studio.hears(FIRST, accept());
    assert!(studio.out.is_empty());

    let mut laptop = Host::new(LAPTOP);
    laptop.ask(1, STUDIO);
    laptop.dialled(SECOND, 1, None);
    laptop.hears(SECOND, accept());
    assert_eq!(laptop.refused(SECOND), Reason::ProtocolViolation);
}

/// The same machine presses Pair twice: the last press is the one waited on.
#[test]
fn pressing_pair_again_ends_the_earlier_press() {
    let mut laptop = Host::new(LAPTOP);
    laptop.ask(1, STUDIO);
    laptop.ask(2, STUDIO);
    assert_eq!(laptop.failed(1), Some(Reason::Withdrawn));
    assert!(matches!(laptop.news(2)[..], [PairNews::Dial(_)]));
}

#[test]
fn an_ssh_pairing_commits_through_the_same_trust_writes() {
    let mut laptop = Host::new(LAPTOP);
    let request = |peer| ClientRequest::PairOverSsh {
        local: identity(LAPTOP),
        peer,
        over: OverSsh {
            target: Some("ada@studio".into()),
            addrs: vec!["100.101.102.103:53122".into(), "not an address".into()],
            introduce: true,
        },
    };
    laptop.call(1, request(identity(LAPTOP)));
    assert_eq!(laptop.failed(1), Some(Reason::SelfPairing));
    laptop.call(2, request(PairingIdentity::default()));
    assert_eq!(laptop.failed(2), Some(Reason::ProtocolViolation));
    laptop.call(3, request(identity(STUDIO)));
    assert!(laptop.paired(3) && laptop.trusts(STUDIO));
    let studio = laptop.entry(STUDIO);
    assert_eq!(studio.ssh.as_deref(), Some("ada@studio"));
    assert_eq!(
        studio.direct,
        ["100.101.102.103:53122".parse().unwrap()],
        "it is dialled where it answers, which needs no password"
    );
}
