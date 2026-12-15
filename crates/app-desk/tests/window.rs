//! Where the person is in the window: what is in the middle of it, going
//! back and forward, the parts of the window and the profiles, and the
//! window itself.

use app_core::accounts::AccountsAct;
use app_core::devices::DevicesAct;
use app_core::fleet::FleetAct;
use app_core::kit::Offer;
use app_core::{Act, FieldId, Page, Why};
use app_desk::{DeskIntent, Rail, Way, WindowAct};
use wire::ByteKey;

use crate::support::{Home, at_home, home_from_afar};

impl Home {
    fn go_back(&mut self) {
        self.go(DeskIntent::Go(Way::Back));
    }

    fn go_forward(&mut self) {
        self.go(DeskIntent::Go(Way::Forward));
    }

    fn new_agent(&mut self) {
        self.go(DeskIntent::OpenPage(Page::NewAgent));
    }
}

#[test]
fn the_app_opens_on_the_new_agent_page_never_on_the_last_chat() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    assert_eq!(home.centre(), Some(agent));
    home.app = home.w.relaunch(home.app);
    home.app
        .press_stale(Act::Accounts(AccountsAct::Switch(ByteKey(
            home.here.profile(),
        ))));
    home.w.settle();
    assert_eq!(home.centre(), None);
    assert!(home.on_new_agent_page());
}

#[test]
fn the_last_agent_picked_is_the_one_that_shows() {
    let mut home = home_from_afar();
    let slow = home.agent("slow");
    let quick = home.agent("quick");
    let open = |home: &Home, agent| home.row(agent).menu.open.clone();
    let (first, then) = (open(&home, &slow), open(&home, &quick));
    home.app.press(&first);
    home.app.press(&then);
    home.w.settle();
    assert_eq!(home.centre(), Some(quick.clone()));
    let open: Vec<_> = home
        .app
        .screen()
        .chats
        .keys()
        .map(|chat| chat.agent.clone())
        .collect();
    assert_eq!(open, [quick]);
}

#[test]
fn back_and_forward_go_through_the_chats_and_the_new_agent_page() {
    let mut home = at_home();
    let one = home.agent("one");
    let two = home.agent("two");
    home.open(&one);
    home.new_agent();
    home.open(&two);
    home.go_back();
    assert!(home.on_new_agent_page());
    home.go_back();
    assert_eq!(home.centre(), Some(one.clone()));
    home.go_forward();
    home.go_forward();
    assert_eq!(home.centre(), Some(two));
    assert!(matches!(
        home.frame().menu.forward,
        Offer::Disabled(Why::NowhereToGo)
    ));
}

#[test]
fn picking_somewhere_new_after_going_back_leaves_nothing_ahead() {
    let mut home = at_home();
    let one = home.agent("one");
    let two = home.agent("two");
    let three = home.agent("three");
    home.open(&one);
    home.open(&two);
    home.go_back();
    home.open(&three);
    assert!(matches!(
        home.frame().menu.forward,
        Offer::Disabled(Why::NowhereToGo)
    ));
    home.go_back();
    assert_eq!(home.centre(), Some(one));
}

#[test]
fn back_remembers_fifty_places() {
    let mut home = at_home();
    let one = home.agent("one");
    let two = home.agent("two");
    let chats = [home.here.chat(&one), home.here.chat(&two)];
    for at in 0..60 {
        home.app
            .press_stale(DeskIntent::OpenChat(chats[at % 2].clone()));
    }
    home.w.settle();
    for _ in 0..50 {
        let back = home.frame().menu.back.clone();
        home.press_desk(&back);
    }
    assert!(matches!(
        home.frame().menu.back,
        Offer::Disabled(Why::NowhereToGo)
    ));
}

#[test]
fn back_passes_over_deleted_agents_and_is_off_with_none_left() {
    let mut home = at_home();
    let gone = home.agent("gone");
    let also = home.agent("also-gone");
    let stays = home.agent("stays");
    home.open(&gone);
    home.open(&stays);
    home.open(&also);
    home.open(&stays);
    home.studio.delete(&gone);
    home.studio.delete(&also);
    home.w.settle();
    // Behind is also-gone, stays, gone and the New Agent page: only the
    // page is left to go to.
    home.go_back();
    assert!(home.on_new_agent_page());
    assert!(matches!(
        home.frame().menu.back,
        Offer::Disabled(Why::NowhereToGo)
    ));
}

#[test]
fn deleting_the_open_agent_here_leads_to_the_new_agent_page_and_never_back() {
    let mut home = at_home();
    let other = home.agent("other");
    let agent = home.agent("fix-login");
    home.open(&other);
    home.open(&agent);
    home.act(FleetAct::Settle(agent.clone()));
    home.act(FleetAct::Delete(agent.clone()));
    let yes = match &home.around().question {
        Some(app_core::fleet::AgentQuestion::Delete { delete, .. }) => delete.clone(),
        asked => panic!("not asked to delete: {asked:?}"),
    };
    home.press(&yes);
    assert!(home.on_new_agent_page());
    home.go_back();
    assert_eq!(home.centre(), Some(other));
}

#[test]
fn devices_and_back_finds_the_same_chat_with_its_words() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let message = FieldId::Message(home.here.chat(&agent));
    home.app.write_over(&message, "half a thought");
    home.go(DeskIntent::OpenPage(Page::Devices));
    assert!(
        home.app.screen().chats.is_empty(),
        "the chat is not on screen"
    );
    assert_eq!(home.frame().rail, Rail::Devices);
    home.go(DeskIntent::OpenPage(Page::Fleet));
    assert_eq!(home.centre(), Some(agent));
    assert_eq!(home.app.written(&message).text, "half a thought");
}

#[test]
fn another_profile_has_its_own_place_and_the_first_is_kept_behind_the_new_agent_page() {
    let mut home = at_home();
    let mine = home.agent("mine");
    let work = home.here.add_profile("work");
    let theirs = work.agent("theirs");
    home.open(&mine);
    let switch =
        |to: &app_world::Machine| Act::Accounts(AccountsAct::Switch(ByteKey(to.profile())));
    home.app.press_stale(switch(&work));
    home.w.settle();
    assert!(home.on_new_agent_page());
    assert!(
        matches!(home.frame().menu.back, Offer::Disabled(Why::NowhereToGo)),
        "never to another's agents"
    );
    home.go(DeskIntent::OpenChat(work.chat(&theirs)));
    let back = switch(&home.here);
    home.app.press_stale(back);
    home.w.settle();
    assert!(home.on_new_agent_page());
    home.go_back();
    assert_eq!(home.centre(), Some(mine));
}

#[test]
fn closing_the_window_keeps_everything_and_it_comes_back_where_it_was() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let message = FieldId::Message(home.here.chat(&agent));
    home.app.write_over(&message, "half a thought");
    let close = home.frame().windows.close.clone();
    home.press_desk(&close);
    assert!(!home.frame().windows.main);
    assert!(home.app.screen().chats.is_empty());
    home.works(&agent);
    home.go(DeskIntent::Window(WindowAct::Show));
    assert_eq!(home.centre(), Some(agent.clone()));
    assert_eq!(home.app.written(&message).text, "half a thought");
    assert_eq!(
        home.studio.prompts_of(&agent),
        ["go on"],
        "the agent went on"
    );
}

#[test]
fn new_agent_with_the_window_shut_brings_it_back_on_the_page() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.go(DeskIntent::Window(WindowAct::Close));
    let new_agent = home.frame().menu.new_agent.clone();
    home.press_desk(&new_agent);
    assert!(home.frame().windows.main);
    assert!(home.on_new_agent_page());
}

#[test]
fn a_notice_about_another_profiles_agent_opens_that_profile_on_its_chat() {
    let mut home = at_home();
    let mine = home.agent("mine");
    let work = home.here.add_profile("work");
    let theirs = work.agent("theirs");
    home.open(&mine);
    let notice = FleetAct::Notice {
        agent: theirs.clone(),
        terminal: None,
    };
    home.app
        .press_stale(Act::Fleet(ByteKey(work.profile()), notice));
    home.w.settle();
    assert_eq!(home.frame().chat, Some(work.chat(&theirs)));
    let front = home
        .app
        .screen()
        .pages
        .account
        .as_ref()
        .map(|it| it.account.profile.0.clone());
    assert_eq!(front, Some(work.profile()));
}

#[test]
fn a_devices_files_stand_over_its_page_until_they_are_closed() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let (profile, host) = (ByteKey(home.here.profile()), ByteKey(home.studio.host_id()));
    home.go(DeskIntent::Act(Act::Devices(
        profile,
        DevicesAct::Files(host),
    )));
    assert_eq!(home.frame().rail, Rail::Devices);
    let device = home
        .frame()
        .device
        .clone()
        .expect("its files are over the page");
    assert!(home.app.screen().files.contains_key(&device.of));
    home.go(DeskIntent::OpenPage(Page::Fleet));
    assert_eq!(home.frame().device, None);
    assert_eq!(home.centre(), Some(agent));
    home.go(DeskIntent::OpenPage(Page::Devices));
    assert_eq!(
        home.frame().device.as_ref().map(|it| &it.of),
        Some(&device.of)
    );
    home.press_desk(&device.close);
    assert_eq!(home.frame().device, None);
    assert_eq!(home.frame().rail, Rail::Devices);
}
