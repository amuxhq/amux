//! A key an agent asks for: which saved one fits, one that is pasted, what
//! an answer covers, and what the agent may go on reading.

use app_core::approvals::{Answer, GivenKey, KeyView};
use app_core::asks::{AskField, AsksAct, AsksView};
use app_core::kit::Effect;
use app_core::{
    Act, AskBody, CardState, ChatPane, ChoiceOutcome, FieldId, KeyAnswered, Offer, RowKind,
    RowState, SecondLine, Why,
};
use app_desk::{DeskConfig, DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, Secrets, World, asked};
use ui_state::AgentKey;
use wire::{ApprovalEnd, ApprovalRequest, Said, SecretDevice};

const KEY: &str = "planted-key-7f3a";

struct Desk {
    w: World,
    mac: Machine,
    app: TestApp<DeskCore>,
    agent: AgentKey,
}

/// The chat of an agent on a Mac whose person has an iPhone too.
fn desk(change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Desk {
    desk_where(true, change)
}

/// The same, in an app that keeps vaults only if it `guards`.
fn desk_where(guards_secrets: bool, change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Desk {
    let mut w = World::new(1);
    let (mac, phone) = (w.machine("mac"), w.phone("iPhone"));
    w.pair(mac, phone);
    mac.secrets(|at| {
        let devices = [mac.as_opener(), phone.as_opener()];
        // Only the phone opens any where this app keeps none.
        change(
            at,
            if guards_secrets {
                &devices
            } else {
                &devices[1..]
            },
        );
    });
    mac.write("shop/README.md", "# Shop\n");
    let agent = mac.agent_of("claude", "slow-shop", "~/shop");
    let config = DeskConfig {
        guards_secrets,
        ..DeskConfig::default()
    };
    let app = w.attach_with::<DeskCore>(mac, config);
    let mut desk = Desk { w, mac, app, agent };
    desk.w.settle();
    let chat = desk.mac.chat(&desk.agent);
    desk.go(DeskIntent::OpenChat(chat));
    desk
}

impl Desk {
    fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    fn waits(&mut self, requests: &[ApprovalRequest]) {
        let waiting = requests.to_vec();
        self.mac
            .approvals(&self.agent, |asked| asked.waiting = waiting);
        self.w.settle();
    }

    fn chat(&self) -> &ChatPane {
        let chats = &self.app.screen().chats;
        chats.values().next().expect("a chat is open")
    }

    fn card(&self) -> &AsksView {
        self.chat().asks.as_ref().expect("a key is asked for")
    }

    fn key(&self) -> &KeyView {
        self.card().key.as_ref().expect("it is about a key")
    }

    fn title(&self) -> &str {
        match &self.card().card.body {
            AskBody::Key { title, .. } => title,
            body => panic!("{body:?}"),
        }
    }

    /// The lines of the card, as they are read.
    fn lines(&self) -> Vec<String> {
        let lines = self.key().lines.iter();
        lines
            .map(|it| format!("{}: {}", it.label, it.said))
            .collect()
    }

    fn main(&self) -> Offer {
        self.card()
            .main
            .as_ref()
            .expect("yes is expected")
            .press
            .clone()
    }

    fn answers(&mut self, outcome: &ChoiceOutcome) {
        let card = self.card();
        let mut all = card.main.iter().chain(&card.others).chain(&card.refusals);
        let press = all
            .find(|it| it.outcome == *outcome)
            .expect("it is offered");
        let press = press.press.clone();
        self.press(&press);
    }

    fn pastes(&mut self, slot: u32, text: &str) {
        let ask = self.card().card.key.clone();
        let field = FieldId::Ask(self.mac.chat(&self.agent), ask, AskField::Key(slot));
        self.app.type_into(&field, text);
    }

    fn turns(&mut self) {
        let turn = self
            .key()
            .tick
            .as_ref()
            .expect("it can be kept")
            .turn
            .clone();
        self.press(&turn);
    }

    /// Everything answered so far: the requests, and the keys given to each.
    fn answered(&self) -> Vec<Answer> {
        self.mac.answered()
    }

    fn saved(&self) -> Vec<String> {
        let mut keys = Vec::new();
        self.mac.secrets(|at| keys.clone_from(&at.keys));
        keys
    }
}

/// Which requests an answer is to, and whether it allows each.
fn to(answer: &Answer) -> Vec<(u8, bool)> {
    let requests = answer.requests.iter();
    let one = |it: &app_core::approvals::Answered| (it.request_id[0], it.allowed.is_some());
    requests.map(one).collect()
}

/// The only key of an answer to one request.
fn key(answer: &Answer) -> &GivenKey {
    let given = answer.requests[0].allowed.as_ref().expect("it is allowed");
    assert_eq!((given.len(), &*given[0].placeholder), (1, "key"));
    &given[0].key
}

fn typed() -> GivenKey {
    GivenKey::Typed {
        name: "Hetzner".to_owned(),
        key: KEY.to_owned(),
    }
}

#[test]
fn a_key_nobody_saved_is_pasted_saved_and_used() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[asked::servers(1)]);
    let screen = desk.app.screen();
    let row = &screen.agents.iter().next().expect("it is listed").row;
    assert_eq!(row.card.state, RowState::NeedsYou);
    let said = SecondLine::Said(Said::KeyWanted {
        key: "Hetzner key".into(),
        changes: String::new(),
        command: String::new(),
    });
    assert_eq!(row.second_line, said);
    assert_eq!(desk.title(), "Needs a Hetzner key");
    assert_eq!(
        desk.lines(),
        [
            "Agents see it: No",
            "Only sent to: api.hetzner.cloud",
            "First: GET /v1/servers",
            "It can: Read, until it’s done",
            "Get one: console.hetzner.cloud",
        ]
    );
    let get = desk
        .key()
        .lines
        .last()
        .expect("where to get one")
        .open
        .clone();
    desk.press(&get);
    let page = "https://console.hetzner.cloud/projects".to_owned();
    assert!(desk.app.effects().contains(&Effect::OpenUrl(page)));

    assert_eq!(desk.main(), Offer::Disabled(Why::NotFilledIn));
    desk.pastes(0, &format!(" {KEY}\n"));
    assert!(desk.key().tick.as_ref().is_some_and(|tick| tick.on));
    let main = desk.main();
    desk.press(&main);
    assert_eq!(desk.saved(), [KEY]);
    let answered = desk.answered();
    assert_eq!(to(&answered[0]), [(1, true)]);
    assert_eq!(key(&answered[0]), &typed());
    let chat = desk.chat();
    assert_eq!(chat.asks, None, "it goes once it is answered");
    let used = chat.keys_in_use.clone().expect("it is being used");
    let reads = "Can read api.hetzner.cloud until it’s done";
    assert_eq!(used.reading.as_deref(), Some(reads));

    desk.press(&used.stop);
    assert_eq!(desk.chat().keys_in_use, None);
}

#[test]
fn a_pasted_key_is_only_used_where_the_person_does_not_keep_it() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[asked::servers(1)]);
    desk.pastes(0, KEY);
    desk.turns();
    desk.answers(&ChoiceOutcome::AllowKey);
    assert!(desk.saved().is_empty());
    assert_eq!(key(&desk.answered()[0]), &typed());
}

#[test]
fn nothing_is_answered_with_a_key_that_could_not_be_saved() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[asked::servers(1)]);
    desk.pastes(0, KEY);
    desk.mac
        .secrets(|at| at.refuses = Some("The disk is full.".into()));
    desk.answers(&ChoiceOutcome::AllowKey);
    assert!(desk.answered().is_empty());
    let CardState::Rejected(why) = &desk.card().card.state else {
        panic!("{:?}", desk.card().card.state);
    };
    assert_eq!(why.detail.as_deref(), Some("The disk is full."));
    desk.answers(&ChoiceOutcome::AllowKey);
    assert_eq!(desk.saved(), [KEY], "what was pasted is still there");
    assert_eq!(to(&desk.answered()[0]), [(1, true)]);
}

#[test]
fn the_saved_one_for_the_site_is_offered_and_named() {
    let mut desk = desk(Secrets::in_use);
    desk.waits(&[asked::servers(1)]);
    assert_eq!(desk.title(), "Use your Hetzner key?");
    assert_eq!(desk.lines().last().unwrap(), "Description: Read-only");
    assert!(desk.key().slots.is_empty());
    assert_eq!(desk.key().tick, None);
    desk.answers(&ChoiceOutcome::AllowKey);
    let answered = desk.answered();
    assert!(matches!(key(&answered[0]), GivenKey::Saved(_)));
    assert_eq!(answered[0].why, "use Hetzner at api.hetzner.cloud");
    assert_eq!(answered[0].saves, None);
}

#[test]
fn of_two_that_fit_the_person_chooses() {
    let mut desk = desk(Secrets::two_for_one_site);
    desk.waits(&[asked::servers(1)]);
    assert_eq!(desk.title(), "Use a Hetzner key?");
    let picks = |desk: &Desk| -> Vec<(String, bool)> {
        let picks = desk.key().slots[0].picks.iter();
        picks.map(|it| (it.name.clone(), it.picked)).collect()
    };
    let (one, all) = ("Hetzner".to_owned(), "Hetzner, full access".to_owned());
    assert_eq!(picks(&desk), [(one.clone(), true), (all.clone(), false)]);
    let pick = desk.key().slots[0].picks[1].pick.clone();
    desk.press(&pick);
    assert_eq!(picks(&desk), [(one, false), (all, true)]);
    desk.answers(&ChoiceOutcome::AllowKey);
    assert_eq!(
        desk.answered()[0].why,
        "use Hetzner, full access at api.hetzner.cloud"
    );

    // By another name neither is the likely one.
    let mut other = asked::servers(2);
    other.secrets[0].name = "Hetzner Cloud".into();
    desk.waits(&[other]);
    assert_eq!(desk.main(), Offer::Disabled(Why::NoKeyChosen));
}

#[test]
fn what_waits_for_one_site_is_one_card_and_may_be_allowed_to_read_only() {
    let mut desk = desk(Secrets::in_use);
    let metrics = "https://api.hetzner.cloud/v1/servers/4711/metrics?type=cpu";
    let all = [
        asked::servers(1),
        asked::restarts(2),
        asked::reads(3, metrics),
        asked::reads(4, "https://api.hetzner.cloud:8443/v1/servers"),
    ];
    desk.waits(&all);
    assert_eq!(desk.card().card.count, 2, "another port is another site");
    assert_eq!(desk.title(), "Change something at Hetzner?");
    assert_eq!(
        desk.lines(),
        [
            "Agents see it: No",
            "Key: Hetzner",
            "Reads: GET api.hetzner.cloud/v1/servers",
            "Sends: POST api.hetzner.cloud/v1/servers/4711/actions/reboot",
            "Reads: GET api.hetzner.cloud/v1/servers/4711/metrics?type=cpu",
            "After that: It can read there, until it’s done",
            "Description: Read-only",
        ]
    );
    desk.answers(&ChoiceOutcome::AllowKeyToRead);
    assert_eq!(to(&desk.answered()[0]), [(1, true), (3, true)]);
    assert_eq!(desk.title(), "Change something at Hetzner?");
    assert!(desk.card().others.is_empty(), "nothing only reads any more");
    desk.answers(&ChoiceOutcome::SendWithKey);
    assert_eq!(to(&desk.answered()[1]), [(2, true)]);
    desk.answers(&ChoiceOutcome::NotNow);
    assert_eq!(to(&desk.answered()[2]), [(4, false)]);
}

#[test]
fn a_site_the_key_is_not_saved_for_has_a_card_of_its_own() {
    let mut desk = desk(Secrets::in_use);
    desk.waits(&[asked::elsewhere(1)]);
    assert_eq!(desk.title(), "Send your Hetzner key to a new site?");
    assert_eq!(
        desk.lines()[1..4],
        [
            "New site: api.hetzner-metrics.com",
            "Saved for: api.hetzner.cloud",
            "Sends: GET /v1/servers",
        ]
    );
    assert!(desk.key().warning.is_some());
    let card = desk.card();
    assert_eq!(card.main, None, "Return does not send it");
    assert_eq!(card.others[0].outcome, ChoiceOutcome::SendWithKey);
    assert!(desk.key().tick.as_ref().is_some_and(|tick| !tick.on));
    desk.turns();
    desk.answers(&ChoiceOutcome::SendWithKey);
    let saves = desk.answered()[0].saves.clone().expect("the site is kept");
    assert_eq!(saves.website, "api.hetzner-metrics.com");
}

#[test]
fn a_device_that_opens_none_says_which_does_and_takes_one_for_once() {
    let mut desk = desk_where(false, Secrets::in_use);
    desk.waits(&[asked::servers(1)]);
    assert_eq!(desk.title(), "Use your Hetzner key?");
    let warning = "Hetzner can’t be opened here. Allow it in the amux app on iPhone, or paste the \
                   key for this once.";
    assert_eq!(desk.key().warning.as_deref(), Some(warning));
    assert_eq!(desk.key().tick, None, "it is saved already");
    desk.pastes(0, KEY);
    desk.answers(&ChoiceOutcome::AllowKey);
    assert!(desk.saved().is_empty());
    assert_eq!(key(&desk.answered()[0]), &typed());
}

#[test]
fn one_more_request_makes_another_card_that_keeps_what_was_pasted() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[asked::servers(1)]);
    desk.pastes(0, KEY);
    let before = desk.main();
    desk.waits(&[asked::servers(1), asked::restarts(2)]);
    let Offer::Ready(before) = before else {
        panic!("{before:?}")
    };
    desk.go(before);
    assert!(desk.answered().is_empty(), "nobody saw the change yet");
    desk.answers(&ChoiceOutcome::SendWithKey);
    assert_eq!(to(&desk.answered()[0]), [(1, true), (2, true)]);
}

#[test]
fn two_keys_are_pasted_on_one_card() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[asked::takes_two(1)]);
    assert_eq!(desk.title(), "Needs 2 keys for api.datadoghq.eu");
    let pages = desk.lines();
    let pages = pages
        .iter()
        .filter(|line| line.contains("app.datadoghq.eu"));
    assert_eq!(pages.count(), 1, "both are made on one page");
    let names: Vec<_> = desk.key().slots.iter().map(|it| &*it.name).collect();
    assert_eq!(names, ["Datadog API key", "Datadog application key"]);
    desk.pastes(0, KEY);
    assert_eq!(desk.main(), Offer::Disabled(Why::NotFilledIn));
    desk.pastes(1, "another");
    desk.answers(&ChoiceOutcome::AllowKey);
    let mut saved = desk.saved();
    saved.sort();
    assert_eq!(saved, ["another", KEY], "each by itself");
    let answered = desk.answered();
    let given = answered[0].requests[0].allowed.as_ref().unwrap();
    let placeholders: Vec<_> = given.iter().map(|it| &*it.placeholder).collect();
    assert_eq!(placeholders, ["api", "app"]);
}

#[test]
fn words_in_place_of_an_answer_refuse_it_and_reach_the_agent() {
    let mut desk = desk(Secrets::in_use);
    desk.waits(&[asked::servers(1)]);
    let reply = desk.card().reply.clone();
    desk.press(&reply);
    let ask = desk.card().card.key.clone();
    let field = FieldId::Ask(desk.mac.chat(&desk.agent), ask, AskField::Reply);
    desk.app.type_into(&field, "Look at the logs first.");
    let send = desk.card().replying.as_ref().unwrap().send.clone();
    desk.press(&send);
    assert_eq!(to(&desk.answered()[0]), [(1, false)]);
    let prompts = desk.mac.prompts_of(&desk.agent);
    assert_eq!(prompts.len(), 1, "{prompts:?}");
}

#[test]
fn what_is_being_done_is_under_way_and_is_not_stopped() {
    let mut desk = desk(Secrets::in_use);
    let doing = vec![asked::restarts(1)];
    desk.mac.approvals(&desk.agent, |asked| asked.doing = doing);
    desk.w.settle();
    let used = desk.chat().keys_in_use.clone().expect("it is under way");
    let sent = "POST api.hetzner.cloud/v1/servers/4711/actions/reboot";
    assert_eq!(used.doing, [sent]);
    assert_eq!((used.reading, used.stop), (None, Offer::Hidden));
}

/// The key is in the field it was pasted in and nowhere else on screen, and
/// is let go of with the card.
#[test]
fn a_pasted_key_is_let_go_of_with_its_card() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[asked::servers(1)]);
    desk.pastes(0, KEY);
    let ask = desk.card().card.key.clone();
    desk.waits(&[]);
    desk.waits(&[asked::servers(1)]);
    assert_eq!(desk.card().card.key, ask);
    assert_eq!(desk.main(), Offer::Disabled(Why::NotFilledIn));
    let shown = format!("{:?}", desk.app.screen().chats);
    assert!(!shown.contains(KEY));
    desk.go(Act::Asks(
        desk.mac.chat(&desk.agent),
        AsksAct::TickKey { ask },
    ));
    assert!(desk.key().tick.as_ref().is_some_and(|tick| !tick.on));
}

/// What the chat keeps of a key: that it was allowed, each request made with
/// it, and that it is locked again once the agent is done.
#[test]
fn the_chat_keeps_what_was_asked_with_a_key_and_that_it_is_locked_again() {
    let mut desk = desk(Secrets::in_use);
    let (mac, agent) = (desk.mac, desk.agent.clone());
    asked::reads_there(mac, &agent);
    desk.w.settle();
    let kinds = |desk: &Desk| -> Vec<RowKind> {
        let rows = desk.chat().rows.iter();
        rows.map(|row| row.kind.clone()).collect()
    };
    let allowed = |desk: &Desk| {
        let kinds = kinds(desk).into_iter();
        let mut answers = kinds.filter_map(|kind| match kind {
            RowKind::KeyAnswer {
                answered,
                said,
                request,
                answer,
                ..
            } => Some((answered, said, request, answer)),
            _ => None,
        });
        answers.next().expect("it was allowed")
    };
    let (answered, said, request, answer) = allowed(&desk);
    assert_eq!(answered, KeyAnswered::Open);
    assert_eq!(said, "You allowed Hetzner until it’s done");
    assert_eq!(request, "", "all reading there was allowed");
    assert_eq!(answer, asked::ANSWER, "and nothing amux told the agent");

    let asked = |kind: &RowKind| matches!(kind, RowKind::Asked { .. });
    let newest = kinds(&desk).into_iter().rev().find(asked);
    let Some(RowKind::Asked {
        keys,
        request,
        sent,
        result,
        ..
    }) = newest
    else {
        panic!("{newest:?}");
    };
    assert_eq!(keys, "Hetzner");
    assert_eq!(request, "GET /v1/servers/4711/metrics?type=disk");
    let whole = "GET https://api.hetzner.cloud/v1/servers/4711/metrics?type=disk\n\
                 Authorization: Bearer {{key}}";
    assert_eq!(sent, whole);
    assert_eq!(result, asked::ANSWER);

    // Its person can stop it before it is done.
    mac.approvals(&agent, |asked| asked.reading.clear());
    desk.w.settle();
    assert_eq!(allowed(&desk).1, "You allowed Hetzner");
    let locked = |desk: &Desk| {
        let last = kinds(desk).pop();
        match last {
            Some(RowKind::KeyLocked { said }) => Some(said),
            _ => None,
        }
    };
    assert_eq!(locked(&desk), None, "its turn is still under way");

    asked::is_done(mac, &agent);
    desk.w.settle();
    assert_eq!(allowed(&desk).0, KeyAnswered::WasOpen);
    assert_eq!(locked(&desk).as_deref(), Some("Hetzner is locked again"));

    // A request that was not allowed opened nothing.
    let changes = asked::restarts(9);
    let no = "Your person said no to request 9.";
    mac.tells_what_came(&agent, &changes, ApprovalEnd::Refused, false, no);
    mac.agent_says(&agent, "Then I’ll leave it running.");
    desk.w.settle();
    let kinds = kinds(&desk);
    let refused = kinds.iter().rev().find_map(|kind| match kind {
        RowKind::KeyAnswer {
            said,
            request,
            answer,
            ..
        } => Some((said.as_str(), request.as_str(), answer.as_str())),
        _ => None,
    });
    let path = "POST /v1/servers/4711/actions/reboot";
    assert_eq!(refused, Some(("You didn’t allow Hetzner", path, "")));
    assert!(matches!(kinds.last(), Some(RowKind::Prose { .. })));
}
