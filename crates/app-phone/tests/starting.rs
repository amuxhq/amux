//! Starting an agent from a phone, whose page has no message: the person
//! writes to it in its chat.

use app_core::composer::ComposerAct;
use app_core::kit::{ChatId, Kind};
use app_core::{Act, FieldId, Tool};
use app_phone::PhonePage;

use crate::support::{Pocket, on_each_phone};

/// New Agent will begin in `api` on the computer.
fn begins_in_api(p: &mut Pocket) {
    p.studio.write("api/.git/HEAD", "ref: refs/heads/main\n");
    p.studio.agent_in("api-first", "~/api");
    p.w.settle();
}

/// New Agent will begin in `api` on the computer, which is gone by the time
/// an agent is started there.
fn its_folder_goes(p: &mut Pocket) {
    begins_in_api(p);
    let home = p.studio.home();
    std::fs::rename(home.join("api"), home.join("api-moved")).unwrap();
}

fn folder_returns(p: &Pocket) {
    let home = p.studio.home();
    std::fs::rename(home.join("api-moved"), home.join("api")).unwrap();
}

/// The chat on top, of the agent just started.
fn started(p: &Pocket) -> ChatId {
    let top = p.stack().pop();
    let chat = top.as_ref().and_then(PhonePage::chat);
    chat.expect("the new agent's chat is on top").clone()
}

fn written(p: &Pocket, chat: &ChatId) -> String {
    p.app.written(&FieldId::Message(chat.clone())).text
}

fn takes_keys(p: &Pocket, chat: &ChatId) -> bool {
    let keys = p.frame().keys.as_ref();
    keys.is_some_and(|keys| keys.field == FieldId::Message(chat.clone()))
}

#[test]
fn every_agent_starts_with_nothing_written_and_takes_a_message_after() {
    on_each_phone(|mut p| {
        begins_in_api(&mut p);
        p.new_agent();
        let page = p.app.screen().pages.new_agent.as_ref().unwrap();
        let offered: Vec<_> = page.agents.iter().map(|it| it.name.clone()).collect();
        assert!(offered.len() > 1, "{offered:?}");
        p.back();
        for name in offered {
            p.new_agent();
            let page = p.app.screen().pages.new_agent.as_ref().unwrap();
            let mut agents = page.agents.iter();
            let pick = agents.find(|it| it.name == name).unwrap().pick.clone();
            p.app.press(&pick);
            p.w.settle();
            p.start();

            let chat = started(&p);
            assert!(takes_keys(&p, &chat), "{name}");
            p.open_over(PhonePage::Tool(chat.clone(), Tool::Review));
            p.back();
            assert!(!takes_keys(&p, &chat), "{name}: once, and not on return");
            assert_eq!(written(&p, &chat), "", "{name}");
            p.app
                .type_into(&FieldId::Message(chat.clone()), "fix the login");
            p.w.settle();
            p.go(Act::Composer(chat.clone(), ComposerAct::Send));
            assert_eq!(written(&p, &chat), "", "{name}");
            assert_eq!(p.frame().not_made, None, "{name}");
            p.back();
        }
    });
}

#[test]
fn a_refused_start_brings_new_agent_back() {
    on_each_phone(|mut p| {
        its_folder_goes(&mut p);
        p.new_agent();
        p.start();
        assert!(p.on_new_agent());
        let page = p.app.screen().pages.new_agent.as_ref().unwrap();
        assert!(page.why.is_some(), "it is said on the page");
        let chats = p.stack().into_iter().filter(|page| page.chat().is_some());
        assert_eq!(chats.count(), 0);
        assert_eq!(p.frame().not_made, None, "it is said on the page");
    });
}

#[test]
fn words_typed_while_a_refused_start_was_on_its_way_wait_for_the_next_agent() {
    on_each_phone(|mut p| {
        let other = p.agent("other");
        its_folder_goes(&mut p);
        let made = p.w.hold_request(&p.app, Kind::CreateAgent, p.studio);
        p.new_agent();
        p.start();
        let chat = started(&p);
        p.app.type_into(&FieldId::Message(chat), "fix the login");
        p.w.settle();
        p.tap_notice(&p.chat(&other), None);
        p.w.release(made);
        p.w.settle();
        assert_eq!(p.stack(), [PhonePage::Chat(p.chat(&other))]);
        let told = p.frame().not_made.clone().expect("it is said");
        assert_eq!(told.begins, "fix the login");

        folder_returns(&p);
        p.new_agent();
        p.start();
        let chat = started(&p);
        assert_eq!(written(&p, &chat), "fix the login", "not sent for them");
    });
}

#[test]
fn words_on_their_way_to_an_agent_outlive_the_app() {
    on_each_phone(|mut p| {
        begins_in_api(&mut p);
        let _made = p.w.hold_request(&p.app, Kind::CreateAgent, p.studio);
        p.new_agent();
        p.start();
        let chat = started(&p);
        p.app
            .type_into(&FieldId::Message(chat.clone()), "fix the login");
        p.w.advance(1000);
        p.w.settle();
        let mut p = p.killed();
        p.tap_notice(&chat, None);
        assert_eq!(written(&p, &chat), "fix the login");
    });
}
