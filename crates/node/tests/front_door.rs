//! The installation's front door and a profile's administration, called in
//! process as their sockets serve them: what an answer to an ask must name,
//! and what a rename and a delete change.

use std::sync::Arc;

use support::synthetic::*;
use support::*;
use tonic::Request;
use wire::installation_service_server::InstallationService as _;
use wire::{CreateProfileRequest, DeleteProfileRequest, RenameProfileRequest};

use crate::support;

/// An answer names the ask it is for and the profile that was asked. One
/// for an ask nobody is making, which may have ended as the person
/// answered, says it is over.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_names_an_ask_that_still_waits() {
    use wire::answer_ask_request::Answer;
    let install = Install::new();
    let daemon = install.start("boot-1", quiet_launch()).await;
    let door = daemon.front_door();
    let answer = |profile_id: Vec<u8>, token: Vec<u8>, answer: Option<Answer>| {
        let request = wire::AnswerAskRequest {
            profile_id,
            token,
            answer,
        };
        let door = door.clone();
        async move {
            door.answer_ask(Request::new(request))
                .await
                .expect_err("nothing is asking")
        }
    };
    let yes = || Some(Answer::Pair(wire::PairYes { introduce: false }));
    let own = install.profile.as_bytes().to_vec();
    for token in [Vec::new(), vec![7; 16]] {
        let over = answer(own.clone(), token, yes()).await;
        let error =
            <wire::Error as prost::Message>::decode(over.details()).expect("a typed refusal");
        let why: wire::PairingError = error.detail().expect("why not");
        assert_eq!(why.reason(), wire::pairing_error::Reason::Withdrawn);
    }
    let unsaid = answer(own, vec![7; 16], None).await;
    assert_eq!(unsaid.code(), tonic::Code::InvalidArgument);
    let nobodys = answer(vec![9; 16], vec![7; 16], yes()).await;
    assert_eq!(nobodys.code(), tonic::Code::NotFound);

    // A profile id is its sixteen bytes; text is the CLI's to parse.
    let named_as_text = daemon
        .front_door()
        .delete_profile(Request::new(DeleteProfileRequest {
            profile_id: install.profile.to_string().into_bytes(),
        }))
        .await
        .expect_err("a profile id in its text form");
    assert_eq!(named_as_text.code(), tonic::Code::InvalidArgument);

    daemon.shutdown().await.unwrap();
}

/// A rename changes the label the profile is listed under, and a delete
/// takes it out of the list.
#[tokio::test(flavor = "multi_thread")]
async fn rename_and_delete_change_the_listed_profile() {
    let install = Install::new();
    let daemon = install.start("boot-1", quiet_launch()).await;
    let door = daemon.front_door();
    let created = door
        .create_profile(Request::new(CreateProfileRequest {
            label: Some("spare".to_owned()),
        }))
        .await
        .unwrap()
        .into_inner()
        .profile
        .unwrap();
    let listed = || {
        let door = door.clone();
        let id = created.id.clone();
        async move {
            door.list_profiles(Request::new(wire::ListProfilesRequest {}))
                .await
                .unwrap()
                .into_inner()
                .profiles
                .into_iter()
                .find(|profile| profile.id == id)
        }
    };

    let renamed = door
        .rename_profile(Request::new(RenameProfileRequest {
            profile_id: created.id.clone(),
            name: "kept".to_owned(),
        }))
        .await
        .unwrap()
        .into_inner()
        .profile
        .unwrap();
    assert_eq!(renamed.label, "kept");
    let after = listed().await.expect("the profile is still listed");
    assert_eq!(after.label, "kept", "the list shows the new label");

    door.delete_profile(Request::new(DeleteProfileRequest {
        profile_id: created.id.clone(),
    }))
    .await
    .unwrap();
    assert!(listed().await.is_none(), "the profile is gone");

    drop(door);
    daemon.shutdown().await.unwrap();
}

/// Removing a profile ends the dumps its core asked for, as a shutdown
/// does: one still waiting for the core is let go within its time and
/// does not hold the profile's runtime, and its store, past the removal.
#[tokio::test(flavor = "multi_thread")]
async fn removing_a_profile_ends_a_dump_still_in_flight() {
    let install = Install::new();
    // Every step is over its budget, and every one asks for a dump.
    let launch = node::Launch {
        step_budget: daemon_core::StepBudget { micros: 0 },
        dump_interval_ms: 0,
        over_budget_dump_interval_ms: 0,
        ..quiet_launch()
    };
    let daemon = install.start("boot-1", launch).await;
    let door = daemon.front_door();
    let created = door
        .create_profile(Request::new(CreateProfileRequest {
            label: Some("spare".to_owned()),
        }))
        .await
        .unwrap()
        .into_inner()
        .profile
        .unwrap();
    let id: node::ProfileId = uuid::Uuid::from_slice(&created.id).unwrap();
    let runtime = daemon.profile(id).expect("the new profile runs").clone();

    // A step between two holds of the core: the dumps it asks for wait for
    // the core's part behind the second.
    let (release_first, first) = std::sync::mpsc::channel::<()>();
    let (release_second, second) = std::sync::mpsc::channel::<()>();
    let mut held = Box::pin(runtime.read_store(move |_| first.recv().is_ok()));
    assert!(poll_once(&mut held).await.is_pending());
    runtime.mark_exiting(uuid::Uuid::new_v4());
    let mut holding = Box::pin(runtime.read_store(move |_| second.recv().is_ok()));
    assert!(poll_once(&mut holding).await.is_pending());
    release_first.send(()).unwrap();
    assert!(held.await.unwrap());
    let reports = install.data_dir.join(node::REPORTS);
    until("a dump under way", || {
        let partial = std::fs::read_dir(&reports)
            .into_iter()
            .flatten()
            .any(|entry| {
                entry.is_ok_and(|entry| entry.file_name().to_string_lossy().starts_with(".dump-"))
            });
        async move { partial.then_some(()).ok_or("no dump started yet") }
    })
    .await
    .unwrap();

    // The removal lets the dump go, then waits for the store to close
    // before it removes the files, which this test's handle and hold
    // still keep open.
    let gone = Arc::downgrade(&runtime);
    let removing = daemon.front_door();
    let profile_id = created.id.clone();
    let removal = tokio::spawn(async move {
        removing
            .delete_profile(Request::new(DeleteProfileRequest { profile_id }))
            .await
    });
    // The removal holds nothing of the runtime, and no dump does: this
    // test's handle is the last.
    until("the dump let go of the runtime", || {
        let count = Arc::strong_count(&runtime);
        async move { (count == 1).then_some(()).ok_or(count) }
    })
    .await
    .expect("a dump in flight holds the removed profile's runtime");
    release_second.send(()).unwrap();
    assert!(holding.await.unwrap());
    drop(runtime);
    removal.await.unwrap().unwrap();
    assert!(gone.upgrade().is_none(), "the runtime is gone");
    assert!(
        !install
            .data_dir
            .join("profiles")
            .join(id.to_string())
            .exists(),
        "the profile's files are gone"
    );
    drop(door);
    daemon.shutdown().await.unwrap();
}

/// Polls a future once, as far as it gets before it waits.
async fn poll_once<F: std::future::Future + Unpin>(future: &mut F) -> std::task::Poll<F::Output> {
    std::future::poll_fn(|cx| std::task::Poll::Ready(std::pin::Pin::new(&mut *future).poll(cx)))
        .await
}
