use store::Sqlite;

use super::*;
use crate::payload::ClientRequest;
use crate::{Input, StartOptions, StepBudget};

const OFFERER: u8 = 1;
const JOINER: u8 = 2;
const SESSION: PairingId = PairingId(7);
const MINUTE: u64 = 60_000;

fn identity(host: u8) -> wire::PairingIdentity {
    wire::PairingIdentity {
        host_id: vec![host; 16],
        pubkey: vec![host; PUBKEY_LEN],
        name: format!("host {host}"),
        expires_at_ms: 0,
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
        host.step(Input::Tick {
            now_ms: 1_000_000,
            link_ms: 1_000_000,
        });
        host.step(Input::Entropy([host_seed(host.id()); 32]));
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
        self.out.extend(out);
    }

    fn call(&mut self, call: u64, request: ClientRequest) {
        self.step(Input::ClientCall {
            call: CallId(call),
            request,
        });
    }

    fn take(&mut self) -> Vec<Output> {
        std::mem::take(&mut self.out)
    }

    fn open_window(&mut self, method: WindowMethod, ttl_ms: u64) -> Vec<u8> {
        match self.open(method, ttl_ms) {
            WindowSecret::Pin(pin) => pin.into_bytes(),
            WindowSecret::Qr(secret) => secret,
            WindowSecret::PinAndQr { .. } => panic!("open a combined window with `open`"),
        }
    }

    fn open(&mut self, method: WindowMethod, ttl_ms: u64) -> WindowSecret {
        self.call(1, ClientRequest::StartPairing { method, ttl_ms });
        let out = self.take();
        out.iter()
            .find_map(|output| match output {
                Output::Answer {
                    response: Response::PairingWindow(secret),
                    ..
                } => Some(secret.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected a window, got {out:?}"))
    }

    fn respond(&mut self) {
        self.step(Input::PairingOpened {
            session: SESSION,
            opened: Opened::Responder {
                local: identity(self.id()),
                reachability: None,
            },
        });
    }

    fn initiate(&mut self, secret: &[u8]) {
        self.initiate_with(secret, Method::Pin);
    }

    fn initiate_with(&mut self, secret: &[u8], method: Method) {
        self.step(Input::PairingOpened {
            session: SESSION,
            opened: Opened::Initiator(Box::new(Initiate {
                local: identity(self.id()),
                secret: secret.to_vec(),
                expect: None,
                found: false,
                reachability: Some(Reachability::Cloud),
                method,
            })),
        });
    }

    fn tick(&mut self, now_ms: u64) {
        self.step(Input::Tick {
            now_ms,
            link_ms: now_ms,
        });
    }

    fn trusts(&self, host: u8) -> bool {
        self.daemon
            .trust()
            .entry(Uuid::from_bytes([host; 16]))
            .is_some()
    }
}

fn host_seed(host: u8) -> u8 {
    host.wrapping_mul(31)
}

/// Carries each side's messages to the other until neither says more.
fn converse(offerer: &mut Host, joiner: &mut Host) -> (Vec<Output>, Vec<Output>) {
    let (mut said_by_offerer, mut said_by_joiner) = (Vec::new(), Vec::new());
    loop {
        let from_offerer = offerer.take();
        let from_joiner = joiner.take();
        if from_offerer.is_empty() && from_joiner.is_empty() {
            return (said_by_offerer, said_by_joiner);
        }
        for output in &from_offerer {
            if let Output::Pair { message, .. } = output {
                joiner.step(Input::PairingMessage {
                    session: SESSION,
                    message: message.clone(),
                });
            }
        }
        for output in &from_joiner {
            if let Output::Pair { message, .. } = output {
                offerer.step(Input::PairingMessage {
                    session: SESSION,
                    message: message.clone(),
                });
            }
        }
        said_by_offerer.extend(from_offerer);
        said_by_joiner.extend(from_joiner);
    }
}

fn pending_token(out: &[Output]) -> Option<Vec<u8>> {
    out.iter().find_map(|output| match output {
        Output::PairPending { token, .. } => Some(token.clone()),
        _ => None,
    })
}

fn failure(out: &[Output]) -> Option<PairFailure> {
    out.iter().find_map(|output| match output {
        Output::PairEnded {
            failure: Some(failure),
            ..
        } => Some(failure.clone()),
        _ => None,
    })
}

fn call_ended(out: &[Output], call: u64) -> Option<Status> {
    out.iter().find_map(|output| match output {
        Output::EndCall {
            call: ended,
            status,
        } if *ended == CallId(call) => Some(status.clone()),
        _ => None,
    })
}

fn statuses(out: &[Output]) -> Vec<WindowStatus> {
    out.iter()
        .filter_map(|output| match output {
            Output::Shell(ShellWork::PairWindow(status)) => Some(status.clone()),
            _ => None,
        })
        .collect()
}

/// Runs one joiner through a window with `secret` until it confirms: what
/// the offerer said along the way.
fn pair_through(offerer: &mut Host, secret: &[u8], method: Method) -> (Host, Vec<Output>) {
    let mut joiner = Host::new(JOINER);
    offerer.respond();
    joiner.initiate_with(secret, method);
    let (mut offered, said) = converse(offerer, &mut joiner);
    if let Some(token) = pending_token(&said) {
        joiner.call(9, ClientRequest::ConfirmPair { token });
        offered.extend(converse(offerer, &mut joiner).0);
    }
    (joiner, offered)
}

#[test]
fn a_combined_window_pairs_by_its_pin() {
    let mut offerer = Host::new(OFFERER);
    let WindowSecret::PinAndQr { pin, qr } = offerer.open(WindowMethod::PinOrQr, 5 * MINUTE) else {
        panic!("a combined window answers both secrets");
    };
    assert_eq!(pin.len(), 6);
    assert_eq!(qr.len(), QR_SECRET_LEN);
    let (joiner, said) = pair_through(&mut offerer, pin.as_bytes(), Method::Pin);
    assert!(joiner.trusts(OFFERER) && offerer.trusts(JOINER));
    assert!(
        events(&said).iter().any(|event| event.method == Method::Pin
            && matches!(event.outcome, Outcome::Succeeded { .. }))
    );
    assert!(!offerer.daemon.pairing().active(), "one pairing uses it up");
}

#[test]
fn a_combined_window_pairs_by_its_qr_secret() {
    let mut offerer = Host::new(OFFERER);
    let WindowSecret::PinAndQr { qr, .. } = offerer.open(WindowMethod::PinOrQr, 5 * MINUTE) else {
        panic!("a combined window answers both secrets");
    };
    let (joiner, said) = pair_through(&mut offerer, &qr, Method::Qr);
    assert!(joiner.trusts(OFFERER) && offerer.trusts(JOINER));
    assert!(
        events(&said).iter().any(|event| event.method == Method::Qr
            && matches!(event.outcome, Outcome::Succeeded { .. }))
    );
}

/// The joiner names the kind of secret it holds, never the secret: a QR
/// secret presented as a PIN is held to the PIN, and fails like any wrong
/// one, against the window's one budget.
#[test]
fn a_combined_window_holds_each_attempt_to_the_secret_it_names() {
    let mut offerer = Host::new(OFFERER);
    let WindowSecret::PinAndQr { pin, qr } = offerer.open(WindowMethod::PinOrQr, 5 * MINUTE) else {
        panic!("a combined window answers both secrets");
    };
    let (joiner, _) = pair_through(&mut offerer, &qr, Method::Pin);
    assert!(!joiner.trusts(OFFERER));
    let (joiner, _) = pair_through(&mut offerer, pin.as_bytes(), Method::Qr);
    assert!(!joiner.trusts(OFFERER));
    for _ in 2..ATTEMPT_LIMIT {
        pair_through(&mut offerer, b"000000", Method::Pin);
    }
    assert!(offerer.daemon.pairing().locked_out());
}

#[test]
fn the_window_says_when_a_joiner_is_confirming_and_whom_it_paired() {
    let mut offerer = Host::new(OFFERER);
    let pin = offerer.open_window(WindowMethod::Pin, 5 * MINUTE);
    let mut joiner = Host::new(JOINER);
    offerer.respond();
    joiner.initiate(&pin);
    let (offered, said) = converse(&mut offerer, &mut joiner);
    assert_eq!(
        statuses(&offered).last(),
        Some(&WindowStatus {
            active: true,
            joining: true,
            ..WindowStatus::default()
        }),
        "the secret is proven while the joiner's person confirms"
    );
    joiner.call(
        9,
        ClientRequest::ConfirmPair {
            token: pending_token(&said).unwrap(),
        },
    );
    let (offered, _) = converse(&mut offerer, &mut joiner);
    let paired = PairedPeer {
        host: HostId([JOINER; 16]),
        name: format!("host {JOINER}"),
        pubkey: vec![JOINER; PUBKEY_LEN],
    };
    assert_eq!(
        statuses(&offered).last(),
        Some(&WindowStatus {
            paired: Some(paired.clone()),
            ..WindowStatus::default()
        })
    );
    assert_eq!(offerer.daemon.pairing().status().paired, Some(paired));
    offerer.open_window(WindowMethod::Pin, MINUTE);
    assert_eq!(
        offerer.daemon.pairing().status().paired,
        None,
        "a new window starts afresh"
    );
}

#[test]
fn a_joiner_that_abandons_is_no_longer_joining() {
    let mut offerer = Host::new(OFFERER);
    let pin = offerer.open_window(WindowMethod::Pin, 5 * MINUTE);
    let mut joiner = Host::new(JOINER);
    offerer.respond();
    joiner.initiate(&pin);
    let (_, said) = converse(&mut offerer, &mut joiner);
    assert!(offerer.daemon.pairing().joining());
    joiner.call(
        9,
        ClientRequest::AbandonPair {
            token: pending_token(&said).unwrap(),
        },
    );
    converse(&mut offerer, &mut joiner);
    assert!(!offerer.daemon.pairing().joining());
    assert!(offerer.daemon.pairing().active());
}

fn events(out: &[Output]) -> Vec<PairingEvent> {
    out.iter()
        .filter_map(|output| match output {
            Output::Shell(ShellWork::Pairing(event)) => Some(event.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_demo_pin_survives_successes_and_failures() {
    let mut offerer = Host::new(OFFERER);
    offerer.open_window(WindowMethod::Demo("123456".into()), 5 * MINUTE);
    for _ in 0..ATTEMPT_LIMIT + 2 {
        let mut joiner = Host::new(JOINER);
        offerer.respond();
        joiner.initiate(b"000000");
        converse(&mut offerer, &mut joiner);
    }
    assert!(
        offerer.daemon.pairing().active(),
        "a demo PIN never locks out"
    );
    for _ in 0..2 {
        let mut joiner = Host::new(JOINER);
        offerer.respond();
        joiner.initiate(b"123456");
        let (_, said) = converse(&mut offerer, &mut joiner);
        joiner.call(
            9,
            ClientRequest::ConfirmPair {
                token: pending_token(&said).unwrap(),
            },
        );
        converse(&mut offerer, &mut joiner);
        assert!(joiner.trusts(OFFERER));
    }
    assert!(
        offerer.daemon.pairing().active(),
        "a demo PIN is never used up"
    );
    offerer.call(2, ClientRequest::CancelPairing);
    assert!(!offerer.daemon.pairing().active());
}

#[test]
fn a_demo_pin_must_be_six_digits() {
    let mut offerer = Host::new(OFFERER);
    offerer.call(
        1,
        ClientRequest::StartPairing {
            method: WindowMethod::Demo("12345".into()),
            ttl_ms: MINUTE,
        },
    );
    assert_eq!(
        call_ended(&offerer.take(), 1),
        Some(Status::Failed(CallError::Window(
            WindowRefusal::InvalidPinFormat
        )))
    );
}

#[test]
fn a_pin_is_six_decimal_digits() {
    let mut offerer = Host::new(OFFERER);
    let pin = offerer.open_window(WindowMethod::Pin, MINUTE);
    assert_eq!(pin.len(), 6);
    assert!(pin.iter().all(u8::is_ascii_digit));
}

/// A seed read from a checkpoint predicts every draw after it until fresh
/// entropy is mixed in: the window opened after a second seed is not the
/// one the first seed alone predicts.
#[test]
fn a_draw_after_fresh_entropy_is_not_the_one_the_old_seed_predicts() {
    let predicted = Host::new(OFFERER).open_window(WindowMethod::Pin, MINUTE);
    assert_eq!(
        Host::new(OFFERER).open_window(WindowMethod::Pin, MINUTE),
        predicted,
        "one seed and no fresh entropy draw the same PIN"
    );
    let mut fresh = Host::new(OFFERER);
    fresh.step(Input::Entropy([0xA5; 32]));
    assert_ne!(fresh.open_window(WindowMethod::Pin, MINUTE), predicted);
}

#[test]
fn too_many_wrong_secrets_lock_the_window_out_until_a_new_one_opens() {
    let mut offerer = Host::new(OFFERER);
    offerer.open_window(WindowMethod::Qr, 5 * MINUTE);
    for _ in 0..ATTEMPT_LIMIT {
        let mut joiner = Host::new(JOINER);
        offerer.respond();
        joiner.initiate(b"not it");
        converse(&mut offerer, &mut joiner);
    }
    assert!(!offerer.daemon.pairing().active());
    assert!(offerer.daemon.pairing().locked_out());
    offerer.respond();
    assert_eq!(
        failure(&offerer.take()),
        Some(PairFailure::because(
            ErrorCode::PermissionDenied,
            Reason::Locked,
            "PAIRING_LOCKED"
        ))
    );
    offerer.open_window(WindowMethod::Pin, MINUTE);
    assert!(!offerer.daemon.pairing().locked_out());
}

#[test]
fn attempts_in_flight_count_against_the_cap_until_they_end() {
    let mut offerer = Host::new(OFFERER);
    offerer.open_window(WindowMethod::Pin, 5 * MINUTE);
    for session in 0..u64::from(ATTEMPT_LIMIT) {
        offerer.step(Input::PairingOpened {
            session: PairingId(100 + session),
            opened: Opened::Responder {
                local: identity(OFFERER),
                reachability: None,
            },
        });
    }
    offerer.take();
    offerer.respond();
    assert_eq!(failure(&offerer.take()), Some(PairFailure::invalid_pin()));
    offerer.step(Input::PairingClosed {
        session: PairingId(100),
        status: None,
    });
    offerer.take();
    offerer.respond();
    assert_eq!(
        failure(&offerer.take()),
        None,
        "a closed attempt frees its slot"
    );
}

#[test]
fn a_conversation_past_its_deadline_ends_and_frees_its_attempt() {
    let mut offerer = Host::new(OFFERER);
    offerer.open_window(WindowMethod::Pin, 10 * MINUTE);
    offerer.respond();
    let armed = offerer.take();
    assert!(armed.contains(&Output::ArmTimer {
        id: TimerId::Pairing(SESSION),
        at_ms: 1_000_000 + RESPONDER_PATIENCE_MS,
    }));
    offerer.tick(1_000_000 + RESPONDER_PATIENCE_MS);
    offerer.step(Input::Timer {
        id: TimerId::Pairing(SESSION),
    });
    let out = offerer.take();
    assert_eq!(
        failure(&out),
        Some(PairFailure::because(
            ErrorCode::DeadlineExceeded,
            Reason::Timeout,
            "PAIRING_TIMEOUT"
        ))
    );
    assert_eq!(
        events(&out)[0].outcome,
        Outcome::Failed {
            reason: "PAIRING_TIMEOUT".into(),
            counted: Some(Failure::TimedOut),
        }
    );
    let window = offerer.daemon.pairing.window.as_ref().unwrap();
    assert!(window.in_flight.is_empty() && window.failed == 0);
}

/// A host trusted under another key, as an earlier pairing left it.
fn trusting(host: &mut Host, peer: u8, name: &str) -> Vec<u8> {
    let old_key = vec![99; PUBKEY_LEN];
    let mut old = crate::trust::TrustStore::default();
    old.upsert_paired_peer(
        Uuid::from_bytes([peer; 16]),
        old_key.clone(),
        name.into(),
        None,
    )
    .unwrap();
    host.daemon.trust_for_test(old);
    host.step(Input::Started);
    host.take();
    old_key
}

/// A joiner that proves the secret but claims a host the offerer trusts
/// under another key is refused, in words naming that host which reach
/// the joiner's person, and the old key stays.
#[test]
fn a_joiner_claiming_a_paired_host_under_another_key_is_refused() {
    let (mut offerer, mut joiner) = (Host::new(OFFERER), Host::new(JOINER));
    let old_key = trusting(&mut offerer, JOINER, "laptop");
    let secret = offerer.open_window(WindowMethod::Pin, 5 * MINUTE);
    offerer.respond();
    joiner.initiate(&secret);
    let (_, said) = converse(&mut offerer, &mut joiner);
    joiner.call(
        9,
        ClientRequest::ConfirmPair {
            token: pending_token(&said).unwrap(),
        },
    );
    let (_, said) = converse(&mut offerer, &mut joiner);
    assert_eq!(
        call_ended(&said, 9),
        Some(Status::Failed(CallError::Pairing(PairFailure::because(
            ErrorCode::AlreadyExists,
            Reason::AlreadyPaired,
            "Already paired with laptop. Unpair it first."
        ))))
    );
    assert!(!joiner.trusts(OFFERER), "the joiner wrote nothing");
    assert_eq!(
        offerer
            .daemon
            .trust()
            .pubkey_for_host(Uuid::from_bytes([JOINER; 16])),
        Some(old_key.as_slice()),
        "the offerer keeps the old key"
    );
    assert!(
        offerer.daemon.pairing().active(),
        "the window stays open for the real machine"
    );
}

/// An offerer that claims a host the joiner trusts under another key is
/// refused before the joiner's person is asked to confirm.
#[test]
fn an_offerer_claiming_a_paired_host_under_another_key_is_refused() {
    let (mut offerer, mut joiner) = (Host::new(OFFERER), Host::new(JOINER));
    trusting(&mut joiner, OFFERER, "desk");
    let secret = offerer.open_window(WindowMethod::Pin, 5 * MINUTE);
    offerer.respond();
    joiner.initiate(&secret);
    let (_, said) = converse(&mut offerer, &mut joiner);
    assert_eq!(pending_token(&said), None, "nobody is asked to confirm");
    assert_eq!(
        failure(&said),
        Some(PairFailure::because(
            ErrorCode::AlreadyExists,
            Reason::AlreadyPaired,
            "Already paired with desk. Unpair it first."
        ))
    );
    assert!(!offerer.trusts(JOINER));
}

#[test]
fn an_unknown_token_is_refused_like_a_wrong_secret() {
    let mut joiner = Host::new(JOINER);
    joiner.call(9, ClientRequest::ConfirmPair { token: vec![1; 16] });
    assert_eq!(
        call_ended(&joiner.take(), 9),
        Some(Status::Failed(CallError::Pairing(
            PairFailure::invalid_pin()
        )))
    );
}

#[test]
fn a_pending_pairing_is_forgotten_when_the_peers_window_would_close() {
    let (mut offerer, mut joiner) = (Host::new(OFFERER), Host::new(JOINER));
    let secret = offerer.open_window(WindowMethod::Pin, 2 * MINUTE);
    offerer.respond();
    joiner.initiate(&secret);
    let (_, said) = converse(&mut offerer, &mut joiner);
    let token = pending_token(&said).unwrap();
    assert!(said.contains(&Output::ArmTimer {
        id: TimerId::Pairing(SESSION),
        at_ms: 1_000_000 + 2 * MINUTE,
    }));
    joiner.tick(1_000_000 + 2 * MINUTE);
    joiner.step(Input::Timer {
        id: TimerId::Pairing(SESSION),
    });
    joiner.take();
    joiner.call(9, ClientRequest::ConfirmPair { token });
    assert_eq!(
        call_ended(&joiner.take(), 9),
        Some(Status::Failed(CallError::Pairing(
            PairFailure::invalid_pin()
        )))
    );
}

/// SSH carried the identities, so the commit is the conversation.
#[test]
fn an_ssh_pairing_commits_through_the_same_trust_writes() {
    let mut joiner = Host::new(JOINER);
    let reachability = Reachability::Ssh("desk".into());
    joiner.call(
        3,
        ClientRequest::PairOverSsh {
            local: identity(JOINER),
            peer: identity(OFFERER),
            reachability: Some(reachability.clone()),
        },
    );
    let out = joiner.take();
    assert!(
        crate::trust::load(joiner.daemon.store())
            .entry(Uuid::from_bytes([OFFERER; 16]))
            .is_some(),
        "the store holds the pairing"
    );
    assert_eq!(
        joiner
            .daemon
            .trust()
            .entry(Uuid::from_bytes([OFFERER; 16]))
            .unwrap()
            .ssh,
        Some("desk".into())
    );
    assert_eq!(
        events(&out),
        vec![PairingEvent {
            role: Role::Joiner,
            method: Method::Ssh,
            outcome: Outcome::Succeeded {
                host: HostId([OFFERER; 16]),
            },
        }]
    );

    joiner.call(
        4,
        ClientRequest::PairOverSsh {
            local: identity(JOINER),
            peer: identity(JOINER),
            reachability: None,
        },
    );
    assert_eq!(
        call_ended(&joiner.take(), 4),
        Some(Status::Failed(CallError::Pairing(PairFailure::because(
            ErrorCode::InvalidArgument,
            Reason::SelfPairing,
            "SELF_PAIRING"
        ))))
    );
}
