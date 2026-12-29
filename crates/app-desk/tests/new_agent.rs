//! Starting an agent, from its first words until it has them.

use app_core::accounts::AccountsAct;
use app_core::card::AgentSetting;
use app_core::composer::{ComposerAct, Notice};
use app_core::kit::{ChatId, Effect, FileBytes, HostNews, Input, Kind};
use app_core::message::{MessageAct, NotAttachedWhy, Picked};
use app_core::new_agent::{
    AgentChoice, DeviceChoice, FolderGroupOf, FoldersAct, FoldersView, Manner, NewAgentAct,
    NewAgentView, Offered, PlaceRow, RunsIn, StartPoint, UnsureStart, WhyNot,
};
use app_core::{Act, ChatPane, FieldId, NewAgentPick, Offer, Page, RowKind, Why};
use app_desk::{Beside, DeskConfig, DeskCore, DeskIntent, PickerAct, PickerRow, PickerWay, Rail};
use app_test::TestApp;
use app_world::{Machine, Step, World};
use ui_format::ProsePart;
use ui_state::AgentKey;
use wire::ByteKey;

/// A person on their laptop, with a second device in reach.
struct Desk {
    w: World,
    laptop: Machine,
    studio: Machine,
    app: TestApp<DeskCore>,
}

/// An agent has worked in `web` on the laptop, and one in `api` on studio,
/// both of them repositories as far as anyone looks.
fn two_devices() -> Desk {
    let mut w = World::new(1);
    let (laptop, studio) = (w.machine("laptop"), w.machine("studio"));
    w.pair(laptop, studio);
    for (at, folder) in [(laptop, "web"), (studio, "api")] {
        at.write(&format!("{folder}/.git/HEAD"), "ref: refs/heads/main\n");
        at.agent_in(&format!("{folder}-first"), &format!("~/{folder}"));
    }
    let app = w.attach::<DeskCore>(laptop);
    let mut desk = Desk {
        w,
        laptop,
        studio,
        app,
    };
    desk.w.settle();
    desk.open_page();
    desk
}

impl Desk {
    fn profile(&self) -> ByteKey {
        ByteKey(self.laptop.profile())
    }

    fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn act(&mut self, act: NewAgentAct) {
        let profile = self.profile();
        self.go(Act::NewAgent(profile, act));
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    /// Opens the page, in the one profile there is.
    fn open_page(&mut self) {
        self.go(Act::Accounts(AccountsAct::Switch(self.profile())));
        self.go(DeskIntent::OpenPage(Page::NewAgent));
    }

    /// Away from the page, to another part of the window.
    fn leave(&mut self) {
        self.go(DeskIntent::OpenPage(Page::Devices));
    }

    fn page(&self) -> &NewAgentView {
        let page = self.app.screen().pages.new_agent.as_ref();
        page.expect("the New Agent page is open")
    }

    fn field(&self) -> FieldId {
        FieldId::NewAgent(self.profile())
    }

    fn write(&mut self, text: &str) {
        let field = self.field();
        self.app.type_into(&field, text);
    }

    fn written(&self) -> String {
        self.app.written(&self.field()).text
    }

    fn name(&mut self, text: &str) {
        let field = FieldId::NewAgentName(self.profile());
        self.app.type_into(&field, text);
    }

    /// Presses Start, and lets nothing happen yet.
    fn press_start(&mut self) {
        let start = self.page().start.clone();
        self.app.press(&start);
    }

    /// Writes a message and starts an agent with it.
    fn start(&mut self, text: &str) {
        self.write(text);
        self.press_start();
        self.w.settle();
    }

    // --- where and what -------------------------------------------------------

    fn device(&self, name: &str) -> &DeviceChoice {
        let mut devices = self.page().devices.iter();
        devices.find(|at| at.name == name).expect("it is listed")
    }

    fn on(&mut self, name: &str) {
        let pick = self.device(name).pick.clone();
        self.press(&pick);
    }

    /// The device the agent would start on.
    fn place(&self) -> Option<&str> {
        let mut devices = self.page().devices.iter();
        devices.find(|at| at.chosen).map(|at| at.name.as_str())
    }

    fn folder(&self) -> Option<&str> {
        self.page().folder.as_ref().map(|at| at.name.as_str())
    }

    fn agents(&self) -> Vec<&str> {
        let agents = self.page().agents.iter();
        agents.map(|at| at.name.as_str()).collect()
    }

    fn agent(&self) -> &AgentChoice {
        let mut agents = self.page().agents.iter();
        agents.find(|at| at.chosen).expect("one is chosen")
    }

    fn pick_agent(&mut self, name: &str) {
        let mut agents = self.page().agents.iter();
        let agent = agents.find(|at| at.name == name).expect("it is offered");
        let pick = agent.pick.clone();
        self.press(&pick);
    }

    fn pick(&mut self, pick: NewAgentPick) {
        let agent = self.agent().agent.clone();
        self.act(NewAgentAct::Pick { agent, pick });
    }

    fn model(&self) -> &str {
        let settings = self.agent().settings.as_ref().expect("it was said");
        let model = settings.models.iter().find(|model| model.current);
        &model.expect("one is current").value
    }

    fn effort(&self) -> &str {
        let settings = self.agent().settings.as_ref().expect("it was said");
        let effort = settings.efforts.iter().find(|effort| effort.current);
        &effort.expect("one is current").value
    }

    fn permission(&self) -> &str {
        let settings = self.agent().settings.as_ref().expect("it was said");
        let permission = settings.permissions.iter().find(|at| at.current);
        &permission.expect("one is current").value
    }

    fn plans(&self) -> bool {
        let settings = self.agent().settings.as_ref().expect("it was said");
        let mut modes = settings.modes.iter();
        modes.any(|mode| mode.current && mode.value == wire::permissions::PLAN)
    }

    // --- the chooser ----------------------------------------------------------

    fn choose(&mut self) {
        let choose = self.page().choose_folder.clone();
        self.press(&choose);
    }

    fn folders(&self) -> &FoldersView {
        let folders = self.page().folders.as_ref();
        folders.expect("the chooser is open")
    }

    fn look_for(&mut self, text: &str) {
        let field = FieldId::NewAgentFolder(self.profile());
        self.app.write_over(&field, text);
        self.w.settle();
    }

    fn rows(&self) -> Vec<&PlaceRow> {
        let groups = self.folders().groups.iter();
        groups.flat_map(|group| &group.rows).collect()
    }

    fn row(&self, name: &str) -> &PlaceRow {
        let rows = self.rows();
        let mut rows = rows.into_iter();
        rows.find(|row| called(row) == name).expect("it is listed")
    }

    fn listed(&self) -> Vec<String> {
        self.rows().into_iter().map(called).collect()
    }

    fn lit(&self) -> String {
        let rows = self.rows();
        let mut rows = rows.into_iter();
        rows.find(|row| row.lit).map(called).expect("one is lit")
    }

    /// Opens the chooser on every device's folders.
    fn choose_anywhere(&mut self) {
        let choose = self.page().choose_folder_anywhere.clone();
        self.press(&choose);
    }

    /// Takes a folder the chooser lists.
    fn take(&mut self, name: &str) {
        self.choose();
        let press = self.row(name).press.clone();
        self.press(&press);
    }

    // --- what came of it ------------------------------------------------------

    /// The agents this device knows of, newest first, without those there
    /// were from the start.
    fn started(&self) -> Vec<AgentKey> {
        let all = [self.laptop, self.studio].map(|at| at.agents());
        let all = all.into_iter().flatten();
        all.filter(|agent| !self.name_of(agent).ends_with("-first"))
            .collect()
    }

    fn name_of(&self, agent: &AgentKey) -> String {
        self.runs(agent).name_of(agent)
    }

    fn runs(&self, agent: &AgentKey) -> Machine {
        match agent.host == self.laptop.host_id() {
            true => self.laptop,
            false => self.studio,
        }
    }

    /// The one agent this test started.
    fn only(&self) -> AgentKey {
        let started = self.started();
        assert_eq!(started.len(), 1, "one agent was started");
        started.into_iter().next().unwrap()
    }

    fn row_of(&self, agent: &AgentKey) -> wire::Agent {
        self.runs(agent).row_of(agent)
    }

    fn heard(&self, agent: &AgentKey) -> Vec<String> {
        self.runs(agent).prompts_of(agent)
    }

    /// The chat in front.
    fn chat(&self) -> Option<ChatId> {
        let frame = &self.app.screen().frame;
        frame.chat.clone().filter(|_| frame.rail == Rail::Agents)
    }

    fn pane(&self) -> &ChatPane {
        let chat = self.chat().expect("a chat is open");
        let pane = self.app.screen().chats.get(&chat);
        pane.expect("it is on screen")
    }

    /// Writes in the chat in front and sends it.
    fn say(&mut self, text: &str) {
        self.write_in_chat(text);
        let send = self.pane().composer.send.clone();
        self.press(&send);
    }

    fn write_in_chat(&mut self, text: &str) {
        let field = FieldId::Message(self.chat().expect("a chat is open"));
        self.app.type_into(&field, text);
    }

    fn written_in_chat(&self) -> String {
        let field = FieldId::Message(self.chat().expect("a chat is open"));
        self.app.written(&field).text
    }

    /// What the chat in front reads, whoever said it.
    fn drawn(&self) -> Vec<String> {
        let rows = self.pane().rows.iter();
        rows.filter_map(|row| match &row.kind {
            RowKind::Prompt { text, .. } | RowKind::Prose { text, .. } => {
                Some(text.iter().filter_map(ProsePart::source).collect())
            }
            _ => None,
        })
        .collect()
    }

    /// The messages the chat in front draws as on their way.
    fn on_their_way(&self) -> Vec<String> {
        let underway = self.pane().composer.underway.iter();
        underway.map(|one| one.words()).collect()
    }

    /// How many files the agent was sent among its messages' words.
    fn files_of(&self, agent: &AgentKey) -> usize {
        let heard = self.heard(agent).concat();
        heard.chars().filter(|c| *c == app_core::kit::FILE).count()
    }

    /// The agents the list shows.
    fn agent_rows(&self) -> Vec<AgentKey> {
        let rows = self.app.screen().agents.iter();
        rows.map(|row| row.row.card.agent.clone()).collect()
    }

    fn quit(mut self) -> Self {
        self.app = self.w.relaunch(self.app);
        self.go(Act::Accounts(AccountsAct::Switch(self.profile())));
        self
    }

    // --- files ----------------------------------------------------------------

    fn attach(&mut self, name: &str, mime: &str, size: u64) -> Vec<Effect> {
        let file = Picked {
            source: 1,
            name: name.to_owned(),
            mime: mime.to_owned(),
            size,
        };
        self.app.effects();
        self.act(NewAgentAct::Write(MessageAct::Attach {
            files: vec![file],
            at: None,
            over: 0,
        }));
        self.app.effects()
    }

    fn file_is(&mut self, read: Result<&[u8], &str>) {
        self.app.step(Input::FileRead {
            source: 1,
            read: read
                .map(|bytes| FileBytes::of(bytes.to_vec()))
                .map_err(str::to_owned),
        });
        self.w.settle();
    }

    fn attach_in_chat(&mut self, name: &str, bytes: &[u8]) {
        let file = Picked {
            source: 1,
            name: name.to_owned(),
            mime: "text/plain".to_owned(),
            size: bytes.len() as u64,
        };
        let chat = self.chat().expect("a chat is open");
        self.go(Act::Composer(
            chat,
            ComposerAct::Write(MessageAct::Attach {
                files: vec![file],
                at: None,
                over: 0,
            }),
        ));
        self.file_is(Ok(bytes));
    }

    fn attach_notes(&mut self) {
        self.attach("notes.txt", "text/plain", 5);
        self.file_is(Ok(b"notes"));
    }
}

fn called(row: &PlaceRow) -> String {
    let path = row.folder.shown.trim_end_matches('/');
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn refused(page: &NewAgentView) -> &str {
    match &page.why {
        Some(WhyNot::Refused(words)) => words,
        other => panic!("the device refused it: {other:?}"),
    }
}

// --- the page ----------------------------------------------------------------

#[test]
fn writing_starts_before_any_device_is_listed_and_the_page_then_takes_this_one() {
    let mut desk = two_devices();
    desk.app = desk.w.attach::<DeskCore>(desk.laptop);
    let list = desk.w.hold_reply(&desk.app, Kind::Inventory, desk.laptop);
    desk.open_page();
    desk.write("fix the login");
    assert_eq!(desk.page().start, Offer::Disabled(Why::NoDevice));
    assert_eq!(desk.page().devices, []);

    desk.w.release(list);
    desk.w.settle();
    assert_eq!(desk.written(), "fix the login");
    assert_eq!(desk.place(), Some("laptop"));
    assert!(matches!(desk.page().start, Offer::Ready(_)));
}

#[test]
fn it_begins_on_this_device_where_an_agent_last_started_with_the_agent_last_at_work() {
    let mut desk = two_devices();
    assert_eq!((desk.place(), desk.folder()), (Some("laptop"), Some("web")));
    assert_eq!(desk.agent().name, "Claude");
    desk.leave();

    desk.w.advance(1_000);
    desk.laptop.write("docs/index.md", "# Docs\n");
    let docs = desk.laptop.agent_of("codex", "docs-first", "~/docs");
    desk.laptop.say(&docs, "write the docs");
    desk.w.settle();
    desk.open_page();
    assert_eq!(desk.folder(), Some("docs"));
    assert_eq!(desk.agent().name, "Codex");
}

#[test]
fn the_agent_shown_stays_while_another_gets_to_work() {
    let mut desk = two_devices();
    desk.w.advance(1_000);
    desk.studio.agent_of("codex", "other-first", "~/api");
    desk.w.settle();
    assert_eq!(desk.agent().name, "Claude");
}

#[test]
fn a_device_out_of_reach_is_listed_with_why_and_cannot_be_picked() {
    let mut desk = two_devices();
    desk.w.cut(desk.laptop, desk.studio);
    desk.w.settle();
    let studio = desk.device("studio");
    assert_eq!(studio.pick, Offer::Disabled(Why::OutOfReach));
    assert!(!matches!(studio.reach, app_core::Reach::Online(_)));

    let device = studio.device.clone();
    desk.act(NewAgentAct::OnDevice(device));
    assert_eq!(desk.place(), Some("laptop"));
}

#[test]
fn a_device_that_goes_out_of_reach_turns_start_off_until_it_is_back_and_changes_nothing() {
    let mut desk = two_devices();
    desk.on("studio");
    desk.pick(NewAgentPick::Model(Some("sonnet".to_owned())));
    desk.write("fix the login");
    desk.w.cut(desk.laptop, desk.studio);
    desk.w.settle();
    assert_eq!(desk.page().start, Offer::Disabled(Why::OutOfReach));
    assert_eq!((desk.place(), desk.folder()), (Some("studio"), Some("api")));
    assert_eq!(
        (desk.written().as_str(), desk.model()),
        ("fix the login", "sonnet")
    );

    desk.w.mend(desk.laptop, desk.studio);
    desk.w.settle();
    assert!(matches!(desk.page().start, Offer::Ready(_)));
}

#[test]
fn a_message_written_for_a_device_since_unpaired_waits_for_another_to_be_picked() {
    let mut desk = two_devices();
    desk.on("studio");
    desk.write("fix the login");
    desk.laptop.unpair(desk.studio);
    desk.w.settle();
    assert!(desk.page().device_gone);
    assert_eq!((desk.place(), desk.folder()), (None, None));
    assert!(matches!(desk.page().start, Offer::Disabled(_)));
    assert_eq!(desk.written(), "fix the login");

    desk.on("laptop");
    assert!(!desk.page().device_gone);
    assert!(matches!(desk.page().start, Offer::Ready(_)));
}

#[test]
fn what_a_device_could_not_be_asked_is_asked_once_it_is_back() {
    let mut desk = two_devices();
    let asked = desk
        .w
        .hold_request(&desk.app, Kind::GetCatalogue, desk.studio);
    desk.on("studio");
    desk.w.lose(asked);
    desk.w.cut(desk.laptop, desk.studio);
    desk.w.settle();
    assert_eq!(desk.agent().offered, Offered::Unavailable);

    desk.w.mend(desk.laptop, desk.studio);
    desk.w.settle();
    assert_eq!(desk.agent().offered, Offered::Said);
    assert_eq!(desk.model(), "opus");
}

#[test]
fn another_device_brings_its_own_folder_and_its_own_settings() {
    let mut desk = two_devices();
    desk.pick(NewAgentPick::Model(Some("sonnet".to_owned())));
    desk.pick(NewAgentPick::Permission(Some(
        "bypassPermissions".to_owned(),
    )));
    desk.write("fix the login");
    desk.on("studio");
    assert_eq!(desk.folder(), Some("api"));
    assert_eq!((desk.model(), desk.permission()), ("opus", "default"));

    desk.press_start();
    desk.w.settle();
    let agent = desk.only();
    assert_eq!(agent.host, desk.studio.host_id());
    let api = desk.studio.home().join("api");
    assert_eq!(desk.row_of(&agent).folder, api.to_str().unwrap());
}

#[test]
fn a_late_answer_from_the_device_left_changes_nothing() {
    let mut desk = two_devices();
    let late = desk
        .w
        .hold_reply(&desk.app, Kind::GetCatalogue, desk.studio);
    desk.on("studio");
    desk.on("laptop");
    desk.pick(NewAgentPick::Model(Some("sonnet".to_owned())));
    let before = desk.page().clone();
    desk.w.release(late);
    desk.w.settle();
    assert_eq!(desk.page(), &before);
}

#[test]
fn another_agent_starts_on_its_own_settings() {
    let mut desk = two_devices();
    desk.pick(NewAgentPick::Permission(Some(
        "bypassPermissions".to_owned(),
    )));
    assert_eq!(desk.agents(), ["Claude", "Codex"]);
    desk.pick_agent("Codex");
    assert_eq!((desk.model(), desk.permission()), ("gpt-5", "auto"));
    desk.pick_agent("Claude");
    assert_eq!((desk.model(), desk.permission()), ("opus", "default"));
}

#[test]
fn what_the_page_shows_is_what_the_agent_runs_on() {
    let mut desk = two_devices();
    desk.pick(NewAgentPick::Effort(Some("high".to_owned())));
    desk.pick(NewAgentPick::Model(Some("sonnet".to_owned())));
    desk.pick(NewAgentPick::Permission(Some(
        "bypassPermissions".to_owned(),
    )));
    // The effort was the other model's.
    let shown = (desk.model(), desk.effort(), desk.permission());
    assert_eq!(shown, ("sonnet", "medium", "bypassPermissions"));

    desk.start("fix the login");
    let settings = desk.runs(&desk.only()).started_with(&desk.only());
    assert_eq!(settings.model.as_deref(), Some("sonnet"));
    assert_eq!(settings.permission.as_deref(), Some("bypassPermissions"));
}

#[test]
fn a_new_agents_chat_says_what_it_was_asked_to_run_on_until_it_is_up() {
    let mut desk = two_devices();
    desk.pick(NewAgentPick::Model(Some("sonnet".to_owned())));
    let effort = desk.effort().to_owned();
    let settings = desk.agent().settings.as_ref().unwrap();
    let model = settings.models.iter().find(|model| model.current).unwrap();
    let shown = (Some(model.display_name.clone()), Some(effort));
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("fix the login");
    let says = |desk: &Desk| {
        let card = desk.pane().card.as_ref().expect("it has a card");
        let controls = &card.runs_on.controls;
        (controls.model.clone(), controls.effort.clone())
    };
    assert_eq!(says(&desk), shown);
    desk.w.release(made);
    desk.w.settle();
    assert_eq!(says(&desk), shown);
}

#[test]
fn a_permission_picked_where_planning_is_one_takes_its_place() {
    let mut desk = two_devices();
    let step = desk.page().step.clone();
    desk.press(&step);
    assert!(desk.plans());
    desk.pick(NewAgentPick::Permission(Some(
        "bypassPermissions".to_owned(),
    )));
    assert_eq!(
        (desk.plans(), desk.permission()),
        (false, "bypassPermissions")
    );
    desk.start("fix the login");
    let settings = desk.runs(&desk.only()).started_with(&desk.only());
    assert_eq!(settings.permission.as_deref(), Some("bypassPermissions"));
    assert_eq!(settings.mode, None);
}

#[test]
fn a_setting_picked_for_an_agent_no_longer_shown_is_not_taken() {
    let mut desk = two_devices();
    desk.pick_agent("Codex");
    let pick = NewAgentPick::Permission(Some("bypassPermissions".to_owned()));
    let agent = "claude".to_owned();
    desk.act(NewAgentAct::Pick { agent, pick });
    assert_eq!(desk.permission(), "auto");
}

#[test]
fn the_agent_picker_stays_open_through_choosing_an_agent_and_closes_on_a_setting() {
    let mut desk = two_devices();
    assert!(!desk.page().picking);
    let open = desk.page().turn_picker.clone();
    desk.press(&open);
    assert!(desk.page().picking);
    desk.pick_agent("Codex");
    assert!(desk.page().picking);
    desk.pick(NewAgentPick::Model(Some("gpt-5".to_owned())));
    assert!(!desk.page().picking);
    let open = desk.page().turn_picker.clone();
    desk.press(&open);
    let close = desk.page().turn_picker.clone();
    desk.press(&close);
    assert!(!desk.page().picking);
}

#[test]
fn an_agent_that_is_lit_shows_its_models_and_is_chosen_with_what_is_picked_of_it() {
    let mut desk = two_devices();
    let open = desk.page().turn_picker.clone();
    desk.press(&open);
    let picker = |desk: &Desk| desk.app.screen().frame.picker.clone().expect("it is open");
    let of_claude = picker(&desk).models;
    assert!(of_claude.iter().any(|it| it.chosen));
    desk.go(DeskIntent::Picker(PickerAct::Move(PickerWay::Left)));
    desk.go(DeskIntent::Picker(PickerAct::Move(PickerWay::Down)));
    let lit = picker(&desk);
    assert!(lit.agents[1].lit && lit.agents[0].chosen);
    assert_ne!(lit.models, of_claude);
    assert!(!lit.models.iter().any(|it| it.chosen), "none is in force");
    assert_eq!(desk.agent().name, "Claude");
    let last = lit.models.last().unwrap().choice.clone();
    desk.go(DeskIntent::Picker(PickerAct::Point(PickerRow::Model(
        last.value.clone(),
    ))));
    let Some(Beside::Effort(effort)) = picker(&desk).beside.first().map(|it| it.what.clone())
    else {
        panic!("its efforts come first");
    };
    let pick = PickerRow::Effort(effort.value.clone());
    desk.go(DeskIntent::Picker(PickerAct::Pick(pick)));
    assert_eq!(desk.agent().name, "Codex");
    assert_eq!(
        (desk.model(), desk.effort()),
        (&*last.value, &*effort.value)
    );
    assert!(desk.app.screen().frame.picker.is_none());
}

#[test]
fn the_panel_opens_at_the_permission_in_force_and_return_leaves_it() {
    let mut desk = two_devices();
    let lit = |desk: &Desk| {
        let picker = desk.app.screen().frame.picker.clone().expect("it is open");
        let lit = picker.beside.into_iter().find(|it| it.lit);
        let lit = lit.expect("one of them is lit");
        assert!(matches!(lit.what, Beside::Permission(_)));
        lit
    };
    let open = || DeskIntent::Picker(PickerAct::PickFrom(AgentSetting::Permission));
    desk.go(open());
    let in_force = lit(&desk);
    assert!(in_force.chosen);
    desk.go(DeskIntent::Picker(PickerAct::Enter));
    assert!(desk.app.screen().frame.picker.is_none());
    desk.go(open());
    assert_eq!(lit(&desk).what, in_force.what);
}

#[test]
fn a_model_and_permission_picked_are_the_devices_next_time_from_anywhere() {
    let mut desk = two_devices();
    desk.on("studio");
    desk.pick(NewAgentPick::Model(Some("sonnet".to_owned())));
    desk.pick(NewAgentPick::Permission(Some(
        "bypassPermissions".to_owned(),
    )));
    desk.start("fix the login");

    desk.laptop = desk.studio;
    desk.app = desk.w.attach::<DeskCore>(desk.studio);
    desk.open_page();
    assert_eq!(
        (desk.model(), desk.permission()),
        ("sonnet", "bypassPermissions")
    );
}

#[test]
fn an_agent_starts_on_its_devices_defaults_where_its_offer_cannot_be_had() {
    let mut desk = two_devices();
    let asked = desk
        .w
        .hold_request(&desk.app, Kind::GetCatalogue, desk.studio);
    desk.on("studio");
    assert_eq!(desk.agent().offered, Offered::Asking);
    desk.w.lose(asked);
    desk.w.settle();
    assert_eq!(desk.agent().offered, Offered::Unavailable);
    desk.start("fix the login");
    assert_eq!(desk.heard(&desk.only()), ["fix the login"]);
}

#[test]
fn a_name_that_is_not_allowed_is_said_before_anything_starts() {
    let mut desk = two_devices();
    desk.write("fix the login");
    desk.name("修复登录");
    let problem = desk.page().name_problem.expect("it is not a name");
    assert_eq!(desk.page().start, Offer::Disabled(Why::NotAName(problem)));
    assert_eq!(desk.written(), "fix the login");

    let field = FieldId::NewAgentName(desk.profile());
    desk.app.write_over(&field, "fix-login");
    desk.press_start();
    desk.w.settle();
    assert_eq!(desk.name_of(&desk.only()), "fix-login");
}

#[test]
fn nothing_starts_with_nothing_written() {
    let mut desk = two_devices();
    desk.write("  \n");
    assert_eq!(desk.page().start, Offer::Disabled(Why::NothingWritten));
    assert_eq!(desk.page().enter, Offer::Disabled(Why::NothingWritten));
}

#[test]
fn an_app_whose_start_is_a_button_starts_an_agent_with_nothing_to_say_to_it() {
    let mut desk = two_devices();
    let manner = Manner {
        needs_words: false,
        ..Manner::default()
    };
    desk.app = desk.w.attach_with(
        desk.laptop,
        DeskConfig {
            manner,
            ..DeskConfig::default()
        },
    );
    desk.open_page();
    desk.press_start();
    desk.w.settle();
    let agent = desk.only();
    assert_eq!(desk.chat(), Some(desk.laptop.chat(&agent)));
    assert_eq!(desk.heard(&agent), Vec::<String>::new());
}

#[test]
fn an_app_started_in_a_folder_starts_its_agents_there_with_the_first_there_is() {
    let mut desk = two_devices();
    desk.laptop.agent_of("codex", "other-first", "~/web");
    let tools = desk.laptop.home().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let manner = Manner {
        last_at_work: false,
        folder: Some(tools.to_str().unwrap().to_owned()),
        ..Manner::default()
    };
    desk.app = desk.w.attach_with(
        desk.laptop,
        DeskConfig {
            manner,
            ..DeskConfig::default()
        },
    );
    desk.open_page();
    assert_eq!(
        (desk.folder(), &*desk.agent().name),
        (Some("tools"), "Claude")
    );
    desk.on("studio");
    assert_eq!(desk.folder(), Some("api"));
}

/// An agent program the person added to the device.
fn aider(images: bool) -> wire::ProviderOnHost {
    wire::ProviderOnHost {
        provider: "aider".to_owned(),
        installed: true,
        signed_in: Some(true),
        descriptor: Some(wire::ProviderDescriptor {
            name: "Aider".to_owned(),
            ..wire::ProviderDescriptor::default()
        }),
        capabilities: Some(wire::AgentCapabilities {
            images,
            ..wire::AgentCapabilities::default()
        }),
        ..wire::ProviderOnHost::default()
    }
}

#[test]
fn every_agent_a_device_offers_is_listed_by_the_name_it_gives_it() {
    let mut desk = two_devices();
    desk.laptop.says_of_provider(aider(true));
    assert_eq!(desk.agents(), ["Claude", "Codex", "Aider"]);
    desk.on("studio");
    assert_eq!(desk.agents(), ["Claude", "Codex"]);
}

#[test]
fn an_agent_picked_that_its_device_stops_offering_gives_way_and_is_named() {
    let mut desk = two_devices();
    desk.laptop.says_of_provider(aider(true));
    desk.pick_agent("Aider");
    desk.write("fix the login");
    let start = desk.page().start.clone();
    desk.laptop.says_no_more_of("aider");
    desk.w.settle();
    assert_eq!(desk.agent().name, "Claude");
    assert_eq!(desk.page().gave_way.as_deref(), Some("Aider"));

    // A press as it changed starts nothing in its place.
    let Offer::Ready(start) = start else {
        panic!("it could start");
    };
    desk.go(start);
    assert_eq!(desk.started(), []);
    assert_eq!(desk.written(), "fix the login");
}

#[test]
fn an_agent_signed_out_says_how_to_sign_in_and_can_be_started() {
    let mut desk = two_devices();
    let mut codex = desk.laptop.provider("codex").unwrap();
    codex.signed_in = Some(false);
    desk.laptop.says_of_provider(codex.clone());
    desk.pick_agent("Codex");
    let hint = codex.descriptor.unwrap().sign_in_hint;
    assert!(!hint.is_empty());
    assert_eq!(desk.agent().signed_out, Some(hint));
    desk.write("fix the login");
    assert!(matches!(desk.page().start, Offer::Ready(_)));
}

#[test]
fn a_picture_for_an_agent_that_takes_none_is_said_before_anything_starts() {
    let mut desk = two_devices();
    desk.laptop.says_of_provider(aider(false));
    desk.write("read this ");
    desk.attach("shot.png", "image/png", 8);
    desk.file_is(Ok(b"\x89PNG\r\n\x1a\n"));
    assert!(matches!(desk.page().start, Offer::Ready(_)));
    desk.pick_agent("Aider");
    assert_eq!(desk.page().start, Offer::Disabled(Why::NoImages));
    assert_eq!(desk.page().chips.len(), 1);
}

#[test]
fn a_phone_begins_on_the_first_device_in_reach_and_on_none_where_there_is_none() {
    let mut w = World::new(1);
    let (phone, attic) = (w.phone("phone"), w.machine("attic"));
    let mut desk = Desk {
        app: w.attach::<DeskCore>(phone),
        w,
        laptop: phone,
        studio: attic,
    };
    desk.w.settle();
    desk.open_page();
    assert_eq!((desk.page().devices.len(), desk.place()), (0, None));
    assert_eq!(desk.page().start, Offer::Disabled(Why::NoDevice));

    desk.w.pair(phone, attic);
    let studio = desk.w.machine("studio");
    desk.w.pair(phone, studio);
    desk.leave();
    desk.w.cut(phone, attic);
    desk.app = desk.w.attach::<DeskCore>(phone);
    desk.w.settle();
    desk.open_page();
    assert_eq!(desk.place(), Some("studio"));
}

// --- the folder --------------------------------------------------------------

#[test]
fn the_folders_kept_come_before_those_used_lately_each_once() {
    let mut desk = two_devices();
    for folder in ["docs", "site"] {
        desk.w.advance(1_000);
        desk.laptop.write(&format!("{folder}/a.md"), "a");
        desk.laptop
            .agent_in(&format!("{folder}-first"), &format!("~/{folder}"));
    }
    desk.laptop.write("old/a.md", "a");
    desk.laptop.used_outside("old");
    desk.laptop.used_outside("web");
    desk.w.settle();
    desk.choose();
    let place = desk.folders().places[1].show.clone();
    desk.press(&place);
    assert_eq!(desk.listed(), ["site", "docs", "web", "old"]);

    let keep = desk.row("docs").keep.clone();
    desk.press(&keep);
    assert_eq!(desk.listed(), ["docs", "site", "web", "old"]);
    let groups = &desk.folders().groups;
    let of: Vec<_> = groups.iter().map(|group| group.of.clone()).collect();
    assert_eq!(of, [FolderGroupOf::Kept, FolderGroupOf::Lately]);

    let remove = desk.row("site").remove.clone();
    desk.press(&remove);
    assert_eq!(desk.listed(), ["docs", "web", "old"]);
}

#[test]
fn closing_the_chooser_takes_nothing() {
    let mut desk = two_devices();
    let before = desk.folder().map(str::to_owned);
    desk.choose();
    let close = desk.folders().close.clone();
    desk.press(&close);
    assert!(desk.page().folders.is_none());
    assert_eq!(desk.folder().map(str::to_owned), before);
}

#[test]
fn what_another_device_does_to_the_folders_shows_in_an_open_chooser() {
    let mut desk = two_devices();
    desk.on("studio");
    desk.choose();
    desk.w.advance(1_000);
    desk.studio.write("docs/a.md", "a");
    desk.studio.agent_in("docs-first", "~/docs");
    desk.w.settle();
    assert_eq!(desk.listed(), ["docs", "api"]);
}

#[test]
fn a_folder_the_device_would_not_keep_stays_where_it_was_and_the_reason_is_said() {
    let mut desk = two_devices();
    desk.choose_anywhere();
    let keep = desk.row("web").keep.clone();
    let asked = desk.w.hold_request(&desk.app, Kind::PinFolder, desk.laptop);
    desk.press(&keep);
    desk.w.lose(asked);
    desk.w.settle();
    assert_eq!(desk.page().folder_not_changed, Some(WhyNot::NotKnown));
    assert!(matches!(desk.row("web").keep, Offer::Ready(_)));
    // Choosing a folder does not answer it.
    let press = desk.row("api").press.clone();
    desk.press(&press);
    assert!(desk.page().folder_not_changed.is_some());
    let put_away = desk.page().put_away.clone();
    desk.press(&put_away);
    assert_eq!(desk.page().folder_not_changed, None);
}

#[test]
fn words_in_any_order_find_a_folder_on_every_device() {
    let mut desk = two_devices();
    desk.studio.write("work/web-tools/a.md", "a");
    desk.studio.agent_in("tools-first", "~/work/web-tools");
    desk.w.settle();
    desk.choose_anywhere();
    desk.look_for("tools web");
    assert_eq!(desk.listed(), ["web-tools"]);
    desk.look_for("web");
    assert_eq!(desk.listed(), ["web", "web-tools"]);

    let press = desk.row("web-tools").press.clone();
    desk.press(&press);
    assert_eq!(
        (desk.place(), desk.folder()),
        (Some("studio"), Some("web-tools"))
    );
    assert_eq!(desk.page().folders, None);
}

#[test]
fn a_path_is_completed_as_it_is_typed_and_only_a_folder_that_is_there_is_taken() {
    let mut desk = two_devices();
    desk.laptop.write("work/amux/a.md", "a");
    desk.laptop.write("work/notes.txt", "a");
    desk.choose();
    desk.look_for("~/work/");
    assert_eq!(desk.listed(), ["amux"]);
    desk.look_for("~/work/am");
    assert!(desk.folders().take.is_none());
    desk.look_for("~/work/nothing");
    assert_eq!(desk.folders().missing.as_deref(), Some("~/work/nothing"));
    assert_eq!(desk.folders().enter, Offer::Hidden);

    desk.look_for("~/work/amux");
    let take = desk.folders().take.clone().expect("it is there");
    desk.press(&take.take);
    assert_eq!(desk.folder(), Some("amux"));
    desk.start("fix the login");
    let amux = desk.laptop.home().join("work").join("amux");
    assert_eq!(desk.row_of(&desk.only()).folder, amux.to_str().unwrap());
}

#[test]
fn a_devices_folders_are_walked_from_its_home() {
    let mut desk = two_devices();
    desk.laptop.write("work/amux/a.md", "a");
    desk.choose();
    let one = desk.folders().places[1].show.clone();
    desk.press(&one);
    let browse = desk.folders().browse.clone();
    desk.press(&browse);
    assert_eq!(desk.listed(), ["web", "work"]);
    let work = desk.row("work").press.clone();
    desk.press(&work);
    assert_eq!(desk.listed(), ["amux"]);
    let amux = desk.row("amux").look_in.clone();
    desk.press(&amux);
    let up = desk.folders().up.clone();
    desk.press(&up);
    assert_eq!(desk.listed(), ["amux"]);
    let take = desk.folders().take.clone().expect("the one looked in");
    desk.press(&take.take);
    assert_eq!(desk.folder(), Some("work"));
}

#[test]
fn what_return_takes_stays_on_its_folder_as_the_list_changes() {
    let mut desk = two_devices();
    desk.w.advance(1_000);
    desk.laptop.write("docs/a.md", "a");
    desk.laptop.agent_in("docs-first", "~/docs");
    desk.w.settle();
    desk.choose_anywhere();
    let before = desk.listed();
    desk.act(NewAgentAct::Folders(FoldersAct::Move(1)));
    let lit = desk.lit();
    assert_eq!(lit, before[1]);

    desk.w.advance(1_000);
    desk.studio.write("site/a.md", "a");
    desk.studio.agent_in("site-first", "~/site");
    desk.w.settle();
    assert_eq!(
        (desk.listed()[0].as_str(), desk.lit()),
        ("site", lit.clone())
    );
    let enter = desk.folders().enter.clone();
    desk.press(&enter);
    assert_eq!(desk.folder(), Some(lit.as_str()));
}

#[test]
fn each_place_to_list_folders_from_says_what_kind_of_device_it_is() {
    let mut desk = two_devices();
    desk.choose();
    let places = desk.folders().places.iter();
    let places: Vec<_> = places.map(|at| (at.name.as_str(), at.platform)).collect();
    assert_eq!(
        places,
        [
            ("", None),
            ("laptop", Some(wire::Platform::Macos)),
            ("studio", Some(wire::Platform::Macos))
        ]
    );
}

#[test]
fn a_device_that_cannot_show_its_folders_says_so_and_is_asked_again() {
    let mut desk = two_devices();
    desk.on("studio");
    let asked = desk
        .w
        .hold_request(&desk.app, Kind::ListFolder, desk.studio);
    desk.choose();
    let studio = desk.folders().places.iter().find(|at| at.name == "studio");
    let show = studio.unwrap().show.clone();
    desk.press(&show);
    let browse = desk.folders().browse.clone();
    desk.w.lose(asked);
    desk.press(&browse);
    assert!(desk.folders().problem.is_some());

    let again = desk.folders().ask_again.clone();
    desk.press(&again);
    assert_eq!(desk.folders().problem, None);
    assert_eq!(desk.listed(), ["api"]);
}

#[test]
fn an_agent_asked_for_in_a_folder_starts_there_with_what_was_already_written() {
    let mut desk = two_devices();
    desk.write("fix the login");
    desk.leave();
    desk.studio.write("site/a.md", "a");
    let site = desk.studio.home().join("site");
    let in_folder = |desk: &Desk| NewAgentAct::InFolder {
        device: ByteKey(desk.studio.host_id()),
        path: site.to_str().unwrap().to_owned(),
        in_repository: None,
    };
    desk.act(in_folder(&desk));
    desk.open_page();
    assert_eq!(
        (desk.place(), desk.folder()),
        (Some("studio"), Some("site"))
    );
    assert_eq!(desk.written(), "fix the login");

    // One never started is not where the next one goes.
    let field = desk.field();
    desk.app.write_over(&field, "");
    desk.leave();
    desk.open_page();
    assert_eq!((desk.place(), desk.folder()), (Some("laptop"), Some("web")));
}

#[test]
fn return_asks_for_a_folder_where_there_is_none() {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let app = w.attach::<DeskCore>(laptop);
    let mut desk = Desk {
        w,
        laptop,
        studio: laptop,
        app,
    };
    desk.w.settle();
    desk.open_page();
    desk.write("fix the login");
    assert_eq!(desk.page().start, Offer::Disabled(Why::NoFolder));
    let enter = desk.page().enter.clone();
    desk.press(&enter);
    assert!(desk.page().folders.is_some());
    assert_eq!(desk.laptop.agents(), []);
}

#[test]
fn it_begins_in_the_first_folder_a_device_lists_where_nothing_was_started() {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    laptop.write("old/a.md", "a");
    laptop.used_outside("old");
    let app = w.attach::<DeskCore>(laptop);
    let mut desk = Desk {
        w,
        laptop,
        studio: laptop,
        app,
    };
    desk.w.settle();
    desk.open_page();
    assert_eq!(desk.folder(), Some("old"));
}

// --- a workspace of its own ----------------------------------------------------

#[test]
fn a_new_worktree_is_made_where_the_folder_is_a_repository_and_stays_chosen() {
    let mut desk = two_devices();
    desk.laptop.write("plain/a.md", "a");
    desk.w.advance(1_000);
    desk.laptop.agent_in("plain-first", "~/plain");
    desk.w.settle();
    desk.act(NewAgentAct::RunIn(RunsIn::NewWorktree));
    desk.take("plain");
    let mut places = desk.page().places.iter();
    assert!(!places.any(|at| at.place == RunsIn::NewWorktree));
    desk.laptop.repo("web");
    desk.take("web");
    assert_eq!(desk.page().place, RunsIn::NewWorktree);
    desk.start("fix the login");
    let folder = desk.row_of(&desk.only()).folder;
    assert_ne!(folder, desk.laptop.home().join("web").to_str().unwrap());
    assert!(std::path::Path::new(&folder).is_dir());
}

#[test]
fn a_new_worktree_is_not_asked_for_outside_a_repository() {
    let mut desk = two_devices();
    desk.laptop.write("plain/a.md", "a");
    desk.w.advance(1_000);
    desk.laptop.agent_in("plain-first", "~/plain");
    desk.w.settle();
    desk.act(NewAgentAct::RunIn(RunsIn::NewWorktree));
    desk.take("plain");
    desk.start("fix the login");
    let plain = desk.laptop.home().join("plain");
    assert_eq!(desk.row_of(&desk.only()).folder, plain.to_str().unwrap());
}

#[test]
fn nothing_starts_where_the_workspace_could_not_be_made() {
    let mut desk = two_devices();
    desk.laptop.write("bare/a.md", "a");
    desk.laptop.git("bare", &["init", "--quiet"]);
    desk.w.advance(1_000);
    desk.laptop.agent_in("bare-first", "~/bare");
    desk.w.settle();
    desk.take("bare");
    desk.act(NewAgentAct::RunIn(RunsIn::NewWorktree));
    desk.start("fix the login");
    assert!(!refused(desk.page()).is_empty());
    assert_eq!(desk.page().place, RunsIn::NewWorktree);
    assert_eq!(desk.written(), "fix the login");
    assert_eq!(desk.started(), []);
}

/// Its device makes it at once, and finds only then that there is no such
/// branch: that is no more a start than one it refused.
#[test]
fn one_that_ends_before_it_was_at_work_is_back_on_the_page_with_all_that_was_written() {
    let mut desk = two_devices();
    desk.laptop.repo("shop");
    desk.laptop
        .git("shop", &["remote", "add", "origin", "/nowhere/shop.git"]);
    desk.w.advance(1_000);
    desk.laptop.agent_in("shop-first", "~/shop");
    desk.w.settle();
    desk.take("shop");
    let before = desk.agent_rows().len();
    desk.act(NewAgentAct::RunIn(RunsIn::NewWorktree));
    desk.act(NewAgentAct::StartFrom(StartPoint::Branch("nope".into())));
    desk.write("fix the login ");
    desk.attach_notes();
    desk.press_start();
    desk.w.settle();

    assert_eq!((desk.chat(), desk.agent_rows().len()), (None, before));
    assert!(desk.written().starts_with("fix the login"));
    assert_eq!(desk.page().chips.len(), 1);
    let said = desk.page().notice.clone().expect("it says why");
    assert!(said.title.contains("no branch nope"), "{said:?}");
    assert_eq!(desk.page().why, None, "said once");
    desk.press(&said.buttons[0].act);
    assert!(desk.page().start_from.as_ref().unwrap().open);
    desk.act(NewAgentAct::StartFrom(StartPoint::Usual));
    desk.press_start();
    desk.w.settle();
    assert_eq!(desk.agent_rows().len(), before + 1);
    assert_eq!(desk.files_of(&desk.only()), 1);
}

/// What it asked of is not on its device's list: it looks, and knows it from
/// then on.
#[test]
fn a_folder_nobody_worked_in_yet_is_of_its_repository_all_the_same() {
    let mut desk = two_devices();
    desk.laptop.repo("fresh");
    let fresh = desk.laptop.home().join("fresh");
    desk.act(NewAgentAct::InFolder {
        device: ByteKey(desk.laptop.host_id()),
        path: fresh.to_str().unwrap().to_owned(),
        in_repository: None,
    });
    let page = desk.page();
    assert!(page.folder.as_ref().unwrap().mark.is_some());
    assert!(page.places.iter().any(|at| at.place == RunsIn::NewWorktree));
}

// --- keeping what was written --------------------------------------------------

#[test]
fn what_is_written_waits_with_its_choices_while_the_person_is_elsewhere() {
    let mut desk = two_devices();
    desk.on("studio");
    desk.pick_agent("Codex");
    desk.pick(NewAgentPick::Model(Some("gpt-5-mini".to_owned())));
    desk.write("fix the login\nand the logout");
    desk.attach_notes();
    desk.leave();
    let waiting = desk.app.screen().frame.waiting.as_deref();
    assert_eq!(waiting, Some("fix the login and the logout notes.txt"));

    desk.open_page();
    assert_eq!((desk.place(), desk.folder()), (Some("studio"), Some("api")));
    assert_eq!((&*desk.agent().name, desk.model()), ("Codex", "gpt-5-mini"));
    assert_eq!(desk.page().chips.len(), 1);
}

#[test]
fn a_page_left_with_nothing_written_is_fresh_the_next_time() {
    let mut desk = two_devices();
    desk.pick(NewAgentPick::Permission(Some(
        "bypassPermissions".to_owned(),
    )));
    desk.on("studio");
    desk.leave();
    assert_eq!(desk.app.screen().frame.waiting, None);
    desk.open_page();
    assert_eq!(
        (desk.place(), desk.permission()),
        (Some("laptop"), "default")
    );
}

#[test]
fn what_is_written_is_there_after_quitting_with_its_file_and_where_it_was_to_run() {
    let mut desk = two_devices();
    desk.on("studio");
    desk.pick(NewAgentPick::Model(Some("sonnet".to_owned())));
    desk.name("fix-login");
    desk.write("fix the login");
    desk.attach_notes();
    desk.w.advance(1_000);

    let mut desk = desk.quit();
    let waiting = desk.app.screen().frame.waiting.as_deref();
    assert_eq!(waiting, Some("fix the login notes.txt"));
    desk.open_page();
    assert_eq!((desk.place(), desk.model()), (Some("studio"), "sonnet"));
    desk.press_start();
    desk.w.settle();
    let agent = desk.only();
    assert_eq!(desk.name_of(&agent), "fix-login");
    assert_eq!(desk.heard(&agent).len(), 1);
    assert_eq!(desk.files_of(&agent), 1);
}

#[test]
fn the_last_words_for_a_new_agent_are_there_after_quitting() {
    let mut desk = two_devices();
    desk.write("fix the login");
    desk.app.host(HostNews::Quitting);
    let mut desk = desk.quit();
    desk.open_page();
    assert_eq!(desk.written(), "fix the login");
}

#[test]
fn words_typed_before_what_was_kept_is_read_go_after_it() {
    let mut desk = two_devices();
    desk.write("kept");
    desk.w.advance(1_000);
    desk.w.settle();
    let mut desk = desk.quit();
    desk.open_page();
    desk.write(" typed");
    assert_eq!(desk.written(), "kept typed");
}

// --- files -------------------------------------------------------------------

#[test]
fn a_file_goes_with_the_first_message_and_one_taken_out_does_not() {
    let mut desk = two_devices();
    desk.write("read ");
    desk.attach_notes();
    let field = desk.field();
    let with_file = desk.app.written(&field);
    desk.app.write_over(&field, "read");
    desk.app.edit_field(&field, with_file);
    desk.press_start();
    desk.w.settle();
    assert_eq!(desk.files_of(&desk.only()), 1);

    desk.open_page();
    desk.write("write ");
    desk.attach_notes();
    let field = desk.field();
    desk.app.write_over(&field, "write");
    desk.press_start();
    desk.w.settle();
    let agent = desk.started().pop().unwrap();
    assert_eq!(desk.files_of(&agent), 0);
}

#[test]
fn a_file_that_cannot_go_is_said_at_once_and_the_words_stay() {
    let mut desk = two_devices();
    desk.write("read this");
    desk.attach("film.mov", "video/quicktime", 1 << 40);
    let unattached = desk.page().unattached.clone().expect("it is too large");
    assert_eq!(unattached.name, "film.mov");
    assert!(matches!(unattached.why, NotAttachedWhy::TooLarge { .. }));

    desk.attach("locked.txt", "text/plain", 5);
    assert_eq!(desk.page().start, Offer::Disabled(Why::StillAttaching));
    desk.file_is(Err("may not be read"));
    let unattached = desk.page().unattached.clone().expect("it was not read");
    assert_eq!(unattached.name, "locked.txt");
    assert_eq!(desk.written(), "read this");
}

// --- the press ---------------------------------------------------------------

#[test]
fn the_chat_and_the_row_are_there_at_the_press_and_stay_one_agent() {
    let mut desk = two_devices();
    desk.go(DeskIntent::OpenPage(Page::Fleet));
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("fix the login");
    let chat = desk.chat().expect("its chat is open");
    assert_eq!(desk.app.screen().pages.new_agent, None);
    assert_eq!(desk.on_their_way(), ["fix the login"]);
    let rows = desk.agent_rows();
    assert_eq!(rows.iter().filter(|row| **row == chat.agent).count(), 1);
    let before = rows.len();

    desk.w.release(made);
    desk.w.settle();
    assert_eq!(desk.only(), chat.agent);
    assert_eq!(desk.agent_rows().len(), before);
    assert_eq!(desk.drawn(), ["fix the login"]);
    assert_eq!(desk.heard(&chat.agent), ["fix the login"]);
    desk.laptop.agent_says(&chat.agent, "done");
    desk.w.settle();
    assert_eq!(desk.drawn(), ["fix the login", "done"]);
}

#[test]
fn pressing_start_twice_makes_one_agent() {
    let mut desk = two_devices();
    desk.write("fix the login");
    let start = desk.page().start.clone();
    desk.app.press(&start);
    if let Offer::Ready(act) = start {
        desk.app.press_stale(act);
    }
    desk.w.settle();
    desk.only();
}

#[test]
fn a_press_never_starts_what_the_page_no_longer_shows() {
    let mut desk = two_devices();
    desk.write("fix the login");
    let Offer::Ready(start) = desk.page().start.clone() else {
        panic!("it can start");
    };
    desk.on("studio");
    desk.go(start);
    assert_eq!(desk.started(), []);
    assert_eq!(desk.written(), "fix the login");
}

#[test]
fn an_agent_listed_before_its_press_is_answered_is_the_same_one() {
    let mut desk = two_devices();
    let answer = desk.w.hold_reply(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("fix the login");
    assert_eq!(desk.drawn(), ["fix the login"]);
    desk.w.release(answer);
    desk.w.settle();
    assert_eq!(desk.chat().unwrap().agent, desk.only());
    assert_eq!(desk.drawn(), ["fix the login"]);
    assert_eq!(desk.heard(&desk.only()), ["fix the login"]);
}

#[test]
fn what_is_sent_while_the_agent_is_made_follows_the_first_message_in_order() {
    let mut desk = two_devices();
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("one");
    desk.say("two");
    desk.say("three");
    desk.write_in_chat("four");
    desk.w.release(made);
    desk.w.settle();
    let agent = desk.only();
    for _ in 0..2 {
        desk.laptop.agent_says(&agent, "ok");
        desk.w.settle();
    }
    assert_eq!(desk.heard(&agent), ["one", "two", "three"]);
    assert_eq!(desk.written_in_chat(), "four");

    desk.w.advance(1_000);
    let mut desk = desk.quit();
    desk.go(DeskIntent::OpenChat(desk.laptop.chat(&agent)));
    assert_eq!(desk.written_in_chat(), "four");
}

#[test]
fn a_file_put_in_the_new_chat_is_stored_before_its_message_goes() {
    let mut desk = two_devices();
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("one");
    desk.attach_in_chat("notes.txt", b"notes");
    let send = desk.pane().composer.send.clone();
    desk.press(&send);
    let chat = desk.chat().unwrap();
    let stored = desk.w.hold_request(&desk.app, Kind::PutBlob, &chat.agent);
    desk.w.release(made);
    desk.w.settle();
    assert_eq!(desk.heard(&chat.agent), ["one"]);
    desk.w.release(stored);
    desk.w.settle();
    desk.laptop.agent_says(&chat.agent, "ok");
    desk.w.settle();
    assert_eq!(desk.files_of(&chat.agent), 1);
}

#[test]
fn an_agent_is_made_and_gets_its_message_though_the_person_went_elsewhere() {
    let mut desk = two_devices();
    desk.on("studio");
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.studio);
    desk.write("fix the login");
    desk.attach_notes();
    desk.press_start();
    desk.w.settle();
    desk.leave();
    desk.w.release(made);
    desk.w.settle();
    let agent = desk.only();
    assert_eq!(desk.files_of(&agent), 1);
    assert_eq!(desk.chat(), None);
}

#[test]
fn the_next_page_is_empty_in_the_same_place() {
    let mut desk = two_devices();
    desk.studio.repo("api");
    desk.on("studio");
    desk.pick_agent("Codex");
    desk.pick(NewAgentPick::Permission(Some("full-access".to_owned())));
    desk.act(NewAgentAct::RunIn(RunsIn::NewWorktree));
    desk.name("fix-login");
    desk.start("fix the login");
    desk.open_page();
    assert_eq!((desk.place(), desk.folder()), (Some("studio"), Some("api")));
    assert_eq!(
        (&*desk.agent().name, desk.permission()),
        ("Codex", "full-access")
    );
    assert_eq!(desk.page().place, RunsIn::NewWorktree);
    assert!(desk.page().blank);
    let name = FieldId::NewAgentName(desk.profile());
    assert_eq!(desk.app.written(&name).text, "");
}

#[test]
fn two_starts_are_each_answered_for_themselves() {
    let mut desk = two_devices();
    let first = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("one");
    let one = desk.chat().unwrap();
    desk.open_page();
    desk.on("studio");
    desk.start("two");
    let two = desk.chat().unwrap();
    assert_eq!(desk.heard(&two.agent), ["two"]);
    desk.w.release(first);
    desk.w.settle();
    assert_eq!(desk.heard(&one.agent), ["one"]);
    assert_eq!(desk.chat(), Some(two));
}

#[test]
fn another_app_sees_one_agent_with_its_first_message() {
    let mut desk = two_devices();
    let mut there = desk.w.attach::<DeskCore>(desk.studio);
    there.press_stale(DeskIntent::OpenPage(Page::Fleet));
    desk.w.settle();
    desk.start("fix the login");
    let agent = desk.only();
    there.press_stale(DeskIntent::OpenChat(desk.studio.chat(&agent)));
    desk.w.settle();
    std::mem::swap(&mut desk.app, &mut there);
    assert_eq!(desk.drawn(), ["fix the login"]);
    let rows = desk.agent_rows();
    assert_eq!(rows.iter().filter(|row| **row == agent).count(), 1);
}

// --- refused -----------------------------------------------------------------

/// The folder the agent is to start in goes as the person presses Start.
fn folder_goes(desk: &Desk, at: Machine, folder: &str) {
    let home = at.home();
    std::fs::rename(home.join(folder), home.join(format!("{folder}-moved"))).unwrap();
    let _ = desk;
}

#[test]
fn a_refused_start_is_back_on_the_page_as_it_was_sent_with_the_reason() {
    let mut desk = two_devices();
    desk.go(DeskIntent::OpenPage(Page::Fleet));
    desk.on("studio");
    desk.pick(NewAgentPick::Model(Some("sonnet".to_owned())));
    desk.pick(NewAgentPick::Permission(Some(
        "bypassPermissions".to_owned(),
    )));
    desk.name("fix-login");
    desk.write("fix the login ");
    desk.attach_notes();
    folder_goes(&desk, desk.studio, "api");
    let before = desk.agent_rows().len();
    desk.press_start();
    desk.w.settle();

    assert_eq!(desk.chat(), None);
    assert_eq!(desk.agent_rows().len(), before);
    assert!(refused(desk.page()).contains("api"));
    assert_eq!((desk.place(), desk.folder()), (Some("studio"), Some("api")));
    assert_eq!(
        (desk.model(), desk.permission()),
        ("sonnet", "bypassPermissions")
    );
    assert!(desk.written().starts_with("fix the login"));
    assert_eq!(desk.page().chips.len(), 1);
    let name = FieldId::NewAgentName(desk.profile());
    assert_eq!(desk.app.written(&name).text, "fix-login");

    // The reason was about that folder.
    desk.on("laptop");
    assert_eq!(desk.page().why, None);
    desk.press_start();
    desk.w.settle();
    assert_eq!(desk.files_of(&desk.only()), 1);
}

#[test]
fn what_was_written_after_a_refused_start_comes_back_behind_it_in_order() {
    let mut desk = two_devices();
    folder_goes(&desk, desk.laptop, "web");
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("one");
    desk.say("two");
    desk.attach_in_chat("notes.txt", b"notes");
    desk.write_in_chat("three");
    desk.w.release(made);
    desk.w.settle();
    let written = desk.written();
    let words: Vec<&str> = written.split('\n').collect();
    assert_eq!((words[0], words[1]), ("one", "two"));
    assert!(words[2].contains("three"), "{written:?}");
    assert_eq!(desk.page().chips.len(), 1);
}

#[test]
fn a_refused_start_waits_behind_what_is_being_written_and_then_comes_back() {
    let mut desk = two_devices();
    folder_goes(&desk, desk.laptop, "web");
    let first = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("one");
    desk.open_page();
    desk.on("studio");
    desk.write("two");
    desk.w.release(first);
    desk.w.settle();
    assert_eq!((desk.written().as_str(), &desk.page().why), ("two", &None));
    assert_eq!(desk.place(), Some("studio"));
    assert_eq!(desk.page().waiting, 1);

    desk.press_start();
    desk.w.settle();
    desk.open_page();
    assert_eq!(
        (desk.written().as_str(), desk.place()),
        ("one", Some("laptop"))
    );
    assert!(refused(desk.page()).contains("web"));
    assert_eq!(desk.page().waiting, 0);
}

#[test]
fn someone_in_another_chat_is_told_of_a_refused_start_and_not_moved() {
    let mut desk = two_devices();
    folder_goes(&desk, desk.laptop, "web");
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("fix the login");
    let other = desk.studio.agents().remove(0);
    let other = desk.laptop.chat(&other);
    desk.go(DeskIntent::OpenChat(other.clone()));
    desk.w.release(made);
    desk.w.settle();
    assert_eq!(desk.chat(), Some(other));
    assert_eq!(desk.app.screen().pages.new_agent, None);
    let told = desk
        .app
        .screen()
        .frame
        .not_made
        .clone()
        .expect("it is said")
        .not_made;
    assert_eq!(
        (told.begins.as_str(), told.on_page),
        ("fix the login", true)
    );
    desk.open_page();
    assert_eq!(desk.written(), "fix the login");
    assert_eq!(desk.app.screen().frame.not_made, None);
}

#[test]
fn a_refused_start_told_elsewhere_is_put_away_and_what_was_written_still_waits() {
    let mut desk = two_devices();
    folder_goes(&desk, desk.laptop, "web");
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("fix the login");
    let other = desk.studio.agents().remove(0);
    desk.go(DeskIntent::OpenChat(desk.laptop.chat(&other)));
    desk.w.release(made);
    desk.w.settle();
    let told = desk
        .app
        .screen()
        .frame
        .not_made
        .clone()
        .expect("it is said");
    desk.app.press(&told.put_away);
    desk.w.settle();
    assert_eq!(desk.app.screen().frame.not_made, None);
    desk.open_page();
    assert_eq!(desk.written(), "fix the login");
}

#[test]
fn each_profile_has_its_own_page() {
    let mut desk = two_devices();
    let own = desk.laptop;
    let work = own.add_profile("work");
    desk.w.settle();
    desk.write("fix the login");
    desk.laptop = work;
    desk.open_page();
    assert_eq!(desk.written(), "");
    desk.write("write the report");
    desk.laptop = own;
    desk.open_page();
    assert_eq!(desk.written(), "fix the login");
    desk.laptop = work;
    desk.open_page();
    assert_eq!(desk.written(), "write the report");
}

#[test]
fn a_start_refused_after_a_change_of_profile_is_on_its_own_profiles_page() {
    let mut desk = two_devices();
    let own = desk.laptop;
    let work = own.add_profile("work");
    folder_goes(&desk, own, "web");
    let made = desk.w.hold_request(&desk.app, Kind::CreateAgent, own);
    desk.start("fix the login");
    desk.laptop = work;
    desk.open_page();
    desk.w.release(made);
    desk.w.settle();
    assert_eq!(desk.written(), "");
    desk.laptop = own;
    desk.open_page();
    assert_eq!(desk.written(), "fix the login");
    assert!(refused(desk.page()).contains("web"));
}

#[test]
fn refused_starts_are_still_waiting_after_quitting() {
    let mut desk = two_devices();
    folder_goes(&desk, desk.laptop, "web");
    let first = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("one");
    desk.open_page();
    desk.write("two");
    desk.w.release(first);
    desk.w.settle();
    desk.w.advance(1_000);

    let mut desk = desk.quit();
    desk.open_page();
    assert_eq!((desk.written().as_str(), desk.page().waiting), ("two", 1));
    let field = desk.field();
    desk.app.write_over(&field, "");
    desk.leave();
    desk.open_page();
    assert_eq!(desk.written(), "one");
    assert!(refused(desk.page()).contains("web"));
}

#[test]
fn out_of_reach_is_no_longer_said_once_the_device_is_back() {
    let mut desk = two_devices();
    desk.on("studio");
    let asked = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.studio);
    desk.start("fix the login");
    desk.w.cut(desk.laptop, desk.studio);
    desk.w.release(asked);
    desk.w.settle();
    assert!(matches!(desk.page().why, Some(WhyNot::OutOfReach(_))));
    assert_eq!(desk.written(), "fix the login");
    desk.w.mend(desk.laptop, desk.studio);
    desk.w.settle();
    assert_eq!(desk.page().why, None);
    assert!(matches!(desk.page().start, Offer::Ready(_)));
}

// --- an answer that never came -------------------------------------------------

#[test]
fn a_start_whose_answer_was_lost_is_found_and_never_made_twice() {
    let mut desk = two_devices();
    desk.on("studio");
    let answer = desk.w.hold_reply(&desk.app, Kind::CreateAgent, desk.studio);
    desk.start("fix the login");
    desk.w.lose(answer);
    desk.w.settle();
    assert_eq!(desk.chat().unwrap().agent, desk.only());
    assert_eq!(desk.pane().start, None);
    assert_eq!(desk.heard(&desk.only()), ["fix the login"]);
    assert_eq!(desk.drawn(), ["fix the login"]);
}

#[test]
fn a_start_that_never_reached_its_device_comes_back_once_the_device_is() {
    let mut desk = two_devices();
    desk.on("studio");
    let asked = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.studio);
    desk.start("fix the login");
    desk.w.until_held(&asked);
    desk.w.cut(desk.laptop, desk.studio);
    desk.w.lose(asked);
    desk.w.settle();
    // Nobody knows yet: the chat stays and says so.
    assert!(desk.pane().start.is_some());
    assert_eq!(desk.on_their_way(), ["fix the login"]);

    desk.w.mend(desk.laptop, desk.studio);
    desk.w.settle();
    assert_eq!(desk.page().why, Some(WhyNot::Lost));
    assert_eq!(desk.written(), "fix the login");
    assert_eq!(desk.started(), []);
}

/// Studio makes the agent it was asked for, as the link to it breaks before
/// it can say so.
fn made_unheard(desk: &mut Desk) -> UnsureStart {
    desk.on("studio");
    let asked = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.studio);
    desk.start("fix the login");
    desk.w.until_held(&asked);
    desk.w.cut(desk.laptop, desk.studio);
    desk.w.lose(asked);
    desk.w.settle();
    let chat = desk.chat().expect("the chat stays");
    let first = wire::PromptSubmission {
        input_id: b"first".to_vec(),
        prompt: Some(wire::PromptInput {
            text: "fix the login".to_owned(),
            attachments: Vec::new(),
            ..Default::default()
        }),
        ..wire::PromptSubmission::default()
    };
    desk.studio.start_agent(wire::CreateAgentRequest {
        agent_id: chat.agent.agent.clone(),
        folder: "~/api".to_owned(),
        provider: "claude".to_owned(),
        initial_prompt: Some(first),
        ..wire::CreateAgentRequest::default()
    });
    desk.pane().start.clone().expect("nobody knows")
}

#[test]
fn trying_an_unsure_start_again_asks_for_the_same_agent() {
    let mut desk = two_devices();
    let unsure = made_unheard(&mut desk);
    desk.w.mend(desk.laptop, desk.studio);
    desk.app.press(&unsure.try_again);
    desk.w.settle();
    assert_eq!(desk.chat().unwrap().agent, desk.only());
    assert_eq!(desk.heard(&desk.only()), ["fix the login"]);
}

#[test]
fn words_taken_back_while_nobody_knows_start_the_same_agent_when_sent_unchanged() {
    let mut desk = two_devices();
    let unsure = made_unheard(&mut desk);
    desk.press(&unsure.take_back);
    assert_eq!(desk.page().why, Some(WhyNot::NotKnown));
    assert_eq!(desk.written(), "fix the login");

    desk.w.mend(desk.laptop, desk.studio);
    desk.w.settle();
    desk.press_start();
    desk.w.settle();
    assert_eq!(desk.heard(&desk.only()), ["fix the login"]);
}

#[test]
fn a_start_unanswered_as_the_app_quits_is_found_the_next_time() {
    let mut desk = two_devices();
    desk.on("studio");
    let answer = desk.w.hold_reply(&desk.app, Kind::CreateAgent, desk.studio);
    desk.write("fix the login");
    desk.attach_notes();
    desk.press_start();
    desk.w.until_held(&answer);
    let desk = desk.quit();
    // Its message waited for the file, which only this app had: it goes now.
    let agent = desk.only();
    assert_eq!(desk.heard(&agent).len(), 1);
    assert_eq!(desk.files_of(&agent), 1);
}

#[test]
fn a_start_unanswered_as_the_app_quits_is_not_given_back_while_its_device_has_yet_to_list_it() {
    let mut desk = two_devices();
    desk.on("studio");
    let answer = desk.w.hold_reply(&desk.app, Kind::CreateAgent, desk.studio);
    // Studio makes the agent, and its word of it is slow to reach the
    // laptop, which has read studio's agents up to then.
    desk.w.lag(desk.studio, desk.laptop);
    desk.write("fix the login");
    desk.attach_notes();
    desk.press_start();
    desk.w.until_held(&answer);
    let mut desk = desk.quit();
    desk.open_page();
    assert_eq!(desk.page().why, None);
    assert_eq!(desk.written(), "");
    desk.w.catch_up(desk.studio, desk.laptop);
    let agent = desk.only();
    assert_eq!(desk.heard(&agent).len(), 1);
    assert_eq!(desk.files_of(&agent), 1);
}

#[test]
fn a_start_that_never_left_as_the_app_quit_is_back_on_the_page_once_its_device_links_again() {
    let mut desk = two_devices();
    desk.on("studio");
    let asked = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.studio);
    desk.start("fix the login");
    desk.w.until_held(&asked);
    let mut desk = desk.quit();
    desk.open_page();
    // Studio's list, on the link it was asked on, cannot say yet.
    assert_eq!(desk.page().why, None);
    assert_eq!(desk.written(), "");
    desk.w.cut(desk.laptop, desk.studio);
    desk.w.mend(desk.laptop, desk.studio);
    desk.open_page();
    assert_eq!(desk.started(), []);
    assert_eq!(desk.written(), "fix the login");
    assert_eq!(desk.place(), Some("studio"));
    assert_eq!(desk.page().why, Some(WhyNot::Lost));
}

// --- the first message's file ---------------------------------------------------

#[test]
fn a_first_message_whose_file_cannot_be_stored_is_back_in_its_chat_whole() {
    let mut desk = two_devices();
    desk.on("studio");
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.studio);
    desk.write("fix the login ");
    desk.attach_notes();
    desk.press_start();
    desk.w.settle();
    let chat = desk.chat().unwrap();
    let stored = desk.w.hold_request(&desk.app, Kind::PutBlob, &chat.agent);
    desk.w.release(made);
    desk.w.until_held(&stored);
    desk.w.lose(stored);
    desk.w.settle();
    assert_eq!(desk.heard(&chat.agent), Vec::<String>::new());
    assert!(desk.written_in_chat().starts_with("fix the login"));
    assert_eq!(desk.pane().composer.chips.len(), 1);
    assert!(matches!(
        desk.pane().composer.notice,
        Some(Notice::NotAttached(_) | Notice::NotSent(_))
    ));
    let send = desk.pane().composer.send.clone();
    desk.press(&send);
    assert_eq!(desk.files_of(&chat.agent), 1);
}

#[test]
fn a_message_that_came_back_starts_an_exited_agent_only_with_its_file() {
    let mut desk = two_devices();
    desk.on("studio");
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.studio);
    desk.write("fix the login ");
    desk.attach_notes();
    desk.press_start();
    desk.w.settle();
    let chat = desk.chat().unwrap();
    let stored = desk.w.hold_request(&desk.app, Kind::PutBlob, &chat.agent);
    desk.w.release(made);
    desk.w.until_held(&stored);
    desk.w.lose(stored);
    desk.w.settle();
    desk.studio
        .agent_does(&chat.agent, &[Step::Exit { code: 0 }]);
    desk.w.settle();
    desk.w.advance(5_000);

    let written = desk.written_in_chat();
    let stored = desk.w.hold_request(&desk.app, Kind::PutBlob, &chat.agent);
    let send = desk.pane().composer.send.clone();
    desk.app.press(&send);
    desk.w.until_held(&stored);
    desk.w.lose(stored);
    desk.w.settle();
    assert_eq!(desk.heard(&chat.agent), Vec::<String>::new());
    assert_eq!(desk.written_in_chat(), written);
    assert_eq!(desk.pane().composer.chips.len(), 1);
    assert!(matches!(
        desk.pane().composer.notice,
        Some(Notice::NotAttached(_))
    ));

    let send = desk.pane().composer.send.clone();
    desk.press(&send);
    assert_eq!(desk.files_of(&chat.agent), 1);
    assert_eq!(desk.written_in_chat(), "");
}

#[test]
fn a_first_message_that_could_not_go_waits_as_that_agents_draft() {
    let mut desk = two_devices();
    desk.on("studio");
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.studio);
    desk.write("fix the login ");
    desk.attach_notes();
    desk.press_start();
    desk.w.settle();
    let chat = desk.chat().unwrap();
    let stored = desk.w.hold_request(&desk.app, Kind::PutBlob, &chat.agent);
    desk.leave();
    desk.w.release(made);
    desk.w.until_held(&stored);
    desk.w.lose(stored);
    desk.w.settle();
    desk.go(DeskIntent::OpenChat(chat.clone()));
    assert!(desk.written_in_chat().starts_with("fix the login"));
    assert_eq!(desk.heard(&chat.agent), Vec::<String>::new());
}

// --- one like another -----------------------------------------------------------

#[test]
fn an_agent_like_another_takes_its_place_and_settings_which_nobody_picked() {
    let mut desk = two_devices();
    let like = desk.studio.start_agent(wire::CreateAgentRequest {
        name: Some("like-first".to_owned()),
        folder: "~/api".to_owned(),
        provider: "codex".to_owned(),
        ..wire::CreateAgentRequest::default()
    });
    desk.studio.agent_runs_on(&like, "gpt-5-mini");
    desk.w.settle();
    desk.write("and the logout");
    desk.go(DeskIntent::OpenChat(desk.laptop.chat(&like)));
    desk.act(NewAgentAct::Like(like));
    desk.open_page();
    assert_eq!((desk.place(), desk.folder()), (Some("studio"), Some("api")));
    assert_eq!((&*desk.agent().name, desk.model()), ("Codex", "gpt-5-mini"));
    assert_eq!(desk.written(), "and the logout");
    desk.press_start();
    desk.w.settle();

    desk.open_page();
    assert_eq!((&*desk.agent().name, desk.model()), ("Codex", "gpt-5"));
}

#[test]
fn while_one_agent_is_made_the_next_message_is_left_alone() {
    let mut desk = two_devices();
    let made = desk
        .w
        .hold_request(&desk.app, Kind::CreateAgent, desk.laptop);
    desk.start("one");
    desk.open_page();
    desk.write("two");
    desk.w.release(made);
    desk.w.settle();
    assert_eq!(desk.written(), "two");
    assert_eq!(desk.heard(&desk.only()), ["one"]);
}
