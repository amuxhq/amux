//! What is done to an agent: pinned, settled, renamed and deleted.

use std::fs;
use std::path::PathBuf;

use app_core::fleet::{AgentQuestion, Change, FleetAct, NotDone};
use app_core::kit::{Effect, Kind, Words};
use app_core::{Act, FieldId, Offer, RowState, SectionKind, SettleTurn, Why};
use app_desk::DeskIntent;
use app_world::{Held, World};
use ui_state::{AgentKey, DeleteWarning};
use wire::{AgentNameProblem, ByteKey, Filing};

use crate::support::{Home, at_home, home_from_afar, names, row};

impl Home {
    fn settle_agent(&mut self, agent: &AgentKey) {
        let settle = self.row(agent).menu.settle.clone();
        self.press(&settle);
    }

    /// Says yes to the question on screen.
    fn yes(&mut self) {
        let yes = match self.question() {
            AgentQuestion::Settle { settle, .. } => settle,
            AgentQuestion::Rename { rename, .. } => rename,
            AgentQuestion::Delete { delete, .. } => delete,
        };
        let yes = yes.clone();
        self.press(&yes);
    }

    fn no(&mut self) {
        self.act(FleetAct::Cancel);
    }

    fn asked_nothing(&self) -> bool {
        self.around().question.is_none()
    }

    fn name_field(&self, agent: &AgentKey) -> FieldId {
        FieldId::AgentName(self.here.chat(agent))
    }

    fn rename_to(&mut self, agent: &AgentKey, name: &str) {
        self.act(FleetAct::Rename(agent.clone()));
        let field = self.name_field(agent);
        self.app.write_over(&field, name);
        self.yes();
    }

    fn hold_request(&mut self, kind: Kind, agent: &AgentKey) -> Held {
        self.w.hold_request(&self.app, kind, agent)
    }

    fn hold_reply(&mut self, kind: Kind, agent: &AgentKey) -> Held {
        self.w.hold_reply(&self.app, kind, agent)
    }

    /// What went wrong, as it is on screen.
    fn trouble(&self) -> (String, Change, NotDone) {
        let trouble = self
            .around()
            .trouble
            .as_ref()
            .expect("something went wrong");
        (trouble.name.clone(), trouble.what, trouble.why.clone())
    }

    /// How the agent's own device has it filed.
    fn filed(&self, agent: &AgentKey) -> Filing {
        let rows = self.studio.store(|store| store.agents().unwrap());
        let row = rows.into_iter().find(|row| row.agent.agent == agent.agent);
        let filing = row.expect("the agent is there").filing;
        Filing::try_from(filing).unwrap()
    }

    fn away(&mut self) {
        self.w.cut(self.studio, self.here);
    }

    fn back(&mut self) {
        self.w.mend(self.studio, self.here);
        self.w.advance(60_000);
    }

    /// The agent is settled while its device is away.
    fn settle_for_later(&mut self, agent: &AgentKey) {
        self.away();
        self.settle_agent(agent);
        self.w.advance(60_000);
        assert!(self.row(agent).row.card.close_held);
    }
}

fn unfold(home: &mut Home) {
    home.act(FleetAct::Fold {
        section: SectionKind::Closed,
        folded: false,
    });
}

// --- pinning and settling --------------------------------------------------

#[test]
fn what_is_pinned_settled_or_put_back_here_is_so_on_every_device() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let there = home.another(home.studio);
    home.act(FleetAct::Pin(agent.clone()));
    assert_eq!(row(&there, &agent).section, SectionKind::Pinned);
    home.act(FleetAct::Unpin(agent.clone()));
    assert_eq!(row(&there, &agent).section, SectionKind::Live);
    home.act(FleetAct::Settle(agent.clone()));
    assert_eq!(names(&there), [""; 0]);
    home.act(FleetAct::PutBack(agent.clone()));
    assert_eq!(row(&there, &agent).section, SectionKind::Live);
}

#[test]
fn of_two_devices_filing_an_agent_the_later_choice_stands_on_both() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let mut there = home.another(home.studio);
    home.act(FleetAct::Pin(agent.clone()));
    let pinned = row(&there, &agent).menu.clone();
    home.act(FleetAct::Unpin(agent.clone()));
    there.press_stale(pinned.unpin.ready().unwrap().clone());
    there.press(&row(&there, &agent).menu.settle.clone());
    home.w.settle();
    assert_eq!((home.names(), names(&there)), (vec![], vec![]));
}

#[test]
fn an_idle_agent_settles_with_no_question_and_is_stopped() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.settle_agent(&agent);
    assert!(home.asked_nothing());
    unfold(&mut home);
    assert_eq!(home.row(&agent).row.card.state, RowState::Settled);
}

#[test]
fn settling_an_agent_at_work_asks_and_says_what_it_would_cut() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    let helper = home.studio.starts(&agent, home.studio, "helper");
    home.works(&helper);
    home.works(&agent);
    home.settle_agent(&agent);
    let AgentQuestion::Settle { warning, card, .. } = home.question() else {
        panic!("{:?}", home.question());
    };
    assert_eq!(card.handle, "fix-login");
    assert_eq!(warning.turn, Some(SettleTurn::Working));
    assert_eq!(warning.subagents, 1);
    assert_eq!(home.filed(&agent), Filing::Open, "nothing stops until yes");
    home.no();
    assert!(home.asked_nothing());
    assert_eq!(home.filed(&agent), Filing::Open);
    home.settle_agent(&agent);
    home.yes();
    assert_eq!(home.filed(&agent), Filing::Closed);
    assert_eq!(home.filed(&helper), Filing::Closed, "with what it started");
}

#[test]
fn settling_an_agent_that_asks_you_something_asks_first() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.asks(&agent);
    home.settle_agent(&agent);
    let AgentQuestion::Settle { warning, .. } = home.question() else {
        panic!("{:?}", home.question());
    };
    assert_eq!(warning.turn, Some(SettleTurn::NeedsYou));
}

#[test]
fn settling_an_agent_nothing_can_resume_asks_and_says_so() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    // Its device says its program cannot take a conversation up again.
    let mut program = home.studio.provider("claude").expect("the device has it");
    program.capabilities.get_or_insert_default().resumable = false;
    home.studio.says_of_provider(program);
    home.w.settle();
    home.settle_agent(&agent);
    let AgentQuestion::Settle { warning, .. } = home.question() else {
        panic!("it asks first: {:?}", home.question());
    };
    assert!(warning.ends_for_good() && !warning.cuts());
}

#[test]
fn what_an_agent_started_on_a_device_that_is_away_is_settled_when_it_is_back() {
    let mut w = World::new(1);
    let (studio, attic) = (w.machine("studio"), w.machine("attic"));
    w.pair(studio, attic);
    let mut home = Home::start(w, studio, studio);
    let top = home.agent("top");
    studio.starts(&top, attic, "helper");
    home.w.settle();
    home.w.cut(studio, attic);
    home.act(FleetAct::Settle(top.clone()));
    home.act(FleetAct::SettleNow(top));
    let helpers = |_: &Home| {
        let rows = attic.store(|store| store.agents().unwrap());
        let own = rows.into_iter().find(|row| row.name == "helper").unwrap();
        Filing::try_from(own.filing).unwrap()
    };
    assert_ne!(helpers(&home), Filing::Closed);
    home.w.mend(studio, attic);
    home.w.advance(60_000);
    assert_eq!(helpers(&home), Filing::Closed);
}

#[test]
fn yes_settles_the_agent_that_was_asked_about_and_no_other() {
    let mut home = at_home();
    let asked = home.agent("asked");
    let other = home.agent("other");
    home.works(&asked);
    home.settle_agent(&asked);
    home.works(&other);
    assert_eq!(home.names(), ["other", "asked"], "the rows moved");
    home.yes();
    assert_eq!(home.filed(&asked), Filing::Closed);
    assert_eq!(home.filed(&other), Filing::Open);
}

#[test]
fn a_settle_waits_for_a_device_that_is_away_and_says_so() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.settle_for_later(&agent);
    assert_eq!(home.row(&agent).menu.settle, Offer::Hidden);
    assert_eq!(home.filed(&agent), Filing::Open);
    home.back();
    assert_eq!(home.filed(&agent), Filing::Closed);
    assert_eq!(home.names(), [""; 0]);
    assert_eq!(home.around().trouble, None);
}

#[test]
fn a_settle_waits_until_its_device_was_away_and_is_back() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    // The device is cut off as the person settles the agent: the call is
    // not sent.
    home.away();
    home.act(FleetAct::Settle(agent.clone()));
    home.act(FleetAct::SettleNow(agent.clone()));
    assert!(home.row(&agent).row.card.close_held);
    let again = home.hold_request(Kind::SetFiling, &agent);
    home.w.advance(60_000);
    assert!(!home.w.holds(&again), "it is not tried over and over");
    assert_eq!(home.filed(&agent), Filing::Open);
    home.back();
    assert!(
        home.w.holds(&again),
        "it is sent again once the device is back"
    );
    home.w.release(again);
    home.w.settle();
    assert_eq!(home.filed(&agent), Filing::Closed);
}

#[test]
fn a_waiting_settle_that_is_cancelled_never_happens() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.settle_for_later(&agent);
    let cancel = home.row(&agent).menu.cancel_settle.clone();
    home.press(&cancel);
    assert!(!home.row(&agent).row.card.close_held);
    home.back();
    assert_eq!(home.filed(&agent), Filing::Open);
}

#[test]
fn a_waiting_settle_is_dropped_when_the_agent_was_pinned_since() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let mut there = home.another(home.studio);
    home.settle_for_later(&agent);
    there.press(&row(&there, &agent).menu.pin.clone());
    home.w.settle();
    home.back();
    assert_eq!(home.filed(&agent), Filing::Pinned);
    assert!(!home.row(&agent).row.card.close_held);
}

#[test]
fn a_waiting_settle_is_dropped_when_the_agent_was_given_work_since() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.finishes(&agent, "done");
    home.settle_for_later(&agent);
    home.works(&agent);
    home.back();
    assert_eq!(home.filed(&agent), Filing::Open);
    assert!(!home.row(&agent).row.card.close_held);
    assert_eq!(home.row(&agent).row.card.state, RowState::Working);
}

#[test]
fn a_waiting_settle_that_fails_when_it_is_sent_says_so() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.settle_for_later(&agent);
    let sent = home.hold_request(Kind::SetFiling, &agent);
    home.back();
    home.w.until_held(&sent);
    home.w.lose(sent);
    home.w.settle();
    let said = ("fix-login".to_owned(), Change::Settle, NotDone::MayHaveBeen);
    assert_eq!(home.trouble(), said);
    assert!(!home.row(&agent).row.card.close_held);
}

#[test]
fn a_settle_whose_answer_was_lost_says_so_and_is_not_sent_again() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    unfold(&mut home);
    let settled = home.hold_reply(Kind::SetFiling, &agent);
    home.settle_agent(&agent);
    home.w.until_held(&settled);
    assert_eq!(home.row(&agent).doing, Some(Change::Settle));
    home.act(FleetAct::PutBack(agent.clone()));
    home.w.lose(settled);
    home.w.settle();
    let said = ("fix-login".to_owned(), Change::Settle, NotDone::MayHaveBeen);
    assert_eq!(home.trouble(), said);
    home.act(FleetAct::PutBack(agent.clone()));
    home.w.advance(60_000);
    assert_eq!(home.filed(&agent), Filing::Open, "the later choice stands");
}

#[test]
fn an_agent_settled_from_two_devices_is_settled_once() {
    let mut home = home_from_afar();
    let first = home.agent("first");
    let second = home.agent("second");
    let mut there = home.another(home.studio);
    let stale = row(&there, &first).menu.settle.clone();
    home.settle_agent(&first);
    home.w.advance(1000);
    home.settle_agent(&second);
    home.w.advance(1000);
    there.press_stale(stale.ready().unwrap().clone());
    home.w.settle();
    unfold(&mut home);
    assert_eq!(home.names(), ["second", "first"]);
}

#[test]
fn a_settled_agent_starts_again_when_it_is_written_to() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.settle_agent(&agent);
    unfold(&mut home);
    home.open(&agent);
    let message = FieldId::Message(home.here.chat(&agent));
    home.app.write_over(&message, "once more");
    let chat = &home.app.screen().chats[&home.here.chat(&agent)];
    let send = chat.composer.send.clone();
    home.press(&send);
    assert_eq!(home.row(&agent).section, SectionKind::Working);
    assert_eq!(home.studio.prompts_of(&agent), ["once more"]);
}

#[test]
fn an_agent_put_back_is_listed_and_not_started() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.settle_agent(&agent);
    unfold(&mut home);
    let back = home.row(&agent).menu.put_back.clone();
    home.press(&back);
    let row = home.row(&agent);
    assert_eq!(row.section, SectionKind::Live);
    assert!(matches!(row.row.card.state, RowState::Exited(_)));
}

#[test]
fn settling_the_agent_they_are_with_leaves_them_in_its_chat() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let settle = home.in_chat(&agent).menu.as_ref().unwrap().settle.clone();
    home.press(&settle);
    let there = home.in_chat(&agent);
    assert_eq!(there.card.as_ref().unwrap().filing, Filing::Closed);
    assert_eq!(there.menu.as_ref().unwrap().settle, Offer::Hidden);
}

#[test]
fn a_refused_change_says_which_agent_what_and_why() {
    let mut home = home_from_afar();
    let one = home.agent("one");
    let two = home.agent("two");
    home.away();
    home.act(FleetAct::Pin(one));
    home.act(FleetAct::Pin(two));
    home.w.advance(60_000);
    let unreachable = |name: &str| (name.to_owned(), Change::Pin, NotDone::Unreachable);
    assert_eq!(home.trouble(), unreachable("one"));
    home.act(FleetAct::PutAwayTrouble);
    assert_eq!(home.trouble(), unreachable("two"), "each is said");
    home.act(FleetAct::PutAwayTrouble);
    assert_eq!(home.around().trouble, None);
    home.back();
    assert_eq!(
        home.row(&home.studio.agents()[0]).section,
        SectionKind::Live
    );
}

#[test]
fn an_agent_is_asked_for_one_change_at_a_time() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let pinned = home.hold_request(Kind::SetFiling, &agent);
    home.act(FleetAct::Pin(agent.clone()));
    home.w.until_held(&pinned);
    let menu = home.row(&agent).menu.clone();
    assert_eq!(menu.settle, Offer::Disabled(Why::Working));
    assert_eq!(menu.pin, Offer::Disabled(Why::Working));
    home.w.release(pinned);
    home.w.settle();
    assert_eq!(home.filed(&agent), Filing::Pinned);
}

// --- what is offered -------------------------------------------------------

#[test]
fn a_subagent_can_be_settled_and_renamed_but_not_pinned() {
    let mut home = at_home();
    let top = home.agent("top");
    let helper = home.studio.starts(&top, home.studio, "helper");
    home.w.settle();
    let chat = DeskIntent::OpenChat(home.here.chat(&helper));
    home.app.press_stale(chat);
    home.w.settle();
    let menu = home.in_chat(&helper).menu.clone().unwrap();
    assert_eq!((menu.pin, menu.delete), (Offer::Hidden, Offer::Hidden));
    assert!(menu.rename.ready().is_some());
    home.press(&menu.settle);
    let menu = home.in_chat(&helper).menu.clone().unwrap();
    assert!(menu.put_back.ready().is_some() && menu.delete.ready().is_some());
}

#[test]
fn a_subagent_the_provider_runs_is_never_deleted_on_its_own() {
    let mut home = at_home();
    let top = home.agent("top");
    home.works(&top);
    home.does(&top, &[crate::support::provider_subagent()]);
    let agents = home.studio.agents();
    let native = agents.into_iter().find(|agent| *agent != top).unwrap();
    let chat = DeskIntent::OpenChat(home.here.chat(&native));
    home.app.press_stale(chat);
    home.w.settle();
    home.act(FleetAct::Settle(native.clone()));
    let there = home.in_chat(&native);
    assert!(there.card.as_ref().unwrap().native);
    assert_eq!(there.menu.as_ref().unwrap().delete, Offer::Hidden);
}

#[test]
fn only_a_settled_agent_can_be_deleted() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    assert_eq!(home.row(&agent).menu.delete, Offer::Hidden);
    home.act(FleetAct::Delete(agent.clone()));
    assert!(home.asked_nothing());
    home.settle_agent(&agent);
    unfold(&mut home);
    assert!(home.row(&agent).menu.delete.ready().is_some());
}

// --- renaming --------------------------------------------------------------

#[test]
fn a_new_name_is_so_on_every_device() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let there = home.another(home.studio);
    home.rename_to(&agent, "login");
    assert!(home.asked_nothing());
    assert_eq!(
        (home.names(), names(&there)),
        (vec!["login".into()], vec!["login".into()])
    );
}

#[test]
fn renaming_starts_from_what_is_shown() {
    let mut home = at_home();
    // Nobody named it, so its device chose a name and its provider's title
    // is what shows.
    let agent = home.studio.start_agent(wire::CreateAgentRequest {
        folder: "~".to_owned(),
        provider: "claude".to_owned(),
        ..Default::default()
    });
    home.studio.agent_titles(&agent, "Fix the login bug");
    home.w.settle();
    assert_eq!(home.names(), ["Fix the login bug"]);
    home.act(FleetAct::Rename(agent.clone()));
    let AgentQuestion::Rename { name, .. } = home.question() else {
        panic!("it asks for a name: {:?}", home.question());
    };
    assert_eq!(name.words.text, "fix-the-login-bug");
}

#[test]
fn a_name_asked_for_again_before_the_screen_is_taken_shows_the_name_again() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    let field = home.name_field(&agent);
    home.act(FleetAct::Rename(agent.clone()));
    home.app.hold_takes();
    home.app.type_into(&field, "-and-more");
    home.act(FleetAct::Cancel);
    home.act(FleetAct::Rename(agent.clone()));
    home.app.take();
    assert_eq!(home.app.written(&field).text, "fix-login");
}

#[test]
fn a_name_that_is_not_one_says_why_before_it_is_sent() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.act(FleetAct::Rename(agent.clone()));
    let field = home.name_field(&agent);
    for (name, problem) in [
        ("Zürich", AgentNameProblem::Characters),
        ("", AgentNameProblem::Empty),
    ] {
        home.app.write_over(&field, name);
        let AgentQuestion::Rename { rename, .. } = home.question() else {
            panic!("{:?}", home.question());
        };
        assert_eq!(*rename, Offer::Disabled(Why::NotAName(problem)));
        home.act(FleetAct::RenameNow(agent.clone()));
        assert_eq!(home.app.written(&field).text, name);
    }
    assert_eq!(home.studio.name_of(&agent), "fix-login");
}

#[test]
fn words_make_a_name() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.rename_to(&agent, " My Sea, v1.2 – don’t! ");
    assert_eq!(home.studio.name_of(&agent), "my-sea-v1-2-dont");
}

#[test]
fn a_refused_name_says_why_and_is_kept_to_be_changed() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.agent("taken");
    home.rename_to(&agent, "taken");
    let AgentQuestion::Rename { refused, .. } = home.question() else {
        panic!("{:?}", home.question());
    };
    assert!(matches!(refused, Some(NotDone::Refused(_))), "{refused:?}");
    let field = home.name_field(&agent);
    assert_eq!(home.app.written(&field).text, "taken");
    assert_eq!(home.studio.name_of(&agent), "fix-login");
    home.app.type_into(&field, "-2");
    home.yes();
    assert_eq!(home.studio.name_of(&agent), "taken-2");
}

#[test]
fn a_rename_refused_after_its_question_was_put_away_is_still_said() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.agent("taken");
    let refused = home.hold_reply(Kind::RenameAgent, &agent);
    home.rename_to(&agent, "taken");
    home.w.until_held(&refused);
    home.no();
    home.w.release(refused);
    home.w.settle();
    let (name, what, why) = home.trouble();
    assert_eq!((name.as_str(), what), ("fix-login", Change::Rename));
    assert!(matches!(why, NotDone::Refused(_)), "{why:?}");
}

#[test]
fn a_name_being_typed_outlives_what_happens_to_the_agent() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let other = home.agent("other");
    let mut there = home.another(home.studio);
    home.act(FleetAct::Rename(agent.clone()));
    let field = home.name_field(&agent);
    home.app.write_over(&field, "log");
    let theirs = FieldId::AgentName(home.studio.chat(&agent));
    there.press(&row(&there, &agent).menu.rename.clone());
    there.write_over(&theirs, "theirs");
    let profile = ByteKey(home.studio.profile());
    there.press_stale(Act::Fleet(profile, FleetAct::RenameNow(agent.clone())));
    home.works(&other);
    assert_eq!(home.studio.name_of(&agent), "theirs");
    home.app.type_into(&field, "in");
    home.yes();
    assert_eq!(home.studio.name_of(&agent), "login");
    assert_eq!(home.studio.name_of(&other), "other");
}

#[test]
fn rename_in_a_message_with_no_name_asks_for_one() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let message = FieldId::Message(home.here.chat(&agent));
    home.app.write_over(&message, "/rename");
    let chat = &home.app.screen().chats[&home.here.chat(&agent)];
    let send = chat.composer.send.clone();
    home.press(&send);
    assert!(matches!(home.question(), AgentQuestion::Rename { .. }));
}

// --- deleting --------------------------------------------------------------

/// An agent in a folder of its own, settled, with `left` written there and
/// not committed.
fn settled_in_a_workspace(left: Option<&str>) -> (Home, AgentKey, PathBuf) {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    studio.repo("shop");
    let mut home = Home::start(w, studio, laptop);
    let agent = studio.start_agent(wire::CreateAgentRequest {
        name: Some("fix-login".to_owned()),
        folder: "~/shop".to_owned(),
        provider: "claude".to_owned(),
        new_worktree: Some(wire::NewWorktree::default()),
        ..Default::default()
    });
    let folder = studio.store(|store| store.agents().unwrap()[0].folder.clone());
    let folder = PathBuf::from(folder);
    if let Some(words) = left {
        fs::write(folder.join("notes.txt"), words).unwrap();
    }
    home.w.settle();
    home.settle_agent(&agent);
    unfold(&mut home);
    (home, agent, folder)
}

fn warning(home: &Home) -> Option<DeleteWarning> {
    let AgentQuestion::Delete { warning, .. } = home.question() else {
        panic!("{:?}", home.question());
    };
    warning.clone()
}

#[test]
fn deleting_asks_first_and_takes_the_chat_from_every_device() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let there = home.another(home.studio);
    home.settle_agent(&agent);
    home.act(FleetAct::Delete(agent.clone()));
    assert_eq!(warning(&home), None, "nothing goes from the disk");
    assert_eq!(home.studio.agents(), [agent]);
    home.yes();
    assert_eq!(home.studio.agents(), []);
    assert_eq!(
        (
            home.list().sections.len(),
            crate::support::list(&there).sections.len()
        ),
        (0, 0)
    );
}

#[test]
fn the_question_names_the_branch_and_the_changes_that_would_go() {
    let (mut home, agent, folder) = settled_in_a_workspace(Some("half done"));
    home.act(FleetAct::Delete(agent.clone()));
    let Some(DeleteWarning::Goes(goes)) = warning(&home) else {
        panic!("{:?}", warning(&home));
    };
    assert!(goes.branch.is_some() && goes.uncommitted.is_some());
    home.yes();
    assert_eq!(home.studio.agents(), []);
    assert!(!folder.exists());
}

/// The chat begins with the file its worktree could not get, and deleting
/// names the one it got and changed.
#[cfg(unix)] // Unix only by nature: making a link on Windows takes an administrator
#[test]
fn a_worktree_says_which_file_it_lacks_and_which_goes_changed() {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    studio.repo("shop");
    let shop = studio.home().join("shop");
    fs::create_dir_all(shop.join(".git/info")).unwrap();
    fs::write(shop.join(".git/info/exclude"), ".env*\n").unwrap();
    fs::write(shop.join(".env"), "PORT=1\n").unwrap();
    std::os::unix::fs::symlink("elsewhere", shop.join(".env.local")).unwrap();
    let mut home = Home::start(w, studio, studio);
    let agent = studio.start_agent(wire::CreateAgentRequest {
        name: Some("fix-login".to_owned()),
        folder: "~/shop".to_owned(),
        provider: "claude".to_owned(),
        new_worktree: Some(wire::NewWorktree::default()),
        ..Default::default()
    });
    home.w.settle();
    home.open(&agent);
    let first = &home.app.screen().chats[&studio.chat(&agent)].rows[0];
    let app_core::RowKind::Notice { title, .. } = &first.kind else {
        panic!("{first:?}");
    };
    assert_eq!(
        title,
        "Couldn’t copy .env.local from your checkout: it’s a link"
    );

    let folder = studio.store(|store| store.agents().unwrap()[0].folder.clone());
    fs::write(PathBuf::from(folder).join(".env"), "PORT=2\n").unwrap();
    home.settle_agent(&agent);
    home.act(FleetAct::Delete(agent));
    let AgentQuestion::Delete { copies, .. } = home.question() else {
        panic!("{:?}", home.question());
    };
    assert_eq!(
        copies.as_deref(),
        Some("Its .env differs from the one in your checkout, and will be deleted with it.")
    );
}

#[test]
fn a_delete_that_could_not_be_looked_into_keeps_the_changes() {
    let (mut home, agent, folder) = settled_in_a_workspace(Some("half done"));
    let looked = home.hold_reply(Kind::PreviewDelete, &agent);
    home.act(FleetAct::Delete(agent.clone()));
    home.w.until_held(&looked);
    home.w.lose(looked);
    home.w.settle();
    assert_eq!(warning(&home), Some(DeleteWarning::Unknown));
    home.yes();
    assert_eq!(home.studio.agents(), []);
    assert!(folder.exists());
}

#[test]
fn a_delete_pressed_before_its_device_has_answered_keeps_the_changes() {
    let (mut home, agent, folder) = settled_in_a_workspace(Some("half done"));
    let looked = home.hold_request(Kind::PreviewDelete, &agent);
    home.act(FleetAct::Delete(agent.clone()));
    assert_eq!(warning(&home), Some(DeleteWarning::Checking));
    home.yes();
    home.w.release(looked);
    home.w.settle();
    assert_eq!(home.studio.agents(), []);
    assert!(folder.exists());
}

#[test]
fn changes_made_since_the_question_stay_on_the_disk() {
    let (mut home, agent, folder) = settled_in_a_workspace(None);
    home.act(FleetAct::Delete(agent.clone()));
    let Some(DeleteWarning::Goes(goes)) = warning(&home) else {
        panic!("{:?}", warning(&home));
    };
    assert_eq!(goes.uncommitted, None);
    fs::write(folder.join("notes.txt"), "written meanwhile").unwrap();
    home.yes();
    assert!(folder.exists());
}

#[test]
fn a_delete_cancelled_while_it_is_looked_into_asks_nothing_later() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let other = home.agent("other");
    home.settle_agent(&agent);
    home.settle_agent(&other);
    let looked = home.hold_reply(Kind::PreviewDelete, &agent);
    home.act(FleetAct::Delete(agent.clone()));
    home.w.until_held(&looked);
    home.no();
    home.w.release(looked);
    home.w.settle();
    assert!(home.asked_nothing());
    let looked = home.hold_reply(Kind::PreviewDelete, &other);
    home.act(FleetAct::Delete(other));
    assert_eq!(warning(&home), Some(DeleteWarning::Checking));
    home.w.release(looked);
    home.w.settle();
    assert_eq!(home.studio.agents().len(), 2);
}

#[test]
fn an_agent_started_again_since_the_question_is_not_deleted() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let mut there = home.another(home.studio);
    home.settle_agent(&agent);
    home.act(FleetAct::Delete(agent.clone()));
    let AgentQuestion::Delete { delete, .. } = home.question().clone() else {
        panic!("{:?}", home.question());
    };
    let profile = ByteKey(home.studio.profile());
    there.press_stale(Act::Fleet(profile, FleetAct::PutBack(agent.clone())));
    home.w.settle();
    let AgentQuestion::Delete { delete: now, .. } = home.question() else {
        panic!("{:?}", home.question());
    };
    assert_eq!(*now, Offer::Disabled(Why::StartedAgain));
    home.app.press_stale(delete.ready().unwrap().clone());
    home.w.settle();
    assert_eq!(home.studio.agents(), [agent]);
}

#[test]
fn deleting_the_agent_they_are_with_closes_its_chat() {
    let mut home = home_from_afar();
    let other = home.agent("other");
    let agent = home.agent("fix-login");
    home.open(&agent);
    let message = FieldId::Message(home.here.chat(&agent));
    home.app.write_over(&message, "half a thought");
    let held = home.app.given(&message);
    home.act(FleetAct::Settle(agent.clone()));
    home.act(FleetAct::Delete(agent.clone()));
    home.yes();
    assert!(home.app.screen().chats.is_empty());
    let kept = home.here.store(|store| store.draft(&agent.agent).unwrap());
    assert!(kept.is_none(), "{kept:?}");
    // A key already on its way as the chat closed.
    let late = message.typed(held.edit(&Words::plain("half a thought.")));
    home.app.press_stale(late);
    home.w.settle();
    assert_eq!(home.names(), ["other"]);
    assert_eq!(home.studio.prompts_of(&other), [""; 0]);
}

#[test]
fn a_delete_that_fails_keeps_the_agent_and_what_was_written_to_it() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.act(FleetAct::Settle(agent.clone()));
    let message = FieldId::Message(home.here.chat(&agent));
    home.app.write_over(&message, "half a thought");
    home.act(FleetAct::Delete(agent.clone()));
    home.away();
    home.yes();
    home.w.advance(60_000);
    let said = ("fix-login".to_owned(), Change::Delete, NotDone::Unreachable);
    assert_eq!(home.trouble(), said);
    home.back();
    assert_eq!(home.studio.agents(), [agent], "and it is not tried again");
    assert_eq!(home.app.written(&message).text, "half a thought");
}

#[test]
fn a_chat_whose_device_is_away_still_names_its_agent() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.away();
    let chat = &home.app.screen().chats[&home.here.chat(&agent)];
    assert_eq!((chat.gone, chat.agent.name.as_str()), (None, "fix-login"));
}

#[test]
fn a_chat_whose_agent_was_deleted_elsewhere_still_says_which_it_was() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.studio.delete(&agent);
    let there = home.in_chat(&agent);
    assert_eq!(there.name, "fix-login");
    assert_eq!((&there.card, &there.menu), (&None, &None));
}

#[test]
fn an_agents_folder_on_this_device_is_opened_or_shown_from_its_menu() {
    let mut home = at_home();
    home.studio.write("code/README.md", "# Code\n");
    let agent = home.studio.agent_in("fix-login", "~/code");
    home.w.settle();
    let menu = home.row(&agent).menu.clone();
    let folder = home.studio.row_of(&agent).folder.clone();
    assert!(!folder.is_empty());
    home.app.effects();
    home.press(&menu.open_folder);
    home.press(&menu.reveal_folder);
    let effects = home.app.effects();
    assert!(effects.contains(&Effect::EditFile(folder.clone())));
    assert!(effects.contains(&Effect::RevealFile(folder)));
}

#[test]
fn an_agents_folder_on_another_device_is_not_offered() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let menu = &home.row(&agent).menu;
    assert_eq!(
        (&menu.open_folder, &menu.reveal_folder),
        (&Offer::Hidden, &Offer::Hidden)
    );
}

#[test]
fn a_subagents_chat_names_the_agent_that_started_it() {
    let mut home = at_home();
    let top = home.agent("top");
    let helper = home.studio.starts(&top, home.studio, "helper");
    home.w.settle();
    home.app
        .press_stale(DeskIntent::OpenChat(home.here.chat(&helper)));
    home.w.settle();
    let parent = home.in_chat(&helper).parent.clone().expect("it has one");
    assert_eq!((parent.agent, parent.name.as_str()), (top.clone(), "top"));
    home.open(&top);
    assert_eq!(home.in_chat(&top).parent, None);
}
