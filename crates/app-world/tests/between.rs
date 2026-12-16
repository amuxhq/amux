//! What may happen between an app asking and hearing: a call held, an
//! answer lost, a link cut, a daemon started again.

use app_core::FieldId;
use app_core::kit::{Failure, Kind, NotSent};
use app_desk::{DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, World};
use ui_state::AgentKey;

use crate::chat::read;
use crate::probe::{Probe, answer, ask, host, says, sends};

/// Two devices that trust each other, and an agent on the first.
fn two(seed: u64) -> (World, Machine, Machine, AgentKey) {
    let mut w = World::new(seed);
    let (studio, pocket) = (w.machine("studio"), w.machine("pocket"));
    w.pair(studio, pocket);
    let a = studio.agent("fix-login");
    w.settle();
    (w, studio, pocket, a)
}

fn opens(w: &mut World, on: Machine, agent: &AgentKey) -> TestApp<DeskCore> {
    let mut app = w.attach::<DeskCore>(on);
    app.press_stale(DeskIntent::OpenChat(on.chat(agent)));
    w.settle();
    app
}

fn write(app: &mut TestApp<DeskCore>, on: Machine, agent: &AgentKey, text: &str) {
    app.type_into(&FieldId::Message(on.chat(agent)), text);
    let send = app
        .screen()
        .chats
        .values()
        .next()
        .unwrap()
        .composer
        .send
        .clone();
    app.press(&send);
}

#[test]
fn a_reply_on_one_device_shows_on_the_other() {
    let (mut w, studio, pocket, a) = two(3);
    let desk = opens(&mut w, studio, &a);
    let mut phone = opens(&mut w, pocket, &a);

    write(&mut phone, pocket, &a, "fix the login");
    w.settle();
    studio.agent_says(&a, "fixed");
    w.settle();

    assert_eq!(read(&phone), ["> fix the login", "fixed"]);
    assert_eq!(read(&desk), read(&phone));
    assert_eq!(studio.prompts_of(&a), ["fix the login"]);
}

#[test]
fn a_held_message_reaches_the_agent_only_once_it_is_let_go() {
    let (mut w, studio, pocket, a) = two(5);
    let mut phone = opens(&mut w, pocket, &a);

    let held = w.hold_request(&phone, Kind::SendInput, &a);
    write(&mut phone, pocket, &a, "hello");
    w.until_held(&held);
    w.settle();
    assert_eq!(studio.prompts_of(&a), [""; 0]);

    w.release(held);
    w.settle();
    assert_eq!(studio.prompts_of(&a), ["hello"]);
    assert_eq!(read(&phone), ["> hello"]);
}

#[test]
fn an_answer_lost_leaves_the_app_unsure_of_what_the_host_has_done() {
    let (mut w, studio, pocket, a) = two(7);
    let mut app = w.attach::<Probe>(pocket);

    let held = w.hold_reply(&app, Kind::SendInput, &a);
    let call = sends(&mut app, host(pocket, &a), says(&a, "hello"));
    w.until_held(&held);
    w.settle();
    assert_eq!(studio.prompts_of(&a), ["hello"], "the host has done it");
    assert!(answer::<wire::SendInputRequest>(&app, call).is_none());

    w.lose(held);
    w.settle();
    let heard = answer::<wire::SendInputRequest>(&app, call);
    assert!(matches!(heard, Some(Err(Failure::Unsure(_)))), "{heard:?}");
    assert_eq!(studio.prompts_of(&a), ["hello"]);
}

#[test]
fn a_request_lost_never_reaches_the_host() {
    let (mut w, studio, pocket, a) = two(7);
    let mut app = w.attach::<Probe>(pocket);

    let held = w.hold_request(&app, Kind::SendInput, &a);
    let call = sends(&mut app, host(pocket, &a), says(&a, "hello"));
    w.until_held(&held);
    w.lose(held);
    w.settle();

    let heard = answer::<wire::SendInputRequest>(&app, call);
    assert!(matches!(heard, Some(Err(Failure::Unsure(_)))), "{heard:?}");
    assert_eq!(studio.prompts_of(&a), [""; 0]);
}

#[test]
fn nothing_crosses_a_cut_link_until_it_is_mended() {
    let (mut w, studio, pocket, a) = two(11);
    let mut phone = opens(&mut w, pocket, &a);
    let mut app = w.attach::<Probe>(pocket);

    w.cut(studio, pocket);
    let heard = ask(&mut w, &mut app, host(pocket, &a), says(&a, "hello"));
    assert_eq!(heard, Err(Failure::NotSent(NotSent::Unreachable)));
    studio.agent_says(&a, "done here");
    w.advance(1_000);
    assert_eq!(studio.prompts_of(&a), [""; 0]);
    assert_eq!(read(&phone), [""; 0]);

    w.mend(studio, pocket);
    w.advance(60_000);
    assert_eq!(read(&phone), ["done here"]);
    write(&mut phone, pocket, &a, "thanks");
    w.settle();
    assert_eq!(studio.prompts_of(&a), ["thanks"]);
}

#[test]
fn a_chat_comes_back_after_its_daemon_is_started_again() {
    let mut w = World::new(13);
    let studio = w.machine("studio");
    let a = studio.agent("fix-login");
    let mut desk = opens(&mut w, studio, &a);
    write(&mut desk, studio, &a, "hello");
    w.settle();

    w.restart_daemon(studio);
    studio.agent_says(&a, "still here");
    w.advance(10_000);
    assert_eq!(read(&desk), ["> hello", "still here"]);

    write(&mut desk, studio, &a, "good");
    w.settle();
    assert_eq!(studio.prompts_of(&a), ["hello", "good"]);
}

#[test]
fn an_app_opened_again_reads_what_its_device_holds() {
    let mut w = World::new(17);
    let studio = w.machine("studio");
    let a = studio.agent("fix-login");
    let mut desk = opens(&mut w, studio, &a);
    write(&mut desk, studio, &a, "hello");
    w.settle();

    let mut desk = w.relaunch(desk);
    assert!(desk.screen().chats.is_empty());
    desk.press_stale(DeskIntent::OpenChat(studio.chat(&a)));
    w.settle();
    assert_eq!(read(&desk), ["> hello"]);
}

#[test]
fn one_seed_tells_one_story_and_another_seed_another() {
    let story = |seed| {
        let (mut w, studio, pocket, a) = two(seed);
        let _desk = opens(&mut w, studio, &a);
        let mut phone = opens(&mut w, pocket, &a);
        write(&mut phone, pocket, &a, "hello");
        studio.agent_says(&a, "hi");
        w.settle();
        w.story()
    };
    let (first, again) = (story(19), story(19));
    for (first, again) in first.iter().zip(&again) {
        assert_eq!(first, again);
    }
    assert_eq!(first.len(), again.len());
    assert_ne!(story(19), story(20));
}
