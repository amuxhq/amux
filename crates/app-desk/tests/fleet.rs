//! The list of agents: who is in it, in what order, and what it says.

use app_core::accounts::AccountsAct;
use app_core::fleet::{FleetAct, NoAgents, Walk};
use app_core::kit::HostNews;
use app_core::{
    Act, FieldId, FleetOnly, LastStep, Offer, Page, RowState, SecondLine, SectionKind, Why,
};
use app_desk::{DeskIntent, SidebarAct};
use app_world::{Step, World};
use ui_state::{AgentKey, ExitCause};
use wire::ByteKey;

use crate::support::{
    Home, around, asks_first, at_home, home_from_afar, list, names, row, text, tool,
};

/// One pinned, one that asks, one idle, one at work and one settled, the
/// pinned one at work too.
struct Five {
    home: Home,
    asks: AgentKey,
    idle: AgentKey,
    works: AgentKey,
}

fn five() -> Five {
    let mut home = at_home();
    let settled = home.agent("settled");
    let works = home.agent("works");
    let idle = home.agent("idle");
    let asks = home.agent("asks");
    let pinned = home.agent("pinned");
    home.act(FleetAct::Settle(settled.clone()));
    home.act(FleetAct::Pin(pinned.clone()));
    home.asks(&asks);
    home.works(&works);
    home.works(&pinned);
    Five {
        home,
        asks,
        idle,
        works,
    }
}

fn unfold(home: &mut Home, section: SectionKind) {
    home.act(FleetAct::Fold {
        section,
        folded: false,
    });
}

/// The sections with how many agents each holds, and whether it is folded.
fn sections(home: &Home) -> Vec<(SectionKind, u32, bool)> {
    let sections = home.list().sections.iter();
    sections
        .map(|section| (section.kind, section.count, section.folded))
        .collect()
}

#[test]
fn pinned_agents_lead_then_those_that_need_you_the_idle_and_those_at_work() {
    let Five { mut home, .. } = five();
    assert_eq!(home.names(), ["pinned", "asks", "idle", "works"]);
    assert_eq!(
        sections(&home),
        [
            (SectionKind::Pinned, 1, false),
            (SectionKind::NeedsYou, 1, false),
            (SectionKind::Live, 1, false),
            (SectionKind::Working, 1, false),
            (SectionKind::Closed, 1, true),
        ],
        "the settled ones are out of the way, and counted"
    );
    unfold(&mut home, SectionKind::Closed);
    assert_eq!(home.names(), ["pinned", "asks", "idle", "works", "settled"]);
    assert_eq!((home.list().need_you, home.list().working), (1, 2));
}

#[test]
fn no_row_moves_while_agents_stream_and_one_that_stops_does() {
    let mut home = at_home();
    let first = home.agent("first");
    let second = home.agent("second");
    home.works(&first);
    home.works(&second);
    assert_eq!(home.names(), ["second", "first"]);
    home.w.advance(1000);
    home.does(&first, &[text("looking"), tool()]);
    home.w.advance(1000);
    home.does(&second, &[text("looking too"), tool()]);
    assert_eq!(home.names(), ["second", "first"]);
    let step = LastStep {
        words: "Bash".to_owned(),
        code: true,
    };
    assert_eq!(home.row(&first).row.second_line, SecondLine::Step(step));
    home.does(&first, &[Step::TurnEnd]);
    let said = SecondLine::LastSaid("looking".to_owned());
    assert_eq!(home.row(&first).row.second_line, said);
    assert_eq!(home.names(), ["first", "second"], "it waits for nobody now");
}

#[test]
fn a_pinned_agent_keeps_its_place_whatever_it_does() {
    let mut home = at_home();
    let older = home.agent("older");
    let newer = home.agent("newer");
    home.agent("other");
    home.act(FleetAct::Pin(older.clone()));
    home.w.advance(1000);
    home.act(FleetAct::Pin(newer));
    assert_eq!(home.names(), ["newer", "older", "other"]);
    home.works(&older);
    assert_eq!(home.names(), ["newer", "older", "other"]);
    home.does(&older, &[asks_first()]);
    assert_eq!(home.names(), ["newer", "older", "other"]);
    assert_eq!(home.row(&older).row.card.state, RowState::NeedsYou);
}

#[test]
fn an_agent_that_ended_stays_until_it_is_settled() {
    let mut home = at_home();
    let done = home.agent("done");
    let broke = home.agent("broke");
    home.does(&done, &[Step::Exit { code: 0 }]);
    home.works(&broke);
    home.does(&broke, &[Step::Exit { code: 1 }]);
    home.w.advance(24 * 60 * 60 * 1000);
    assert_eq!(home.names(), ["broke", "done"]);
    assert!(matches!(
        home.row(&broke).row.card.state,
        RowState::Exited(ExitCause::Failed(_))
    ));
}

#[test]
fn an_agent_out_of_reach_stays_listed_and_asks_for_nothing() {
    let mut home = home_from_afar();
    let asks = home.agent("asks");
    home.asks(&asks);
    assert_eq!(home.list().need_you, 1);
    home.w.cut(home.studio, home.here);
    assert_eq!(home.names(), ["asks"]);
    assert_eq!(home.row(&asks).row.card.state, RowState::HostOffline);
    assert_eq!((home.list().need_you, home.around().need_you), (0, 0));
    home.w.mend(home.studio, home.here);
    assert_eq!(home.row(&asks).row.card.state, RowState::NeedsYou);
    assert_eq!(home.around().need_you, 1);
}

#[test]
fn an_agent_settled_as_it_asks_is_not_counted_as_needing_you() {
    let mut home = at_home();
    let asks = home.agent("asks");
    home.asks(&asks);
    home.act(FleetAct::Settle(asks.clone()));
    home.act(FleetAct::SettleNow(asks));
    assert_eq!((home.list().need_you, home.list().working), (0, 0));
}

#[test]
fn hiding_a_row_never_hides_that_somebody_waits() {
    let Five { mut home, .. } = five();
    home.search("idle");
    assert_eq!(home.names(), ["idle"]);
    assert_eq!((home.list().need_you, home.around().need_you), (1, 1));
    home.act(FleetAct::ShowAll);
    home.act(FleetAct::Fold {
        section: SectionKind::NeedsYou,
        folded: true,
    });
    assert_eq!(home.names(), ["pinned", "idle", "works"]);
    assert_eq!((home.list().need_you, home.around().need_you), (1, 1));
}

#[test]
fn the_last_rows_stay_while_the_app_finds_its_daemon_again() {
    let mut home = home_from_afar();
    let gone = home.agent("gone");
    let renamed = home.agent("renamed");
    home.w.restart_daemon(home.here);
    assert_eq!(home.names(), ["renamed", "gone"]);
    assert_eq!(home.list().nothing, None);
    home.studio.delete(&gone);
    home.w.advance(60_000);
    assert_eq!(home.names(), ["renamed"]);
    assert_eq!(home.row(&renamed).row.card.state, RowState::Idle);
}

#[test]
fn there_are_no_agents_only_once_that_is_known() {
    let mut home = at_home();
    let mut app = home.w.relaunch(home.app);
    app.press_stale(Act::Accounts(AccountsAct::Switch(ByteKey(
        home.here.profile(),
    ))));
    app.press_stale(DeskIntent::OpenPage(Page::Fleet));
    assert_eq!(list(&app).nothing, Some(NoAgents::Unknown));
    home.w.settle();
    assert_eq!(list(&app).nothing, Some(NoAgents::None { paired: false }));
}

#[test]
fn a_device_that_is_paired_is_known_though_nothing_runs_on_it() {
    let home = home_from_afar();
    let nothing = home.list().nothing;
    assert_eq!(nothing, Some(NoAgents::None { paired: true }));
}

#[test]
fn the_list_is_as_they_left_it_after_a_chat() {
    let Five { mut home, idle, .. } = five();
    home.search("e");
    let was = home.names();
    home.open(&idle);
    home.app.press_stale(DeskIntent::OpenPage(Page::NewAgent));
    home.w.settle();
    assert_eq!(home.names(), was);
    let field = FieldId::AgentSearch(ByteKey(home.here.profile()));
    assert_eq!(
        home.app.written(&field).text,
        "e",
        "and says why it is short"
    );
}

#[test]
fn the_highlight_stays_on_its_agent_as_rows_move() {
    let Five {
        mut home,
        asks,
        idle,
        ..
    } = five();
    home.act(FleetAct::Highlight(Some(idle.clone())));
    home.works(&idle);
    assert_eq!(home.names(), ["pinned", "asks", "idle", "works"]);
    home.act(FleetAct::Highlight(Some(asks.clone())));
    home.act(FleetAct::Pin(asks.clone()));
    assert_eq!(home.names(), ["asks", "pinned", "idle", "works"]);
    assert_eq!(home.list().highlighted, Some(asks));
}

#[test]
fn when_the_highlighted_row_leaves_the_next_one_is_highlighted() {
    let Five {
        mut home,
        works,
        idle,
        ..
    } = five();
    home.act(FleetAct::Highlight(Some(idle.clone())));
    home.act(FleetAct::Settle(idle));
    assert_eq!(home.list().highlighted, Some(works.clone()));
    home.act(FleetAct::Settle(works.clone()));
    home.act(FleetAct::SettleNow(works.clone()));
    assert_eq!(home.names(), ["pinned", "asks"]);
    let last = home.row(&home.list().highlighted.clone().unwrap());
    assert_eq!(last.row.card.name, "asks");
    assert!(home.app.screen().chats.is_empty(), "and nothing is opened");
}

#[test]
fn a_section_stays_folded_as_its_agents_come_and_go() {
    let Five {
        mut home,
        idle,
        works,
        ..
    } = five();
    home.act(FleetAct::Fold {
        section: SectionKind::Working,
        folded: true,
    });
    assert_eq!(home.names(), ["pinned", "asks", "idle"]);
    home.works(&idle);
    assert_eq!(home.names(), ["pinned", "asks"]);
    assert_eq!(sections(&home)[2], (SectionKind::Working, 2, true));
    home.does(&works, &[Step::TurnEnd]);
    assert_eq!(home.names(), ["pinned", "asks", "works"]);
}

#[test]
fn the_agent_they_are_with_is_listed_though_those_at_work_are_folded_away() {
    let mut home = at_home();
    let one = home.agent("one");
    let two = home.agent("two");
    home.open(&one);
    home.works(&one);
    home.works(&two);
    home.act(FleetAct::Fold {
        section: SectionKind::Working,
        folded: true,
    });
    assert_eq!(home.names(), ["one"]);
}

#[test]
fn the_arrows_walk_the_agents_on_screen_in_their_order() {
    let Five { mut home, .. } = five();
    let walked = |home: &mut Home, way| {
        home.act(FleetAct::Walk(way));
        let at = home.list().highlighted.clone().unwrap();
        home.row(&at).row.card.name.clone()
    };
    assert_eq!(walked(&mut home, Walk::Down), "pinned");
    assert_eq!(walked(&mut home, Walk::Down), "asks");
    assert_eq!(walked(&mut home, Walk::Down), "idle");
    assert_eq!(walked(&mut home, Walk::Down), "works");
    assert_eq!(walked(&mut home, Walk::Down), "works", "the last one");
    assert_eq!(walked(&mut home, Walk::Up), "idle");
    home.search("a");
    assert_eq!(
        home.list().highlighted,
        None,
        "what is found is another list"
    );
}

// --- subagents -------------------------------------------------------------

#[test]
fn only_the_agent_that_started_the_others_is_listed() {
    let mut home = at_home();
    let top = home.agent("top");
    home.studio.starts(&top, home.studio, "helper");
    home.w.settle();
    assert_eq!(home.names(), ["top"]);
    assert_eq!(home.row(&top).row.card.members, 2);
}

#[test]
fn a_subagent_that_asks_speaks_through_the_agent_that_started_it() {
    let mut home = at_home();
    let top = home.agent("top");
    let helper = home.studio.starts(&top, home.studio, "helper");
    home.agent("other");
    assert_eq!(home.names(), ["other", "top"]);
    home.asks(&helper);
    assert_eq!(home.names(), ["top", "other"]);
    let row = home.row(&top);
    assert_eq!(row.section, SectionKind::NeedsYou);
    assert!(row.row.member_asks && matches!(row.row.second_line, SecondLine::Said(_)));
}

/// It does not wait for it as it waits for an answer.
#[test]
fn a_subagent_that_wants_a_key_speaks_through_the_agent_that_started_it() {
    let mut home = at_home();
    let top = home.agent("top");
    let one = home.studio.starts(&top, home.studio, "one");
    home.agent("other");
    let waiting = vec![app_world::asked::servers(1)];
    home.studio.approvals(&one, |asked| asked.waiting = waiting);
    home.w.settle();
    let row = home.row(&top);
    assert_eq!(row.section, SectionKind::NeedsYou);
    assert_eq!(row.row.card.state, RowState::NeedsYou);
    assert!(row.row.member_asks);
    let SecondLine::Said(said) = &row.row.second_line else {
        panic!("{:?}", row.row.second_line);
    };
    assert!(matches!(said, wire::Said::KeyWanted { key, .. } if key == "Hetzner key"));
    assert_eq!(home.around().need_you, 1);
    home.studio.approvals(&one, |asked| asked.waiting.clear());
    home.w.settle();
    assert_ne!(home.row(&top).section, SectionKind::NeedsYou);
}

#[test]
fn a_subagent_in_reach_still_asks_while_the_agent_that_started_it_is_away() {
    let mut w = World::new(1);
    let (studio, attic) = (w.machine("studio"), w.machine("attic"));
    let laptop = w.machine("laptop");
    w.pair(studio, attic);
    w.pair(studio, laptop);
    w.pair(attic, laptop);
    let mut home = Home::start(w, studio, laptop);
    let top = home.agent("top");
    let helper = studio.starts(&top, attic, "helper");
    home.w.settle();
    home.w.cut(studio, laptop);
    attic.say(&helper, "go on");
    home.w.settle();
    attic.agent_does(&helper, &[asks_first()]);
    home.w.settle();
    let row = home.row(&top);
    assert_eq!(row.section, SectionKind::NeedsYou);
    assert_eq!(row.row.card.state, RowState::NeedsYou);
    assert_eq!(home.around().need_you, 1);
}

#[test]
fn an_agent_waiting_for_its_subagents_is_neither_at_work_nor_done() {
    let mut home = at_home();
    let top = home.agent("top");
    let helper = home.studio.starts(&top, home.studio, "helper");
    home.works(&helper);
    home.finishes(&top, "waiting for the helper");
    let at = home.row(&top);
    assert_eq!(at.section, SectionKind::Live);
    let said = SecondLine::LastSaid("waiting for the helper".to_owned());
    assert_eq!(at.row.second_line, said);
    assert!(at.row.card.unseen && !at.row.card.done);
}

#[test]
fn subagents_are_listed_themselves_once_the_agent_that_started_them_is_gone() {
    let mut w = World::new(1);
    let (studio, attic) = (w.machine("studio"), w.machine("attic"));
    w.pair(studio, attic);
    let mut home = Home::start(w, studio, studio);
    let top = home.agent("top");
    studio.starts(&top, attic, "helper");
    home.w.settle();
    // Its own device hears of the deletion only once it is back.
    home.w.cut(studio, attic);
    home.studio.delete(&top);
    home.w.settle();
    assert_eq!(home.names(), ["helper"]);
}

// --- search and scopes -----------------------------------------------------

#[test]
fn words_find_an_agent_by_whatever_its_row_says() {
    let mut home = home_from_afar();
    home.studio.write("shop/readme", "");
    home.w.advance(1000);
    let login = home.studio.agent_in("fix-login", "~/shop");
    let other = home.agent("other");
    let helper = home.studio.starts(&other, home.studio, "polish");
    home.w.settle();
    home.does(&helper, &[Step::Exit { code: 7 }]);
    for (words, found) in [
        ("LOGIN", "fix-login"),
        ("Shop", "fix-login"),
        ("polish", "other"),
    ] {
        home.search(words);
        assert_eq!(home.names(), [found], "{words}");
    }
    for words in ["studio", "claude"] {
        home.search(words);
        assert_eq!(home.names().len(), 2, "{words}");
    }
    home.does(&login, &[Step::Exit { code: 7 }]);
    home.search("exit code 7");
    assert!(home.names().contains(&"fix-login".to_owned()));
}

#[test]
fn a_search_finds_settled_agents_and_those_in_a_folded_section() {
    let Five { mut home, .. } = five();
    home.act(FleetAct::Fold {
        section: SectionKind::Working,
        folded: true,
    });
    home.search("works");
    assert_eq!(home.names(), ["works"]);
    home.search("settled");
    assert_eq!(home.names(), ["settled"]);
    assert_eq!(home.app.screen().agents[0].section, SectionKind::Closed);
    home.search("");
    assert_eq!(home.names(), ["pinned", "asks", "idle"]);
}

#[test]
fn return_opens_the_first_agent_found() {
    let Five { mut home, idle, .. } = five();
    home.search("idle");
    let first = home.list().open_first.clone();
    home.press(&first);
    assert!(home.app.screen().chats.contains_key(&home.here.chat(&idle)));
    home.search("nobody");
    assert_eq!(home.list().open_first, Offer::Hidden);
}

#[test]
fn a_narrowed_list_loses_an_agent_that_no_longer_fits_and_its_chat_stays() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.works(&agent);
    home.act(FleetAct::Narrow(Some(FleetOnly::Working)));
    home.open(&agent);
    home.does(&agent, &[Step::TurnEnd]);
    assert_eq!(home.names(), [""; 0]);
    let there = home.in_chat(&agent);
    assert_eq!(there.card.as_ref().unwrap().handle, "fix-login");
    assert!(there.menu.as_ref().unwrap().settle.ready().is_some());
}

#[test]
fn the_list_narrows_to_those_at_work_and_to_one_device() {
    let mut w = World::new(1);
    let (studio, attic) = (w.machine("studio"), w.machine("attic"));
    w.pair(studio, attic);
    let mut home = Home::start(w, studio, studio);
    let here = home.agent("here");
    home.works(&here);
    assert_eq!(home.list().scopes.len(), 3, "one device is nothing to pick");
    attic.agent("there");
    home.w.settle();
    let names_device = |home: &Home| {
        let card = &home.app.screen().agents[0].row.card;
        card.place_and_device != card.place
    };
    home.search("here");
    assert!(
        names_device(&home),
        "one row found does not say where it is"
    );
    home.search("");
    home.act(FleetAct::Narrow(Some(FleetOnly::Working)));
    assert_eq!(home.names(), ["here"]);
    let scopes = home.list().scopes.iter();
    let attics = scopes.filter(|scope| scope.device.as_deref() == Some("attic"));
    let pick = attics.map(|scope| scope.pick.clone()).next().unwrap();
    home.press(&pick);
    assert_eq!(home.names(), ["there"]);
    assert!(!names_device(&home), "its device was just picked");
    assert!(home.list().scopes.iter().filter(|scope| scope.on).count() == 1);
}

#[test]
fn a_search_that_finds_nothing_says_so_and_leads_back() {
    let Five { mut home, .. } = five();
    home.search("nobody");
    assert_eq!(home.list().nothing, Some(NoAgents::NoneFound));
    let all = home.list().show_all.clone();
    home.press(&all);
    assert_eq!(home.names(), ["pinned", "asks", "idle", "works"]);
    assert_eq!(home.list().show_all, Offer::Hidden);
    let field = FieldId::AgentSearch(ByteKey(home.here.profile()));
    assert_eq!(home.app.written(&field).text, "");
}

#[test]
fn another_profiles_list_starts_whole() {
    let mut home = at_home();
    let work = home.studio.add_profile("work");
    home.w.settle();
    let one = home.list().profile.clone();
    let search = FieldId::AgentSearch(one.clone());
    home.app.write_over(&search, "login");
    let switch = |to| Act::Accounts(AccountsAct::Switch(to));
    home.go(switch(ByteKey(work.profile())).into());
    assert_eq!(home.list().search.words.text, "");
    home.go(switch(one).into());
    assert_eq!(home.app.written(&search).text, "", "and so does the first");
}

// --- told while elsewhere --------------------------------------------------

#[test]
fn a_mark_says_somebody_waits_from_everywhere_and_goes_when_nobody_does() {
    let mut home = home_from_afar();
    let asks = home.agent("asks");
    home.asks(&asks);
    home.app
        .press_stale(DeskIntent::Sidebar(SidebarAct::Toggle));
    home.app.press_stale(DeskIntent::OpenPage(Page::Settings));
    assert_eq!(home.around().need_you, 1);
    let mut elsewhere = home.another(home.studio);
    assert_eq!(around(&elsewhere).need_you, 1);
    let settle = FleetAct::SettleNow(asks.clone());
    let profile = ByteKey(home.studio.profile());
    elsewhere.press(&row(&elsewhere, &asks).menu.settle.clone());
    elsewhere.press_stale(Act::Fleet(profile, settle));
    home.w.settle();
    assert_eq!(home.around().need_you, 0);
    assert_eq!(names(&elsewhere), [""; 0]);
}

#[test]
fn a_notification_opens_the_chat_it_is_about() {
    let mut home = at_home();
    let asks = home.agent("asks");
    home.act(FleetAct::Notice {
        agent: asks.clone(),
        terminal: None,
    });
    assert!(home.app.screen().chats.contains_key(&home.here.chat(&asks)));
}

#[test]
fn a_chat_before_their_eyes_gets_no_notification() {
    let mut home = at_home();
    let asks = home.agent("asks");
    home.open(&asks);
    let chat = home.here.chat(&asks);
    assert_eq!(home.around().notices.reading, Some(chat));
    home.app.host(HostNews::Active(false));
    assert_eq!(home.around().notices.reading, None);
}

#[test]
fn a_notification_goes_once_the_agent_waits_for_nothing() {
    let mut home = home_from_afar();
    let idle = home.agent("idle");
    let asks = home.agent("asks");
    home.asks(&asks);
    let mut there = home.another(home.studio);
    let answered = |home: &Home, agent| home.around().notices.answered.contains(agent);
    assert!(answered(&home, &idle) && !answered(&home, &asks));
    home.w.cut(home.studio, home.here);
    let profile = ByteKey(home.studio.profile());
    there.press(&row(&there, &asks).menu.settle.clone());
    there.press_stale(Act::Fleet(profile, FleetAct::SettleNow(asks.clone())));
    home.w.settle();
    assert!(!answered(&home, &asks), "nobody here knows that yet");
    home.w.mend(home.studio, home.here);
    assert!(answered(&home, &asks));
}

#[test]
fn a_notification_of_a_failure_stays_until_the_chat_was_looked_at() {
    let mut home = at_home();
    let broke = home.agent("broke");
    home.works(&broke);
    home.does(&broke, &[Step::Exit { code: 1 }]);
    let answered = |home: &Home| home.around().notices.answered.contains(&broke);
    assert!(!answered(&home));
    home.open(&broke);
    home.w.advance(1000);
    assert!(answered(&home));
}

// --- an agent of a newer amux ----------------------------------------------

#[test]
fn an_agent_this_version_cannot_show_is_listed_and_says_to_update() {
    let mut home = at_home();
    let agent = home.studio.kept_from_a_newer_amux("theirs", 99);
    // The app connects again to the daemon that started over.
    home.w.advance(1000);
    let row = home.row(&agent);
    assert_eq!(row.row.card.state, RowState::Unsupported);
    assert_eq!(row.menu.open, Offer::Disabled(Why::NeedsUpdate));
    home.act(FleetAct::Open(agent));
    assert!(home.app.screen().chats.is_empty());
}

/// Where an agent works, by its name: as its row says it, and beside its name
/// over its chat.
fn stands(home: &Home, name: &str) -> (String, String) {
    let rows = home.app.screen().agents.iter();
    let mut cards = rows.map(|row| &row.row.card);
    let card = cards.find(|card| card.handle == name);
    let card = card.expect("it is listed");
    (card.place_and_device.clone(), card.whereabouts.clone())
}

#[test]
fn a_row_says_which_worktree_and_a_chat_only_which_device() {
    let mut w = World::new(1);
    let (studio, laptop) = (w.machine("studio"), w.machine("laptop"));
    w.pair(studio, laptop);
    for (at, of) in [(studio, "studio"), (laptop, "laptop")] {
        at.repo("shop");
        for (name, worktree) in [("release", None), ("cart-totals", Some(Default::default()))] {
            at.start_agent(wire::CreateAgentRequest {
                name: Some(format!("{name}-{of}")),
                folder: "~/shop".to_owned(),
                provider: "claude".to_owned(),
                new_worktree: worktree,
                ..Default::default()
            });
        }
    }
    let mut home = Home::start(w, laptop, laptop);
    let said = |home: &Home, name| {
        let (row, chat) = stands(home, name);
        format!("{row} | {chat}")
    };
    let worktree = "shop · cart-totals-laptop | laptop";
    assert_eq!(said(&home, "cart-totals-laptop"), worktree);
    assert_eq!(said(&home, "release-laptop"), "shop · laptop | laptop");
    let there = "shop · cart-totals-studio · studio | studio";
    assert_eq!(said(&home, "cart-totals-studio"), there);
    assert_eq!(said(&home, "release-studio"), "shop · studio | studio");

    let only = FleetOnly::Host {
        host: ByteKey(studio.host_id()),
    };
    home.act(FleetAct::Narrow(Some(only)));
    let there = "shop · cart-totals-studio | studio";
    assert_eq!(said(&home, "cart-totals-studio"), there);
}

#[test]
fn a_chat_on_the_only_device_names_none() {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    laptop.repo("shop");
    for (name, worktree) in [("release", None), ("cart-totals", Some(Default::default()))] {
        laptop.start_agent(wire::CreateAgentRequest {
            name: Some(name.to_owned()),
            folder: "~/shop".to_owned(),
            provider: "claude".to_owned(),
            new_worktree: worktree,
            ..Default::default()
        });
    }
    let home = Home::start(w, laptop, laptop);
    let at = |name| stands(&home, name);
    assert_eq!(at("release"), ("shop".to_owned(), String::new()));
    let worktree = "shop · cart-totals".to_owned();
    assert_eq!(at("cart-totals"), (worktree, String::new()));
}
