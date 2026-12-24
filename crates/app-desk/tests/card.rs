//! What stands beside a chat, and how its agent is set to run.

use app_core::card::{AgentSetting, AskedOfAgent, CardAct, CardView, LiveWork, Section, Urgent};
use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::kit::{HostNews, Kind, Offer};
use app_core::message::MessageAct;
use app_core::{Act, SettingChange, Why};
use app_world::{Held, Machine, Step};
use ui_state::{AgentKey, RefusalReason};
use wire::claude_input::Of as Asked;
use wire::{
    AgentCapabilities, AgentSettings, BackgroundJob, BackgroundJobs, BackgroundKind, Catalogue,
    ClaudeSnapshot, OfferedMode, OfferedModel, OfferedPermission, Snapshot, TaskList,
    TaskListEntry, TaskListStatus, ToolServer, ToolServerStatus,
};

use crate::elsewhere::{Other, in_a_terminal, on_a_phone};
use crate::support::{Desk, at_the_desk, far_away, tool, while_it_works};

impl Desk {
    fn card(&self) -> &CardView {
        self.pane().card.as_ref().expect("the chat has a card")
    }

    fn on_card(&mut self, act: CardAct) {
        self.app.press_stale(Act::Card(self.chat.clone(), act));
        self.w.settle();
    }

    fn set(&mut self, change: SettingChange) {
        let offer = pick(self.card(), &change);
        self.press(&offer);
    }

    /// The agent says it runs on these.
    fn runs_on(&self, model: &str, permission: &str, mode: &str) {
        runs_on(self.studio, &self.agent, model, permission, mode);
    }

    fn runs_jobs(&self, jobs: Vec<BackgroundJob>) {
        self.studio.agent_stands(&self.agent, &with_jobs(jobs));
    }

    fn was_told(&self) -> Vec<Asked> {
        self.studio.asked_of(&self.agent)
    }

    fn section(&self, section: Section) -> app_core::card::SectionLine {
        let mut all = self.card().sections.iter();
        all.find(|one| one.section == section)
            .expect("it has something in it")
            .clone()
    }
}

fn runs_on(studio: Machine, agent: &AgentKey, model: &str, permission: &str, mode: &str) {
    let settings = AgentSettings {
        model: Some(model.to_owned()),
        effort: Some("high".to_owned()),
        permission: Some(permission.to_owned()),
        mode: Some(mode.to_owned()),
    };
    let mut stands = Snapshot::default();
    stands.status_mut().settings = Some(settings);
    studio.agent_stands(agent, &stands);
}

/// What Claude offers: planning takes the place of the permission.
pub fn offers() -> Catalogue {
    let model = |value: &str, efforts: &[&str]| OfferedModel {
        value: value.to_owned(),
        display_name: value.to_uppercase(),
        efforts: efforts.iter().map(|one| (*one).to_owned()).collect(),
        ..Default::default()
    };
    let permission = |value: &str, never_asks: bool| OfferedPermission {
        value: value.to_owned(),
        display_name: value.to_owned(),
        normal: value == "default",
        never_asks,
        ..Default::default()
    };
    let mode = |value: &str, plans: bool| OfferedMode {
        value: value.to_owned(),
        display_name: value.to_owned(),
        normal: !plans,
        plans,
        holds_permission: plans,
        ..Default::default()
    };
    Catalogue {
        models: vec![model("opus", &["low", "high"]), model("haiku", &["low"])],
        permissions: vec![
            permission("default", false),
            permission("acceptEdits", false),
            permission("bypassPermissions", true),
        ],
        modes: vec![mode("default", false), mode("plan", true)],
        ..Default::default()
    }
}

pub fn with_offers(desk: Desk) -> Desk {
    desk.studio.agent_offers(&desk.agent, &offers());
    desk.runs_on("opus", "default", "default");
    desk
}

fn to_be_set() -> Desk {
    with_offers(at_the_desk())
}

fn pick(card: &CardView, change: &SettingChange) -> Offer<Act, Why> {
    let runs = &card.runs_on;
    let offer = match change {
        SettingChange::Model(value) => {
            let mut all = runs.models.iter();
            all.find(|one| one.choice.value == *value)
                .map(|one| &one.pick)
        }
        SettingChange::Effort(value) => {
            let mut all = runs.efforts.iter();
            all.find(|one| one.choice.value == *value)
                .map(|one| &one.pick)
        }
        SettingChange::Permission(value) => {
            let mut all = runs.permissions.iter();
            all.find(|one| one.choice.value == *value)
                .map(|one| &one.pick)
        }
        SettingChange::Mode(value) => {
            let mut all = runs.modes.iter();
            all.find(|one| one.choice.value == *value)
                .map(|one| &one.pick)
        }
    };
    offer.expect("it is listed").clone()
}

fn model(value: &str) -> SettingChange {
    SettingChange::Model(value.to_owned())
}

fn permission(value: &str) -> SettingChange {
    SettingChange::Permission(value.to_owned())
}

fn model_in_force(card: &CardView) -> Option<&str> {
    let mut models = card.runs_on.models.iter();
    let current = models.find(|one| one.choice.current);
    current.map(|one| one.choice.display_name.as_str())
}

fn set_permission(value: &str) -> Asked {
    Asked::Permission(wire::SetPermission {
        value: value.to_owned(),
    })
}

fn job(key: &str, command: &str) -> BackgroundJob {
    BackgroundJob {
        key: key.to_owned(),
        command: command.to_owned(),
        kind: BackgroundKind::Shell as i32,
        started_at_ms: 1,
        ..Default::default()
    }
}

fn with_jobs(jobs: Vec<BackgroundJob>) -> Snapshot {
    Snapshot {
        jobs: Some(BackgroundJobs { known: true, jobs }),
        capabilities: Some(Box::new(AgentCapabilities {
            stops_job: true,
            ..Default::default()
        })),
        ..Default::default()
    }
}

fn stop(key: &str) -> Asked {
    Asked::StopJob(wire::StopJob {
        key: key.to_owned(),
    })
}

fn with_tasks(statuses: &[TaskListStatus]) -> Snapshot {
    let entries = statuses.iter().zip(1..).map(|(status, n)| TaskListEntry {
        id: n.to_string(),
        subject: format!("task {n}"),
        status: *status as i32,
        ..Default::default()
    });
    let said = ClaudeSnapshot {
        tasks: Some(TaskList {
            known: true,
            entries: entries.collect(),
        }),
        ..Default::default()
    };
    Snapshot {
        body: prost::Message::encode_to_vec(&said),
        ..Default::default()
    }
}

// --- how the agent runs --------------------------------------------------------------

#[test]
fn the_mark_moves_once_the_agent_runs_on_what_was_picked_and_not_before() {
    let mut desk = to_be_set();
    assert_eq!(model_in_force(desk.card()), Some("OPUS"));
    desk.set(model("haiku"));
    let sent = Asked::Model(wire::SetModel {
        model: Some("haiku".to_owned()),
    });
    assert_eq!(desk.was_told(), [sent]);
    assert_eq!(model_in_force(desk.card()), Some("OPUS"));
    desk.runs_on("haiku", "default", "default");
    assert_eq!(model_in_force(desk.card()), Some("HAIKU"));
    let efforts = desk.card().runs_on.efforts.iter();
    let efforts: Vec<_> = efforts.map(|one| one.choice.value.as_str()).collect();
    assert_eq!(efforts, ["low", "high"], "its own, and the one in force");
}

#[test]
fn a_setting_refused_because_its_device_is_away_stays_and_is_not_set_later() {
    let mut desk = with_offers(far_away());
    let (studio, here) = (desk.studio, desk.here);
    desk.w.cut(studio, here);
    desk.w.advance(60_000);
    desk.set(permission("acceptEdits"));
    let not_done = desk.card().not_done.clone().expect("it says so");
    let why = not_done.why.expect("it was refused");
    assert_eq!(why.reason, RefusalReason::HostUnreachable);
    desk.w.mend(studio, here);
    desk.w.advance(60_000);
    assert_eq!(desk.was_told(), []);
    let put_away = desk.card().not_done.clone().unwrap().put_away;
    desk.press(&put_away);
    assert_eq!(desk.card().not_done, None);
}

#[test]
fn a_message_that_waits_behind_a_setting_is_a_draft_again_after_quitting() {
    let (mut desk, held) = a_message_behind_a_model(at_the_desk());
    desk.app.host(HostNews::Quitting);
    desk.w.release(held);
    desk.w.settle();
    assert!(desk.app.saved());
    let desk = desk.quit_and_open();
    assert_eq!(desk.heard(), Vec::<String>::new());
    let written = desk.written();
    assert!(written.contains(" for haiku\n"), "{written:?}");
    assert!(written.ends_with("and then"), "{written:?}");
    assert_eq!(desk.files(), ["notes.md"]);
}

/// Asks for another model and one of its efforts, sends a message with a file
/// after them, and goes on writing, before the agent has heard any of it.
fn a_message_behind_a_model(desk: Desk) -> (Desk, Held) {
    let mut desk = with_offers(desk);
    desk.pick("notes.md", 5, None);
    desk.file_is(Ok(b"notes"));
    let held = desk.hold_request(Kind::SendInput);
    for change in [model("haiku"), SettingChange::Effort("low".to_owned())] {
        let act = Act::Card(desk.chat.clone(), CardAct::Set(change));
        desk.app.press_stale(act);
    }
    desk.type_words(" for haiku");
    desk.press_send();
    desk.w.until_held(&held);
    desk.type_words("and then");
    (desk, held)
}

fn came_back(desk: &Desk) {
    assert_eq!(
        desk.heard(),
        Vec::<String>::new(),
        "it was for another model"
    );
    assert_eq!(desk.underway(), []);
    let written = desk.written();
    let (first, then) = written.split_once('\n').expect("both are there");
    assert!(first.ends_with(" for haiku"), "{written:?}");
    assert!(then.ends_with("and then"), "{written:?}");
    assert_eq!(desk.files(), ["notes.md"]);
    let not_done = desk.card().not_done.as_ref().expect("it says so");
    assert_eq!(not_done.asked, AskedOfAgent::Set(model("haiku")));
}

#[test]
fn nothing_goes_after_a_setting_that_was_refused() {
    let (mut desk, held) = a_message_behind_a_model(far_away());
    let (studio, here) = (desk.studio, desk.here);
    desk.w.cut(studio, here);
    desk.w.release(held);
    desk.w.settle();
    came_back(&desk);
    assert!(desk.card().not_done.as_ref().unwrap().why.is_some());
}

#[test]
fn nothing_goes_after_a_setting_that_may_not_have_arrived() {
    let (mut desk, held) = a_message_behind_a_model(at_the_desk());
    desk.w.lose(held);
    desk.w.advance(60_000);
    assert_eq!(desk.was_told(), []);
    came_back(&desk);
    // It is theirs to send again, to whatever model there is, and with that
    // what became of the setting has been read.
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.heard().len(), 1);
    assert_eq!(desk.card().not_done, None);
}

#[test]
fn a_message_behind_a_setting_refused_after_they_left_is_in_the_draft_later() {
    let (mut desk, held) = a_message_behind_a_model(at_the_desk());
    desk.leave();
    desk.w.advance(60_000);
    desk.w.lose(held);
    desk.w.settle();
    let desk = desk.quit_and_open();
    assert_eq!(desk.heard(), Vec::<String>::new());
    assert!(
        desk.written().contains(" for haiku\n"),
        "{:?}",
        desk.written()
    );
    assert_eq!(desk.files(), ["notes.md"]);
}

#[test]
fn a_setting_that_may_not_have_arrived_is_not_set_again_by_itself() {
    let mut desk = to_be_set();
    let held = desk.hold_request(Kind::SendInput);
    let offer = pick(desk.card(), &model("haiku"));
    desk.app.press(&offer);
    desk.w.until_held(&held);
    desk.w.lose(held);
    desk.w.advance(60_000);
    assert_eq!(desk.was_told(), []);
    let not_done = desk.card().not_done.clone().expect("it says so");
    assert_eq!(not_done.why, None);
    // It shows soon enough if it did arrive.
    desk.runs_on("haiku", "default", "default");
    assert_eq!(desk.card().not_done, None);
}

#[test]
fn picking_what_is_in_force_asks_for_nothing() {
    let mut desk = to_be_set();
    assert_eq!(pick(desk.card(), &model("opus")), Offer::Hidden);
    desk.on_card(CardAct::Set(model("opus")));
    desk.on_card(CardAct::Set(model("gpt")));
    desk.on_card(CardAct::Set(permission("default")));
    assert_eq!(desk.was_told(), []);
}

#[test]
fn a_value_nobody_listed_is_shown_as_it_is() {
    let mut desk = to_be_set();
    desk.runs_on("sonnet-next", "default", "default");
    assert_eq!(model_in_force(desk.card()), Some("sonnet-next"));
    let models = &desk.card().runs_on.models;
    let unlisted = models.iter().filter(|one| one.choice.unlisted);
    assert_eq!(unlisted.count(), 1);
    assert_eq!(pick(desk.card(), &model("sonnet-next")), Offer::Hidden);
    desk.set(model("haiku"));
    assert_eq!(desk.was_told().len(), 1);
}

#[test]
fn nothing_can_be_set_before_the_agent_says_what_it_offers() {
    let desk = at_the_desk();
    let runs = &desk.card().runs_on;
    assert!(runs.models.iter().all(|one| one.pick == Offer::Hidden));
    assert_eq!(runs.next, Offer::Hidden);
}

#[test]
fn what_an_agent_offers_comes_once_its_device_is_back() {
    let mut desk = far_away();
    let offers_read = desk.hold_request(Kind::GetBlob);
    let mut desk = with_offers(desk);
    desk.w.lose(offers_read);
    let models = &desk.card().runs_on.models;
    assert!(!models.iter().any(|one| one.choice.value == "haiku"));
    let (a, b) = (desk.studio, desk.here);
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    desk.w.mend(a, b);
    desk.w.advance(60_000);
    assert!(matches!(
        pick(desk.card(), &model("haiku")),
        Offer::Ready(_)
    ));
}

#[test]
fn picking_the_permission_it_would_go_back_to_ends_the_planning() {
    let mut desk = to_be_set();
    desk.set(SettingChange::Mode("plan".to_owned()));
    desk.runs_on("opus", "default", "plan");
    desk.set(permission("default"));
    assert_eq!(desk.was_told()[1..], [set_permission("default")]);
}

#[test]
fn one_key_steps_through_what_still_asks_and_planning() {
    let mut desk = to_be_set();
    let next = |desk: &mut Desk| {
        let offer = desk.card().runs_on.next.clone();
        desk.press(&offer);
        desk.was_told().pop().unwrap()
    };
    assert_eq!(next(&mut desk), set_permission("acceptEdits"));
    desk.runs_on("opus", "acceptEdits", "default");
    let plan = Asked::Mode(wire::SetMode {
        value: "plan".to_owned(),
    });
    assert_eq!(next(&mut desk), plan);
    desk.runs_on("opus", "acceptEdits", "plan");
    assert_eq!(next(&mut desk), set_permission("default"));
}

#[test]
fn a_bare_command_opens_the_list_it_names_and_a_pick_closes_it() {
    let mut desk = to_be_set();
    desk.say("/model");
    assert_eq!(desk.heard(), [""; 0]);
    assert_eq!(desk.card().picking, Some(AgentSetting::Model));
    desk.set(model("haiku"));
    assert_eq!(desk.card().picking, None);
    desk.say("/effort");
    assert_eq!(desk.card().picking, Some(AgentSetting::Effort));
    desk.on_card(CardAct::StopPicking);
    assert_eq!(desk.card().picking, None);
}

#[test]
fn its_settings_open_at_the_first_list_there_is_and_are_put_away() {
    let desk = at_the_desk();
    let nothing = &desk.card().runs_on;
    assert!(nothing.models.is_empty() && nothing.efforts.is_empty());
    assert_eq!(nothing.settings, Offer::Hidden, "there is nothing to show");
    let mut desk = with_offers(desk);
    assert_eq!(desk.card().stop_picking, Offer::Hidden);
    let settings = desk.card().runs_on.settings.clone();
    desk.press(&settings);
    assert_eq!(desk.card().picking, Some(AgentSetting::Model));
    let put_away = desk.card().stop_picking.clone();
    desk.press(&put_away);
    assert_eq!(desk.card().picking, None);
    desk.press(&settings);
    desk.press(&settings);
    assert_eq!(desk.card().picking, None, "pressed again, it closes");
}

#[test]
fn an_exited_agent_is_not_set() {
    let mut desk = to_be_set();
    let before = pick(desk.card(), &model("haiku"));
    desk.agent_does(&[Step::Exit { code: 0 }]);
    assert_eq!(pick(desk.card(), &model("haiku")), Offer::Hidden);
    desk.app.press_stale(before.ready().unwrap().clone());
    desk.w.settle();
    assert_eq!(desk.card().not_done, None);
}

// --- what runs in the background ---------------------------------------------------------

#[test]
fn stopping_a_job_asks_first_and_stops_only_that_one() {
    let mut desk = while_it_works();
    desk.runs_jobs(vec![job("a", "just watch"), job("b", "just serve")]);
    let stop_b = desk.card().jobs[1].stop.clone();
    desk.press(&stop_b);
    let question = desk.card().stopping.clone().expect("it asks");
    assert_eq!(question.job.as_deref(), Some("just serve"));
    desk.press(&question.keep);
    assert_eq!(desk.card().stopping, None);
    assert_eq!(desk.was_told(), []);
    desk.press(&stop_b);
    desk.press(&question.stop);
    assert_eq!(desk.was_told(), [stop("b")]);
    assert_eq!(desk.card().stopping, None);
    let stopping = BackgroundJob {
        stopping: true,
        ..job("b", "just serve")
    };
    desk.runs_jobs(vec![job("a", "just watch"), stopping]);
    let b = &desk.card().jobs[1];
    assert!(b.stopping);
    assert_eq!(b.stop, Offer::Hidden);
    assert!(matches!(desk.card().jobs[0].stop, Offer::Ready(_)));
}

#[test]
fn a_job_that_would_not_stop_says_why_and_can_be_tried_again() {
    let mut desk = while_it_works();
    let refused = BackgroundJob {
        stop_error: "it is busy".to_owned(),
        ..job("a", "just watch")
    };
    desk.runs_jobs(vec![refused]);
    let line = desk.card().jobs[0].clone();
    assert_eq!(line.refused.as_deref(), Some("it is busy"));
    desk.press(&line.stop);
    let question = desk.card().stopping.clone().expect("it asks again");
    desk.press(&question.stop);
    assert_eq!(desk.was_told(), [stop("a")]);
}

#[test]
fn the_question_goes_with_a_job_that_ended_meanwhile() {
    let mut desk = while_it_works();
    desk.runs_jobs(vec![job("a", "just watch")]);
    let line = desk.card().jobs[0].clone();
    desk.press(&line.stop);
    let question = desk.card().stopping.clone().unwrap();
    desk.runs_jobs(vec![]);
    assert_eq!(desk.card().stopping, None);
    desk.app.press_stale(question.stop.ready().unwrap().clone());
    desk.w.settle();
    assert_eq!(desk.was_told(), []);
}

#[test]
fn a_job_leads_to_the_step_that_started_it() {
    let mut desk = while_it_works();
    desk.agent_does(&[tool()]);
    let rows = desk.pane().rows.iter();
    let step = rows.map(|row| row.id.clone()).next_back().unwrap();
    desk.runs_jobs(vec![BackgroundJob {
        item_key: step.clone(),
        ..job("a", "just watch")
    }]);
    let show = desk.card().jobs[0].show.clone();
    assert_eq!(
        show,
        Offer::Ready(Act::Feed(desk.chat.clone(), FeedAct::Step(step)))
    );
}

// --- the agents it started ----------------------------------------------------------------

#[test]
fn an_agent_inside_another_is_reached_and_left_with_one_press_each() {
    let mut desk = while_it_works();
    let inside = desk.studio.starts_inside(&desk.agent, "look-around");
    let line = desk.card().subagents[0].clone();
    assert_eq!(line.card.agent, inside);
    desk.press(&line.go);
    let chat = desk.studio.chat(&inside);
    assert_eq!(desk.app.screen().frame.chat.as_ref(), Some(&chat));
    let card = desk.app.screen().chats[&chat].card.clone().unwrap();
    let parent = card.parent.expect("it was started by another");
    desk.press(&parent.go);
    assert_eq!(desk.app.screen().frame.chat.as_ref(), Some(&desk.chat));
}

#[test]
fn one_that_waits_on_the_person_comes_first_and_one_that_is_over_is_put_aside() {
    let mut desk = while_it_works();
    let one = desk.studio.starts(&desk.agent, desk.studio, "one");
    for child in ["two", "three"] {
        desk.studio.starts_inside(&desk.agent, child);
    }
    desk.studio.asks_inside(&desk.agent, "three", "leave");
    desk.studio.agent_does(&one, &[Step::Exit { code: 0 }]);
    desk.w.settle();
    desk.w.advance(5_000);
    let names = |lines: &[app_core::card::RelatedAgent]| -> Vec<String> {
        lines.iter().map(|line| line.card.name.clone()).collect()
    };
    let card = desk.card();
    assert_eq!(names(&card.subagents), ["three", "two"]);
    assert_eq!(names(&card.over), ["one"]);
    let waits = LiveWork::Waiting {
        name: Some("three".to_owned()),
        count: 1,
    };
    assert_eq!(card.live, Some(waits));
}

#[test]
fn an_agent_inside_another_takes_no_words_and_stops_where_its_provider_lets_it() {
    let mut desk = while_it_works();
    let inside = desk.studio.starts_inside(&desk.agent, "look-around");
    let chat = desk.studio.chat(&inside);
    desk.open(&chat);
    let pane = |desk: &Desk| desk.app.screen().chats[&chat].parts.clone();
    assert_eq!(pane(&desk).composer.field, None);
    assert_eq!(pane(&desk).card.unwrap().stop_agent, Offer::Hidden);
    let own = BackgroundJob {
        kind: BackgroundKind::Subagent as i32,
        ..job("look-around", "look around")
    };
    let stands = with_jobs(vec![own]);
    desk.studio
        .stands_inside(&desk.agent, "look-around", &stands);
    let offered = pane(&desk).card.unwrap();
    assert_eq!(offered.jobs, [], "it is no job of its own");
    // Both ways to stop it ask first, and what was asked is put away with
    // nothing stopped.
    for stops in [&offered.stop_agent, &pane(&desk).composer.stop] {
        desk.press(stops);
        assert_eq!(desk.was_told(), []);
        let question = pane(&desk).card.unwrap().stopping.expect("it asks");
        assert_eq!(question.job, None, "it is about the agent itself");
        desk.press(&question.keep);
        assert_eq!(pane(&desk).card.unwrap().stopping, None);
    }
    desk.press(&offered.stop_agent);
    let question = pane(&desk).card.unwrap().stopping.expect("it asks");
    desk.press(&question.stop);
    assert_eq!(desk.was_told(), [stop("look-around")]);
}

// --- the card itself -------------------------------------------------------------------------

#[test]
fn what_is_folded_stays_folded_in_every_chat_and_in_the_next_run() {
    let mut desk = while_it_works();
    desk.runs_jobs(vec![job("a", "just watch")]);
    let other = desk.studio.agent("write-docs");
    desk.studio
        .agent_stands(&other, &with_jobs(vec![job("b", "just serve")]));
    let fold = desk.section(Section::Background).fold;
    desk.press(&fold);
    assert!(desk.section(Section::Background).folded);
    let mut desk = desk.quit_and_open();
    assert!(desk.section(Section::Background).folded);
    desk.chat = desk.studio.chat(&other);
    desk.open(&desk.chat.clone());
    assert!(desk.section(Section::Background).folded);
    let fold = desk.section(Section::Background).fold;
    desk.press(&fold);
    assert!(!desk.section(Section::Background).folded);
}

#[test]
fn a_fold_never_hides_what_needs_the_person() {
    let desk = while_it_works();
    let server = |status: ToolServerStatus| ToolServer {
        name: "tickets".to_owned(),
        status: status as i32,
        error: String::new(),
    };
    let servers = |servers: Vec<ToolServer>| Snapshot {
        tool_servers: servers,
        ..Default::default()
    };
    let sign_in = servers(vec![server(ToolServerStatus::NeedsAuth)]);
    desk.studio.agent_stands(&desk.agent, &sign_in);
    assert_eq!(desk.section(Section::Background).urgent, None);
    let both = [ToolServerStatus::NeedsAuth, ToolServerStatus::Failed];
    let both = servers(both.map(server).to_vec());
    desk.studio.agent_stands(&desk.agent, &both);
    let background = desk.section(Section::Background);
    assert_eq!(background.urgent, Some(Urgent::Server));
    assert_eq!(background.count, 0);
    assert!(!desk.card().servers[0].needs_auth, "the failed one first");
    desk.studio.starts_inside(&desk.agent, "look-around");
    assert_eq!(desk.section(Section::Subagents).urgent, None);
    desk.studio.asks_inside(&desk.agent, "look-around", "leave");
    let urgent = desk.section(Section::Subagents).urgent;
    assert_eq!(urgent, Some(Urgent::Waiting));
}

#[test]
fn a_task_list_left_unfinished_is_under_way_only_while_the_agent_works() {
    let mut desk = while_it_works();
    assert_eq!(desk.card().sections, []);
    let half = with_tasks(&[TaskListStatus::Completed, TaskListStatus::InProgress]);
    desk.studio.agent_stands(&desk.agent, &half);
    assert_eq!(desk.section(Section::Tasks).count, 1);
    let live = LiveWork::Tasks { done: 1, total: 2 };
    assert_eq!(desk.card().live, Some(live));
    desk.agent_does(&[Step::TurnEnd]);
    assert_eq!(desk.card().live, None);
    assert_eq!(desk.section(Section::Tasks).count, 1);
}

#[test]
fn it_is_this_devices_folder_only_on_the_agents_own_device() {
    assert!(at_the_desk().card().works_in.here);
    assert!(!far_away().card().works_in.here);
}

#[test]
fn a_card_that_would_only_name_a_folder_elsewhere_is_not_worth_showing() {
    assert!(at_the_desk().card().worth_showing, "its folder opens here");
    let mut desk = far_away();
    assert!(!desk.card().works_in.repository);
    assert!(!desk.card().worth_showing);
    let half = with_tasks(&[TaskListStatus::Completed, TaskListStatus::InProgress]);
    desk.studio.agent_stands(&desk.agent, &half);
    desk.w.settle();
    assert!(desk.card().worth_showing, "it has a task list");
}

// --- the card that is pulled in ------------------------------------------------------------------

impl<const PANE: bool> Other<PANE> {
    fn card(&self) -> &CardView {
        self.pane().card.as_ref().expect("the chat has a card")
    }

    /// Something goes live in this agent's chat, with the person in it.
    fn goes_live(&mut self, agent: &AgentKey) {
        self.open(agent);
        self.studio
            .agent_stands(agent, &with_jobs(vec![job("a", "just watch")]));
    }
}

#[test]
fn its_edge_says_in_words_what_goes_live_for_a_moment() {
    let mut phone = on_a_phone();
    assert!(!phone.card().speaks && !phone.card().open);
    let agent = phone.agent.clone();
    phone.goes_live(&agent);
    assert_eq!(phone.card().live, Some(LiveWork::Background(1)));
    assert!(phone.card().speaks);
    phone.w.advance(2_000);
    assert!(!phone.card().speaks);
    // More of the same is no news. Somebody who waits is.
    phone.studio.starts_inside(&agent, "look-around");
    assert!(!phone.card().speaks);
    phone.studio.asks_inside(&agent, "look-around", "leave");
    assert!(phone.card().speaks);
}

#[test]
fn its_edge_says_no_more_once_the_person_goes_on() {
    let mut phone = on_a_phone();
    let quote = MessageAct::Quote {
        words: "on".to_owned(),
        at: None,
    };
    for scrolls in [true, false] {
        let agent = phone.studio.agent(&format!("scrolls {scrolls}"));
        phone.goes_live(&agent);
        assert!(phone.card().speaks && phone.card().teaches);
        let chat = phone.studio.chat(&agent);
        phone.app.press_stale(match scrolls {
            true => Act::Card(chat, CardAct::GoneOn),
            false => Act::Composer(chat, ComposerAct::Write(quote.clone())),
        });
        assert!(!phone.card().speaks && !phone.card().teaches);
        assert_eq!(phone.card().live, Some(LiveWork::Background(1)));
    }
}

#[test]
fn how_it_is_pulled_in_is_shown_once_a_chat_in_three_chats_at_most() {
    let mut phone = on_a_phone();
    let mut shown = Vec::new();
    for name in ["one", "two", "three", "four"] {
        let agent = phone.studio.agent(name);
        phone.goes_live(&agent);
        shown.push(phone.card().teaches);
        phone.w.advance(2_000);
        phone.studio.agent_stands(&agent, &with_jobs(vec![]));
        phone.goes_live(&agent);
        assert!(phone.card().speaks && !phone.card().teaches);
    }
    assert_eq!(shown, [true, true, true, false]);
}

#[test]
fn how_it_is_pulled_in_is_never_shown_to_somebody_who_has_done_it() {
    let mut phone = on_a_phone();
    let turn = phone.card().turn.clone();
    phone.press(&turn);
    assert!(phone.card().open);
    let other = phone.studio.agent("write-docs");
    phone.goes_live(&other);
    assert!(phone.card().speaks && !phone.card().teaches);
    // It starts shut in every chat, and has nothing to fold.
    assert!(!phone.card().open);
    assert_eq!(phone.card().sections[0].fold, Offer::Hidden);
}

// --- a pane the person opens ---------------------------------------------------------------------

#[test]
fn each_chat_keeps_its_own_pane_open_or_not_with_its_own_folds() {
    let mut terminal = in_a_terminal();
    let (one, other) = (terminal.agent.clone(), terminal.studio.agent("write-docs"));
    terminal.goes_live(&other);
    terminal.goes_live(&one);
    let fold = terminal.card().sections[0].fold.clone();
    terminal.press(&fold);
    let turn = terminal.card().turn.clone();
    terminal.press(&turn);
    terminal.open(&other);
    assert!(!terminal.card().open && !terminal.card().sections[0].folded);
    terminal.app = terminal.w.relaunch(terminal.app);
    terminal.open(&one);
    assert!(terminal.card().open && terminal.card().sections[0].folded);
    let turn = terminal.card().turn.clone();
    terminal.press(&turn);
    assert!(!terminal.card().open);
}
