//! How calls travel: each to its own method at its own address, in order
//! within itself, and back as what a core reads.

use app_core::kit::{Address, CallId, Failure, Input, NotSent, Output, Request, Response};
use app_core::secrets::Typed;
use app_core::with_calls;
use client::RpcError;
use client::secrets::Vault;
use tonic::Status;
use wire::{
    AttachTerminalRequest, ErrorCode, ErrorReason, TerminalInput, attach_terminal_request,
    terminal_input,
};

use crate::daemon::{HOST, Outside, PROFILE, START};

fn profile() -> Address {
    Address::Profile(PROFILE.to_vec())
}

fn host() -> Address {
    Address::Host(PROFILE.to_vec(), HOST.to_vec())
}

/// A row of the apps' table, as a call with nothing in it and what its
/// answer with nothing in it is.
struct Row {
    streams: bool,
    to: Address,
    service: &'static str,
    method: &'static str,
    request: Request,
    answer: Response,
}

/// A secret is locked on its way, and there is no locking one to no vault. An
/// answer goes to each request it is to.
fn lockable(request: Request) -> Request {
    match request {
        Request::SaveSecret(mut typed) => {
            typed.vault = Some(Vault::new().name().as_bytes().to_vec());
            Request::SaveSecret(typed)
        }
        Request::AnswerApproval(mut answer) => {
            answer.requests.push(Default::default());
            Request::AnswerApproval(answer)
        }
        other => other,
    }
}

macro_rules! rows {
    ($($how:ident $place:ident $service:ident $method:ident $name:ident($request:ty) -> $answer:ty;)*) => {
        fn rows() -> Vec<Row> {
            vec![$(Row {
                streams: matches!(stringify!($how), "Listen" | "Converse"),
                to: match stringify!($place) {
                    "Installation" => Address::Installation,
                    "Profile" => profile(),
                    _ => host(),
                },
                service: stringify!($service),
                method: stringify!($method),
                request: lockable(Request::$name(Box::default())),
                answer: Response::$name(Box::default()),
            }),*]
        }
    };
}
with_calls!(rows);

#[test]
fn every_call_in_the_table_is_carried_to_its_method() {
    let mut outside = Outside::new();
    for (at, row) in rows().into_iter().enumerate() {
        let (call, to, request) = (CallId(at as u64), row.to.clone(), row.request);
        outside.carry(match row.streams {
            true => Output::Open { call, to, request },
            false => Output::Call { call, to, request },
        });
        let arrived = outside.arrived();
        let package = match row.service.ends_with(|c: char| c.is_ascii_digit()) {
            true => "amux.experimental",
            false => "amux.v1",
        };
        let method: String = row
            .method
            .split('_')
            .map(|word| word[..1].to_uppercase() + &word[1..])
            .collect();
        assert_eq!(arrived.path, format!("/{package}.{}/{method}", row.service));
        let authority = match row.to {
            Address::Host(_, host) => wire::authority(&uuid::Uuid::from_slice(&host).unwrap()),
            _ => "amux.local".to_owned(),
        };
        assert_eq!(arrived.authority, authority, "{method}");
        // Every message with nothing in it is the same bytes: none.
        arrived.answer(&());
        if row.streams {
            let event = row.answer;
            assert_eq!(outside.came(), Input::Event { call, event }, "{method}");
            assert_eq!(outside.came(), Input::Ended { call, why: None }, "{method}");
        } else {
            let result = Ok(row.answer);
            assert_eq!(outside.came(), Input::Answer { call, result }, "{method}");
        }
    }
}

#[test]
fn a_secret_s_key_is_locked_before_it_is_sent() {
    let outside = Outside::new();
    let vault = Vault::new();
    outside.carry(Output::Call {
        call: CallId(1),
        to: profile(),
        request: Request::SaveSecret(Box::new(Typed {
            name: "Stripe".to_owned(),
            key: Some("sk_PLANTED".to_owned()),
            vault: Some(vault.name().as_bytes().to_vec()),
            replaces: Some(vec![1; 16]),
            ..Typed::default()
        })),
    });
    let mut arrived = outside.arrived();
    let sent: wire::SaveSecretRequest = outside.runtime.block_on(arrived.heard());
    let held = sent.secret.unwrap();
    assert_eq!(sent.replaces, Some(vec![1; 16]));
    let id = sent.secret_id[..].try_into().unwrap();
    let key = vault.open(&id, &held.about, &held.locked).unwrap();
    assert_eq!(key.as_bytes(), b"sk_PLANTED");
    let sent = [held.about, held.locked].concat();
    assert!(!sent.windows(7).any(|part| part == b"PLANTED"));
}

fn open(call: u64) -> Output {
    Output::Open {
        call: CallId(call),
        to: host(),
        request: Request::ReadFile(Box::default()),
    }
}

fn ask(call: u64, to: Address) -> Output {
    Output::Call {
        call: CallId(call),
        to,
        request: Request::GetCatalogue(Box::default()),
    }
}

fn bytes(byte: u8) -> wire::ReadFileResponse {
    wire::ReadFileResponse {
        part: Some(wire::read_file_response::Part::Bytes(vec![byte])),
    }
}

#[test]
fn a_stream_is_heard_in_order_and_its_end_last() {
    let mut outside = Outside::new();
    outside.carry(open(1));
    let line = outside.arrived().open();
    for byte in 0..100 {
        line.say(&bytes(byte));
    }
    line.fail(&Status::unavailable("the daemon is stopping"));
    let call = CallId(1);
    for byte in 0..100 {
        let event = Response::ReadFile(Box::new(bytes(byte)));
        assert_eq!(outside.came(), Input::Event { call, event });
    }
    let why = Some(Failure::Unsure("the daemon is stopping".to_owned()));
    assert_eq!(outside.came(), Input::Ended { call, why });
}

fn typed(byte: u8) -> AttachTerminalRequest {
    let of = Some(terminal_input::Of::Text(byte.to_string()));
    AttachTerminalRequest {
        of: Some(attach_terminal_request::Of::Input(TerminalInput { of })),
    }
}

#[test]
fn what_is_written_before_a_stream_opens_goes_behind_its_first_request_in_order() {
    let outside = Outside::new();
    let call = CallId(1);
    let request = |byte| Request::AttachTerminal(Box::new(typed(byte)));
    outside.carry(Output::Open {
        call,
        to: host(),
        request: request(0),
    });
    for byte in 1..10 {
        outside.carry(Output::Write {
            call,
            request: request(byte),
        });
    }
    let mut arrived = outside.arrived();
    let wait = outside.runtime.handle();
    for byte in 0..10 {
        let heard = wait.block_on(arrived.heard::<AttachTerminalRequest>());
        assert_eq!(heard, typed(byte));
    }
    let mut line = arrived.open();
    for byte in 10..20 {
        outside.carry(Output::Write {
            call,
            request: request(byte),
        });
    }
    for byte in 10..20 {
        let heard = wait.block_on(line.heard::<AttachTerminalRequest>());
        assert_eq!(heard, typed(byte));
    }
}

#[test]
fn a_call_that_is_cancelled_is_let_go_and_heard_of_no_more() {
    let mut outside = Outside::new();
    outside.carry(ask(1, host()));
    let mut unanswered = outside.arrived();
    outside.carry(open(2));
    let line = outside.arrived().open();
    line.say(&bytes(7));
    let event = Response::ReadFile(Box::new(bytes(7)));
    let call = CallId(2);
    assert_eq!(outside.came(), Input::Event { call, event });

    for call in [1, 2] {
        outside.carry(Output::Cancel { call: CallId(call) });
    }
    let wait = outside.runtime.handle().clone();
    wait.block_on(unanswered.let_go());
    wait.block_on(line.let_go());
    // The next thing heard is another call's answer.
    outside.carry(ask(3, host()));
    outside
        .arrived()
        .answer(&wire::GetCatalogueResponse::default());
    assert!(matches!(
        outside.came(),
        Input::Answer {
            call: CallId(3),
            ..
        }
    ));
}

#[test]
fn one_wake_stands_at_a_time() {
    let mut outside = Outside::new();
    let wait = outside.runtime.handle().clone();
    outside.carry(Output::Wake(Some(START + 500)));
    wait.block_on(outside.clock.armed(START + 500));
    outside.carry(Output::Wake(Some(START + 100)));
    wait.block_on(outside.clock.armed(START + 100));
    outside.clock.advance(100);
    assert_eq!(outside.came(), Input::Due);
    assert_eq!(outside.driver.now(), START + 100);

    // Cleared, and the first one's time passes too: neither is due.
    outside.carry(Output::Wake(Some(START + 600)));
    wait.block_on(outside.clock.armed(START + 600));
    outside.carry(Output::Wake(None));
    let nobody_sleeps = || {
        let sleeping = outside.clock.sleeping();
        std::future::ready(match sleeping.is_empty() {
            true => Ok(()),
            false => Err(format!("{sleeping:?}")),
        })
    };
    wait.block_on(patience::until("the wake to be cleared", nobody_sleeps))
        .unwrap();
    outside.clock.advance(10_000);
    outside.carry(ask(1, host()));
    outside
        .arrived()
        .answer(&wire::GetCatalogueResponse::default());
    assert!(matches!(outside.came(), Input::Answer { .. }));
}

fn says(error: wire::Error) -> Status {
    RpcError::Refused(error).into_status()
}

#[test]
fn each_way_a_call_fails_is_read_as_whether_it_may_have_happened() {
    let unreachable = wire::Error::because(ErrorReason::HostUnreachable, "desk is away");
    let lapsed = wire::Error::because(ErrorReason::PaymentRequired, "desk needs the relay");
    let no = wire::Error::new(ErrorCode::PermissionDenied, "not yours");
    let lost = wire::Error::new(ErrorCode::Aborted, "desk stopped answering");
    let turned_down = wire::Error::new(ErrorCode::Unauthenticated, "wrong password");
    let pairing = |error: wire::Error| {
        error.with_detail(&wire::PairingError {
            detail: "the other device went away".to_owned(),
            ..Default::default()
        })
    };
    let mut outside = Outside::new();
    let mut call = 0;
    for (to, status, reads) in [
        (
            host(),
            says(unreachable.clone()),
            Failure::NotSent(NotSent::Unreachable),
        ),
        (
            host(),
            says(lapsed),
            Failure::NotSent(NotSent::Lapsed("desk needs the relay".to_owned())),
        ),
        (
            host(),
            Status::unauthenticated("unpaired"),
            Failure::NotSent(NotSent::Revoked("unpaired".to_owned())),
        ),
        (host(), says(no.clone()), Failure::Refused(no)),
        (
            host(),
            says(lost.clone()),
            Failure::Unsure("desk stopped answering".to_owned()),
        ),
        (
            host(),
            Status::unavailable("stopping"),
            Failure::Unsure("stopping".to_owned()),
        ),
        // Read by this device's daemon from another host for the app.
        (
            profile(),
            says(unreachable.clone()),
            Failure::NotSent(NotSent::Unreachable),
        ),
        // An account's refusal, not a host that stopped trusting this one.
        (
            Address::Installation,
            says(turned_down.clone()),
            Failure::Refused(turned_down),
        ),
        // How a pairing ended keeps its reason, whatever code it came with.
        (
            profile(),
            says(pairing(unreachable.clone())),
            Failure::Refused(pairing(unreachable)),
        ),
        (
            Address::Installation,
            says(pairing(lost.clone())),
            Failure::Refused(pairing(lost)),
        ),
    ] {
        // A call and a stream read the same, whether it fails before it
        // opens or after.
        for at in ["asked", "opening", "open"] {
            call += 1;
            let request = Request::Invite(Box::default());
            let call = CallId(call);
            let to = to.clone();
            outside.carry(match at {
                "asked" => ask(call.0, to),
                _ => Output::Open { call, to, request },
            });
            let arrived = outside.arrived();
            match at {
                "open" => arrived.open().fail(&status),
                _ => arrived.refuse(status.clone()),
            }
            let heard = outside.came();
            assert_eq!(
                heard,
                match at {
                    "asked" => Input::Answer {
                        call,
                        result: Err(reads.clone())
                    },
                    _ => Input::Ended {
                        call,
                        why: Some(reads.clone())
                    },
                },
                "{at}"
            );
        }
    }

    // A connection that breaks under a stream says nothing of its own.
    outside.carry(open(call + 1));
    drop(outside.arrived().open());
    assert!(matches!(
        outside.came(),
        Input::Ended {
            why: Some(Failure::Unsure(_)),
            ..
        }
    ));

    // A profile this device does not have.
    outside.carry(ask(call + 2, Address::Profile(b"another".to_vec())));
    let Input::Answer {
        result: Err(Failure::Refused(error)),
        ..
    } = outside.came()
    else {
        panic!("there is no such profile");
    };
    assert_eq!(error.code(), ErrorCode::NotFound);
}
