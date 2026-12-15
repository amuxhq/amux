//! Starting, leaving, coming back, and going between places.

use app_core::fleet::FleetAct;
use app_core::{Gone, Page};
use app_term::{Code, Keys, Notice, TermConfig};
use app_world::World;

use crate::support::{Term, at_home, in_a_chat};

#[test]
fn amux_opens_on_the_list_of_agents_never_the_last_chat() {
    let (term, _) = in_a_chat();
    let term = term.again();
    assert!(term.at_home());
    assert_eq!(term.names(), ["fix-login"]);
    assert_eq!(*term.keys(), Keys::List);
}

#[test]
fn an_agent_asked_for_as_amux_starts_opens_once_it_is_listed() {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let agent = here.agent("fix-login");
    let config = TermConfig {
        open: Some(agent.agent.clone()),
        ..TermConfig::default()
    };
    let term = Term::with(w, here, config);
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
    assert_eq!(
        term.typing(),
        Some(term.message()),
        "its composer has the keys"
    );
}

#[test]
fn the_leader_then_d_leaves_amux() {
    let (mut term, _) = in_a_chat();
    term.chord('d');
    assert!(term.ended());
}

#[test]
fn a_message_left_in_a_chat_is_there_when_it_opens_again() {
    let (mut term, agent) = in_a_chat();
    term.type_words("half a thought");
    term.chord('s');
    assert!(term.at_home());
    term.open(&agent);
    assert_eq!(term.written(&term.message()), "half a thought");
}

#[test]
fn a_message_half_written_outlives_amux_closing_any_way() {
    let (mut term, agent) = in_a_chat();
    term.type_words("half a thought");
    // Nothing was done to leave: the window was closed.
    term.w.advance(1_000);
    let mut term = term.again();
    term.open(&agent);
    assert_eq!(term.written(&term.message()), "half a thought");
}

#[test]
fn the_leader_then_s_goes_home_and_the_agent_goes_on() {
    let (mut term, agent) = in_a_chat();
    term.here.say(&agent, "go on working");
    term.w.settle();
    term.chord('s');
    assert!(term.at_home());
    assert_eq!(term.highlighted(), Some(agent));
}

#[test]
fn a_new_agent_like_this_one_is_set_up_from_a_chat() {
    let (mut term, _) = in_a_chat();
    term.chord('n');
    assert_eq!(term.frame().at, app_term::At::NewAgent);
    let page = term
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("the page");
    assert!(
        page.devices
            .iter()
            .any(|device| device.chosen && device.here)
    );
    assert!(matches!(
        term.typing(),
        Some(app_core::FieldId::NewAgent(_))
    ));
}

#[test]
fn settings_opened_from_a_chat_go_back_to_it() {
    let (mut term, agent) = in_a_chat();
    term.chord(app_term::SETTINGS_KEY);
    assert_eq!(term.on_page(), Some(Page::Settings));
    term.code(Code::Esc);
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
    term.chord(app_term::USAGE_KEY);
    assert_eq!(term.on_page(), Some(Page::Usage));
    term.code(Code::Esc);
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
}

#[test]
fn settings_opened_from_home_go_back_home() {
    let mut term = at_home();
    term.press(app_term::SETTINGS_KEY);
    assert_eq!(term.on_page(), Some(Page::Settings));
    term.code(Code::Esc);
    assert!(term.at_home());
}

#[test]
fn a_chat_whose_agent_is_deleted_elsewhere_closes_saying_so() {
    let (mut term, agent) = in_a_chat();
    term.here.delete(&agent);
    term.w.settle();
    assert!(term.at_home());
    let gone = term.frame().notice.clone();
    assert!(
        matches!(&gone, Some(Notice::Gone { why: Gone::Deleted, name, .. }) if !name.is_empty()),
        "{gone:?}"
    );
    term.w.advance(5_000);
    assert_eq!(term.frame().notice, None, "it is said for a while");
}

#[test]
fn keys_typed_into_a_chat_that_closes_under_the_person_reach_no_other_agent() {
    let mut term = at_home();
    let other = term.agent("other");
    let agent = term.agent("fix-login");
    term.open(&agent);
    term.type_words("sett");
    term.here.delete(&agent);
    term.w.settle();
    assert_eq!(*term.keys(), Keys::Held);
    term.fleet(FleetAct::Highlight(Some(other.clone())));
    // The rest of the word, and the Enter that would have sent it.
    for c in "le x".chars() {
        term.w.advance(100);
        term.press(c);
    }
    term.w.advance(100);
    term.code(Code::Enter);
    assert!(
        term.at_home() && term.question().is_none(),
        "nothing was settled or opened"
    );
    term.w.advance(499);
    assert_eq!(*term.keys(), Keys::Held);
    term.w.advance(1);
    assert_eq!(
        *term.keys(),
        Keys::List,
        "once they stop, home has the keys"
    );
}

#[test]
fn settling_the_chats_agent_from_elsewhere_keeps_the_chat() {
    let (mut term, agent) = in_a_chat();
    term.here.say(&agent, "work");
    term.w.settle();
    // Only settling from here goes back to the list.
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
}

#[test]
fn a_chat_opens_at_once_and_the_last_one_opened_is_the_one_that_shows() {
    let mut term = at_home();
    let first = term.agent("fix-login");
    let second = term.agent("write-docs");
    // Both rows clicked before anything settles: the second is pressed
    // while the first is still on its way.
    let opens: Vec<_> = [&first, &second]
        .into_iter()
        .map(|agent| {
            let row = term
                .rows()
                .into_iter()
                .find(|row| row.row.card.agent == *agent);
            row.and_then(|row| row.menu.open.ready().cloned()).unwrap()
        })
        .collect();
    for open in opens {
        term.app.press_stale(app_term::TermIntent::Act(open));
    }
    term.w.settle();
    assert_eq!(term.chat(), Some(term.chat_of(&second)));
}

#[test]
fn a_refused_start_brings_back_its_page_and_holds_the_keys_a_moment() {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let folder = here.home().join("api");
    std::fs::create_dir_all(&folder).unwrap();
    let config = TermConfig {
        manner: app_term::manner(Some(folder.to_string_lossy().into_owned())),
        ..TermConfig::default()
    };
    let mut term = Term::with(w, here, config);
    term.go(app_term::Go::NewAgent);
    term.type_words("fix the login");
    let page = term.typing().expect("the message has the keys");
    std::fs::rename(&folder, here.home().join("api-moved")).unwrap();
    term.code(Code::Enter);
    assert_eq!(term.frame().at, app_term::At::NewAgent);
    assert_eq!(
        *term.keys(),
        Keys::Held,
        "an Enter meant for the chat starts nothing"
    );
    term.w.advance(500);
    assert_eq!(term.typing(), Some(page.clone()));
    assert!(term.written(&page).starts_with("fix the login"));
}
