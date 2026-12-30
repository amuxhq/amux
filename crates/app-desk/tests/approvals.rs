//! A key an agent asks for: a saved one or one that is pasted, what an answer
//! covers, and what the agent may go on reading.

use app_core::approvals::{Answer, GivenKey, KeySlot, KeyView};
use app_core::asks::{AskField, AsksAct, AsksView};
use app_core::files::FileShows;
use app_core::kit::{Effect, HostNews};
use app_core::review::ReviewAct;
use app_core::secrets::SecretLine;
use app_core::{
    Act, AskBody, CardState, ChatPane, ChoiceOutcome, FieldId, KeyAnswered, Offer, Page, RowKind,
    RowState, SecondLine, Why,
};
use app_desk::{DeskConfig, DeskCore, DeskIntent, Noticed};
use app_test::TestApp;
use app_world::{Machine, Secrets, World, asked};
use prost::Message as _;
use ui_state::AgentKey;
use wire::approval_request::From;
use wire::shared_secret::About;
use wire::{ApprovalEnd, ApprovalRequest, FromCommand, Said, SecretDevice};

const KEY: &str = "planted-key-7f3a";
/// What the agent says that a new key can do.
const DESCRIPTION: &str = "Read-only key for the shop’s servers";

/// A request to read with a key that nobody saved.
fn new_key(number: u8) -> ApprovalRequest {
    asked::with_a_new_key(asked::servers(number))
}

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
    mac.write("shop/scripts/deploy.sh", "fly deploy --app shop\n");
    mac.repo("shop");
    let agent = mac.agent_of("claude", "slow-shop", "~/shop");
    mac.sandboxes(|at| at.on = true);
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
    /// The project its agent works in.
    fn shop(&self) -> std::path::PathBuf {
        self.mac.home().join("shop")
    }

    /// The one file that is open.
    fn reads(&self) -> String {
        let shown = self.app.screen().files.values();
        let mut files = shown.flat_map(|shown| &shown.open);
        let file = files.next().expect("a file is open");
        assert!(matches!(file.shows, FileShows::Lines(_)), "{file:?}");
        file.path.clone()
    }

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

    /// Says yes to reading. Answers what that button said.
    fn allows(&mut self) -> String {
        let main = self.card().main.clone().expect("yes is offered");
        let ChoiceOutcome::AllowKey { label } = &main.outcome else {
            panic!("it reads: {main:?}");
        };
        let label = label.clone();
        self.press(&main.press);
        label
    }

    /// What is said beside the line of this label.
    fn beside(&self, label: &str) -> String {
        let mut lines = self.key().lines.iter();
        let line = lines.find(|line| line.label == label);
        line.expect("there is such a line").aside.clone()
    }

    fn pastes(&mut self, slot: u32, text: &str) {
        self.types(slot, SecretLine::Key, text);
    }

    fn types(&mut self, slot: u32, line: SecretLine, text: &str) {
        let ask = self.card().card.key.clone();
        let field = FieldId::Ask(self.mac.chat(&self.agent), ask, AskField::Key(slot, line));
        self.app.type_into(&field, text);
    }

    fn slot(&self, at: u32) -> &KeySlot {
        let mut slots = self.key().slots.iter();
        slots.find(|it| it.at == at).expect("it is on the card")
    }

    /// The saved ones to choose from, and which is chosen.
    fn picks(&self, at: u32) -> Vec<(&str, bool)> {
        let picks = self.slot(at).picks.iter();
        picks.map(|it| (&*it.name, it.picked)).collect()
    }

    fn picks_one(&mut self, slot: u32, at: usize) {
        let pick = self.slot(slot).picks[at].pick.clone();
        self.press(&pick);
    }

    /// Turns to the saved ones, or back, by what that is called.
    fn turns_to(&mut self, slot: u32, label: &str) {
        let other = self.slot(slot).other.clone().expect("there are others");
        assert_eq!(other.label, label);
        self.press(&other.turn);
    }

    /// Where one is pasted: each line, and what is in it.
    fn written(&self, at: u32) -> Vec<(SecretLine, &str)> {
        let lines = self.slot(at).lines.iter();
        lines.map(|it| (it.line, &*it.given.words.text)).collect()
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

fn typed(saved: bool) -> GivenKey {
    GivenKey::Typed {
        name: "Hetzner".to_owned(),
        description: DESCRIPTION.to_owned(),
        key: KEY.to_owned(),
        saved,
    }
}

#[test]
fn a_key_nobody_saved_is_pasted_saved_and_used() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[new_key(1)]);
    let screen = desk.app.screen();
    let row = &screen.agents.iter().next().expect("it is listed").row;
    assert_eq!(row.card.state, RowState::NeedsYou);
    let said = SecondLine::Said(Said::KeyWanted {
        key: "Hetzner key".into(),
        new: true,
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
    assert_eq!(key(&answered[0]), &typed(true));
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
    desk.waits(&[new_key(1)]);
    desk.pastes(0, KEY);
    desk.turns();
    assert_eq!(desk.allows(), "Allow", "the Mac asks for nothing");
    assert!(desk.saved().is_empty());
    assert_eq!(key(&desk.answered()[0]), &typed(false));
}

#[test]
fn nothing_is_answered_with_a_key_that_could_not_be_saved() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[new_key(1)]);
    desk.pastes(0, KEY);
    desk.mac
        .secrets(|at| at.refuses = Some("The disk is full.".into()));
    desk.allows();
    assert!(desk.answered().is_empty());
    let CardState::Rejected(why) = &desk.card().card.state else {
        panic!("{:?}", desk.card().card.state);
    };
    assert_eq!(why.detail.as_deref(), Some("The disk is full."));
    desk.allows();
    assert_eq!(desk.saved(), [KEY], "what was pasted is still there");
    assert_eq!(to(&desk.answered()[0]), [(1, true)]);
}

#[test]
fn the_saved_one_that_is_asked_for_is_chosen_and_named() {
    let mut desk = desk(Secrets::in_use);
    desk.waits(&[asked::servers(1)]);
    assert_eq!(desk.title(), "Use your Hetzner key?");
    assert_eq!(desk.lines().last().unwrap(), "Description: Read-only");
    let slot = desk.slot(0);
    assert!(slot.picks.is_empty() && slot.lines.is_empty());
    assert_eq!(desk.key().tick, None);
    assert_eq!(desk.allows(), "Allow with Touch ID");
    let answered = desk.answered();
    assert!(matches!(key(&answered[0]), GivenKey::Saved(_)));
    assert_eq!(answered[0].why, "use Hetzner at api.hetzner.cloud");
    assert_eq!(answered[0].saves, None);
}

#[test]
fn of_two_of_one_name_the_person_says_which() {
    let mut desk = desk(Secrets::two_of_one_name);
    desk.waits(&[asked::servers(1)]);
    assert_eq!(desk.title(), "Use a Hetzner key?");
    assert_eq!(desk.picks(0), [("Hetzner", false), ("Hetzner", false)]);
    let abouts = desk.slot(0).picks.iter().map(|it| &*it.about);
    let mut abouts: Vec<_> = abouts.collect();
    abouts.sort_unstable();
    let (reads, changes) = ("Read-only", "Can change things");
    let site = "api.hetzner.cloud";
    assert_eq!(
        abouts,
        [format!("{changes} · {site}"), format!("{reads} · {site}")]
    );
    assert_eq!(desk.main(), Offer::Disabled(Why::NoKeyChosen));
    desk.picks_one(0, 1);
    assert_eq!(desk.picks(0), [("Hetzner", false), ("Hetzner", true)]);
    desk.allows();
    assert!(matches!(key(&desk.answered()[0]), GivenKey::Saved(_)));
}

#[test]
fn another_saved_one_is_given_for_the_one_that_is_asked_for() {
    let mut desk = desk(Secrets::in_use);
    desk.waits(&[asked::servers(1)]);
    desk.turns_to(0, "Choose Another…");
    let all = [("Hetzner", true), ("Release key", false), ("Sentry", false)];
    assert_eq!(desk.picks(0), all, "and the one asked for stays chosen");
    // It isn't for this site.
    desk.picks_one(0, 2);
    assert_eq!(desk.title(), "Send your Sentry key to a new site?");
    assert_eq!(desk.card().main, None);
    desk.picks_one(0, 0);
    assert_eq!(desk.title(), "Use your Hetzner key?");
    desk.allows();
    assert_eq!(desk.answered()[0].why, "use Hetzner at api.hetzner.cloud");
}

/// Nothing is offered by its name or its site: a key saved for the same place
/// may do much more than the one that is asked for.
#[test]
fn a_new_one_is_pasted_whatever_is_saved_until_the_person_turns_to_that() {
    let mut desk = desk(Secrets::in_use);
    desk.waits(&[new_key(1)]);
    assert_eq!(desk.title(), "Needs a Hetzner key");
    assert_eq!(
        desk.written(0),
        [
            (SecretLine::Key, ""),
            (SecretLine::Name, "Hetzner"),
            (SecretLine::Description, DESCRIPTION),
        ]
    );
    // It would be saved beside the one that is called so already.
    desk.pastes(0, KEY);
    let taken = "You already have a secret called Hetzner.";
    assert_eq!(desk.slot(0).lines[1].note.as_deref(), Some(taken));
    assert_eq!(desk.main(), Offer::Disabled(Why::NotFilledIn));

    desk.turns_to(0, "Choose a Saved One…");
    let all = [
        ("Hetzner", false),
        ("Release key", false),
        ("Sentry", false),
    ];
    assert_eq!(desk.picks(0), all);
    assert_eq!(desk.main(), Offer::Disabled(Why::NoKeyChosen));
    assert_eq!(desk.key().tick, None);
    assert!(!desk.lines().iter().any(|line| line.contains("Get one")));
    desk.turns_to(0, "Add a New One…");
    assert_eq!(desk.written(0)[0], (SecretLine::Key, KEY));

    desk.turns_to(0, "Choose a Saved One…");
    desk.picks_one(0, 0);
    desk.allows();
    assert!(desk.saved().is_empty());
    assert!(matches!(key(&desk.answered()[0]), GivenKey::Saved(_)));
}

#[test]
fn what_the_agent_says_of_a_new_one_is_corrected_before_it_is_saved() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[new_key(1)]);
    desk.pastes(0, KEY);
    desk.types(0, SecretLine::Name, ", shop");
    desk.types(0, SecretLine::Description, ", and its disks");
    desk.allows();
    let (name, description) = ("Hetzner, shop", format!("{DESCRIPTION}, and its disks"));
    let corrected = GivenKey::Typed {
        name: name.to_owned(),
        description: description.clone(),
        key: KEY.to_owned(),
        saved: true,
    };
    assert_eq!(key(&desk.answered()[0]), &corrected);
    let mut saved = Vec::new();
    desk.mac.secrets(|at| {
        let secrets = at.said.secrets.iter();
        saved = secrets.map(app_core::secrets::once::about).collect();
    });
    assert_eq!((saved.len(), &*saved[0].name), (1, name));
    assert_eq!(saved[0].description, description);
    assert_eq!(saved[0].websites, ["api.hetzner.cloud"]);
}

/// All that is left of it is what was said of it as it was asked for.
#[test]
fn a_saved_one_that_is_deleted_while_the_card_waits_is_asked_for_as_new() {
    let mut desk = desk(Secrets::in_use);
    desk.waits(&[asked::servers(1)]);
    assert_eq!(desk.title(), "Use your Hetzner key?");
    desk.mac.secrets(|at| {
        at.said.secrets.remove(0);
    });
    desk.w.settle();
    assert_eq!(desk.title(), "Needs a Hetzner key");
    assert_eq!(
        desk.written(0),
        [
            (SecretLine::Key, ""),
            (SecretLine::Name, "Hetzner"),
            (SecretLine::Description, DESCRIPTION),
        ]
    );
    desk.pastes(0, KEY);
    desk.allows();
    assert_eq!(desk.saved(), [KEY]);
    assert_eq!(key(&desk.answered()[0]), &typed(true));
}

#[test]
fn a_new_key_and_a_saved_one_are_on_one_card() {
    let mut desk = desk(Secrets::in_use);
    let mut both = asked::takes_two(1);
    let saved = &mut both.secrets[0];
    (saved.name, saved.new) = ("Sentry".to_owned(), None);
    desk.waits(&[both]);
    let taken = desk.lines();
    assert!(taken.contains(&"New site: api.datadoghq.eu".to_owned()));
    assert_eq!(desk.written(1)[1].1, "Datadog application key");
    assert!(desk.slot(0).lines.is_empty());
    desk.pastes(1, KEY);
    desk.answers(&ChoiceOutcome::SendWithKey);
    assert_eq!(desk.saved(), [KEY]);
    let answered = desk.answered();
    let given = answered[0].requests[0].allowed.as_ref().unwrap();
    assert!(matches!(given[0].key, GivenKey::Saved(_)));
    assert!(matches!(given[1].key, GivenKey::Typed { .. }));
}

/// The key is saved by then, and is not to be saved again.
#[test]
fn an_answer_that_was_not_taken_is_given_again_with_what_was_saved() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[new_key(1)]);
    desk.pastes(0, KEY);
    desk.mac.loses_an_answer();
    desk.allows();
    assert!(matches!(desk.card().card.state, CardState::Rejected(_)));
    assert_eq!(desk.picks(0), [("Hetzner", true)]);
    desk.allows();
    assert_eq!(desk.saved(), [KEY], "once");
    assert!(matches!(key(&desk.answered()[0]), GivenKey::Saved(_)));
}

/// Some sites do another thing for what stands beside the key in a header.
#[test]
fn what_is_sent_beside_a_key_in_a_header_is_shown() {
    let with = |mut request: ApprovalRequest, headers: &[(&str, &str)]| {
        let Some(wire::approval_request::Wants::Website(website)) = &mut request.wants else {
            panic!("a web request");
        };
        let headers = headers.iter().map(|&(name, value)| wire::HttpHeader {
            name: name.to_owned(),
            value: value.to_owned(),
        });
        website.headers = headers.collect();
        request
    };
    let mut desk = desk(Secrets::in_use);
    let shown = |desk: &Desk| -> Vec<String> {
        let lines = desk.key().lines.iter();
        let lines = lines.skip_while(|it| it.label != "With");
        let lines = lines.take_while(|it| it.label == "With" || it.label.is_empty());
        lines.map(|it| it.said.clone()).collect()
    };
    let headers = [
        ("Authorization", "Bearer {{key}}"),
        ("Cookie", "session={{key}}; account=production"),
        ("X-Key", "{{key}}"),
        ("Content-Type", "application/merge-patch+json"),
        ("Accept", "application/vnd.hetzner.preview+json"),
    ];
    let cookie = "Cookie: session=(Hetzner key); account=production";
    desk.waits(&[with(asked::servers(1), &headers)]);
    assert_eq!(
        shown(&desk),
        [cookie],
        "a read says what is out of the usual"
    );
    let whole = [
        cookie,
        "X-Key: (Hetzner key)",
        "Content-Type: application/merge-patch+json",
        "Accept: application/vnd.hetzner.preview+json",
    ];
    desk.waits(&[with(asked::resizes(2), &headers)]);
    assert_eq!(shown(&desk), whole);
    desk.waits(&[with(asked::elsewhere(3), &headers)]);
    assert_eq!(shown(&desk), whole);
    let odd = [("Authorization", "Bearer {{key}} as=root")];
    desk.waits(&[with(asked::servers(4), &odd)]);
    assert_eq!(
        shown(&desk),
        ["Authorization: Bearer (Hetzner key) as=root"]
    );
    // Nothing is left out of a change but the two that say nothing.
    let usual = [
        ("authorization", "Token {{key}}"),
        ("content-type", "application/json"),
    ];
    desk.waits(&[with(asked::resizes(5), &usual)]);
    assert_eq!(shown(&desk), Vec::<String>::new());
    let nearly = [
        ("Authorization", "{{key}}"),
        ("Content-Type", "application/json; v=2"),
    ];
    desk.waits(&[with(asked::resizes(6), &nearly)]);
    assert_eq!(
        shown(&desk),
        [
            "Authorization: (Hetzner key)",
            "Content-Type: application/json; v=2"
        ]
    );
}

#[test]
fn a_saved_one_is_found_whatever_its_capitals() {
    let mut desk = desk(Secrets::in_use);
    let mut asks = asked::servers(1);
    asks.secrets[0].name = "hetzner".to_owned();
    desk.waits(&[asks]);
    assert_eq!(desk.title(), "Use your Hetzner key?");
    desk.allows();
    assert!(matches!(key(&desk.answered()[0]), GivenKey::Saved(_)));
}

#[test]
fn a_card_names_the_key_that_was_chosen_wherever_it_goes() {
    let mut desk = desk(Secrets::in_use);
    let mut asks = asked::servers(1);
    if let Some(wire::approval_request::Wants::Website(website)) = &mut asks.wants {
        website.headers[0].value = "Bearer {{key}} as=root".to_owned();
    }
    desk.waits(&[asks]);
    desk.turns_to(0, "Choose Another…");
    desk.picks_one(0, 2);
    assert_eq!(desk.title(), "Send your Sentry key to a new site?");
    let lines = desk.lines();
    let sent = "With: Authorization: Bearer (Sentry key) as=root";
    assert!(lines.iter().any(|line| line == sent), "{lines:?}");
    let warning = desk.key().warning.as_deref();
    assert!(
        warning.unwrap().ends_with("belongs to Sentry."),
        "{warning:?}"
    );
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
    assert_eq!(desk.title(), "Change something at api.hetzner.cloud?");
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
    assert_eq!(desk.title(), "Change something at api.hetzner.cloud?");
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
    desk.allows();
    assert!(desk.saved().is_empty());
    assert_eq!(key(&desk.answered()[0]), &typed(true));
}

#[test]
fn one_more_request_makes_another_card_that_keeps_what_was_pasted() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    desk.waits(&[new_key(1)]);
    desk.pastes(0, KEY);
    let before = desk.main();
    desk.waits(&[new_key(1), asked::with_a_new_key(asked::restarts(2))]);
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
    desk.allows();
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

/// A command is shown letter for letter, and answered by itself.
#[test]
fn a_command_is_read_whole_before_it_is_run() {
    let mut desk = desk(Secrets::in_use);
    let shop = desk.shop();
    let [deploys, script] = [asked::deploys(1), asked::runs_a_script(2)];
    desk.waits(&[
        asked::in_shop(deploys, &shop),
        asked::in_shop(script, &shop),
    ]);
    assert_eq!(desk.title(), "Run a command with your Hetzner key?");
    assert_eq!(
        desk.lines(),
        [
            "Runs: hcloud server change-type shop-1 cpx31",
            "In: shop, on mac",
            "Gets: Hetzner, as HCLOUD_TOKEN",
            "Description: Read-only",
        ]
    );
    assert_eq!(desk.key().warning, None);
    assert_eq!((desk.card().card.position, desk.card().card.count), (1, 2));
    desk.answers(&ChoiceOutcome::RunWithKey);
    let answered = desk.answered();
    assert_eq!(to(&answered[0]), [(1, true)], "and only that one");
    assert_eq!(answered[0].why, "use Hetzner to run hcloud");
    assert_eq!(answered[0].saves, None);

    assert_eq!(
        desk.lines(),
        [
            "Runs: ./scripts/deploy.sh --note 'It'\\''s quicker'",
            "In: shop, on mac",
            "With: REGION=fsn1",
            "Gets: Hetzner, in a file whose path is in HCLOUD_TOKEN",
            "Description: Read-only",
        ]
    );
    desk.answers(&ChoiceOutcome::NotNow);
    assert_eq!(to(&desk.answered()[1]), [(2, false)]);

    let mut elsewhere = asked::deploys(3);
    if let Some(wire::approval_request::Wants::Run(run)) = &mut elsewhere.wants {
        run.program = "/home/jo/shop/.tools/hcloud".to_owned();
        run.folder = "/home/jo".to_owned();
    }
    desk.waits(&[elsewhere]);
    let unusual = "Your own terminal would run a different program";
    assert_eq!(desk.beside("Starts"), unusual);
    assert_eq!(desk.lines()[1], "In: /home/jo, on mac");
}

/// Only what is not as everybody has it is said, and leads to what there is to
/// see: the review where the branch changed it, or the file.
#[test]
fn a_script_of_the_project_says_how_it_stands() {
    let mut desk = desk(Secrets::in_use);
    let shop = desk.shop();
    let mut stands = |number, standing| {
        let mut asks = asked::runs_a_script(number);
        if let Some(wire::approval_request::Wants::Run(run)) = &mut asks.wants {
            run.script = Some(asked::script(standing));
        }
        desk.waits(&[asked::in_shop(asks, &shop)]);
        let script = desk.key().script.clone();
        script.map(|it| (it.said, it.label, it.open.ready().cloned()))
    };
    use wire::ScriptStanding::{Changed, NotInGit, Same, Unknown};

    assert_eq!(stands(1, Same), None);
    let (said, label, opens) = stands(2, Changed).unwrap();
    assert_eq!(said, "This script was changed on this branch.");
    assert_eq!(label, "See Changes");
    let Some(Act::Review(_, ReviewAct::Open(Some(place)))) = opens else {
        panic!("{opens:?}");
    };
    assert_eq!(place.path, "scripts/deploy.sh");
    let (said, label, _) = stands(3, Unknown).unwrap();
    assert_eq!(said, "This script couldn’t be compared with GitHub.");
    assert_eq!(label, "Read It");
    let (said, label, opens) = stands(4, NotInGit).unwrap();
    assert_eq!(said, "This script isn’t in Git.");
    assert_eq!(label, "Read It");
    desk.go(opens.unwrap());
    assert!(desk.reads().ends_with("shop/scripts/deploy.sh"));
}

/// An agent has root in its sandbox, and could have it say that a script is as
/// GitHub has it.
#[test]
fn what_a_sandbox_says_of_a_script_is_not_taken_for_compared() {
    let mut desk = desk(Secrets::in_use);
    let sandbox = wire::SandboxStatus {
        sandbox_id: desk.mac.host_id(),
        ..Default::default()
    };
    desk.mac.sandboxes(|at| at.said.sandboxes = vec![sandbox]);
    let mut stands = |number, standing| {
        let mut asks = asked::runs_a_script(number);
        if let Some(wire::approval_request::Wants::Run(run)) = &mut asks.wants {
            run.script = Some(asked::script(standing));
        }
        desk.waits(&[asks]);
        let script = desk.key().script.clone().expect("it is said");
        assert_eq!(script.path, "/home/jo/shop/scripts/deploy.sh");
        (script.said, script.warns)
    };
    use wire::ScriptStanding::{NotInGit, Same, Unknown};
    let vouches =
        "Agents can change any file in a sandbox, so read this script before you allow it.";
    for (number, standing) in [(1, Same), (2, Unknown)] {
        assert_eq!(stands(number, standing), (vouches.to_owned(), false));
    }
    let not_in_git = "This script isn’t in Git.".to_owned();
    assert_eq!(stands(3, NotInGit), (not_in_git, true));
}

/// A key that is pasted for a command is saved for commands alone, and what
/// was pasted for one is not there for the next.
#[test]
fn a_key_pasted_for_a_command_is_saved_for_no_website() {
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    let new = |number| asked::with_a_new_key(asked::deploys(number));
    desk.waits(&[new(1)]);
    assert_eq!(desk.title(), "Needs a Hetzner key");
    desk.pastes(0, "another-key");
    desk.waits(&[new(2)]);
    assert_eq!(desk.main(), Offer::Disabled(Why::NotFilledIn));
    desk.pastes(0, KEY);
    desk.answers(&ChoiceOutcome::RunWithKey);
    assert_eq!(desk.saved(), [KEY]);
    let mut websites = Vec::new();
    desk.mac.secrets(|at| {
        let saved = at.said.secrets.iter().filter_map(|one| one.secret.as_ref());
        let about = saved.map(|secret| About::decode(&*secret.about).expect("it reads"));
        websites = about.map(|about| about.websites).collect();
    });
    assert_eq!(websites, [Vec::<String>::new()]);
    assert_eq!(to(&desk.answered()[0]), [(2, true)]);
}

/// What the chat keeps of a command: that it was asked for, and how it ended.
#[test]
fn the_chat_keeps_how_a_command_ended() {
    let mut desk = desk(Secrets::in_use);
    let (mac, agent) = (desk.mac, desk.agent.clone());
    let request = asked::deploys(1);
    mac.asks_with_a_key(&agent, &request, "Asked: this is request 1.");
    mac.tells_what_came(
        &agent,
        &request,
        ApprovalEnd::Allowed,
        false,
        &asked::ran(1),
    );
    let again = asked::deploys(2);
    mac.tells_what_came(&agent, &again, ApprovalEnd::CutOff, false, "amux stopped.");
    desk.w.settle();
    let rows = desk.chat().rows.iter().map(|row| row.kind.clone());
    let kinds: Vec<_> = rows.collect();
    let asked = kinds.iter().find_map(|kind| match kind {
        RowKind::Asked {
            runs,
            keys,
            request,
            sent,
            ..
        } => Some((*runs, &**keys, &**request, &**sent)),
        _ => None,
    });
    let command = "hcloud server change-type shop-1 cpx31";
    let whole = format!("{command}\nHetzner key, as HCLOUD_TOKEN");
    assert_eq!(asked, Some((true, "Hetzner", command, &*whole)));
    let came: Vec<_> = kinds
        .iter()
        .filter_map(|kind| match kind {
            RowKind::KeyAnswer {
                said,
                request,
                answer,
                ..
            } => Some((&**said, &**request, &**answer)),
            _ => None,
        })
        .collect();
    let cut = "Cut off while using Hetzner. It may have been done";
    assert_eq!(
        came,
        [
            ("You allowed Hetzner", command, asked::RAN),
            (cut, command, ""),
        ]
    );
}

/// One typed in a terminal has a card of its own, wherever the person is, and
/// says nothing of who typed it.
#[test]
fn a_command_in_a_terminal_is_allowed_from_anywhere() {
    let mut desk = desk(Secrets::in_use);
    desk.go(DeskIntent::OpenPage(Page::NewAgent));
    let shown = |desk: &Desk| desk.app.screen().pages.typed.clone();
    assert_eq!(shown(&desk), None);
    let script = asked::in_shop(asked::runs_a_script(1), &desk.shop());
    let mut asked = [script, asked::deploys(2)];
    for (at, one) in (1..).zip(&mut asked) {
        one.from = Some(From::Command(FromCommand {}));
        one.why.clear();
        one.asked_at_ms = at;
    }
    desk.mac.waits_in_terminals(asked.to_vec());
    desk.w.settle();
    let typed = shown(&desk).expect("it is over whatever is on screen");
    let card = &typed.asks.card;
    assert_eq!((card.position, card.count), (1, 2));
    let AskBody::Key { title, why } = &card.body else {
        panic!("{:?}", card.body);
    };
    assert_eq!(title, "A command on mac");
    assert_eq!(why, "Allow it if you just ran this.");
    assert_eq!(typed.asks.reply, Offer::Hidden, "nobody would read it");
    assert!(!typed.asks.takes_keys);
    let key = typed.asks.key.as_ref().unwrap();
    let script = key.script.as_ref().expect("it was changed");
    assert_eq!(script.label, "Read It", "a terminal has no review");
    let read = script.open.clone();
    let main = typed.asks.main.as_ref().unwrap().press.clone();
    desk.press(&read);
    assert!(desk.reads().ends_with("shop/scripts/deploy.sh"));
    desk.press(&main);
    assert_eq!(to(&desk.answered()[0]), [(1, true)]);

    let next = shown(&desk).expect("another waits");
    let no = next.asks.refusals[0].press.clone();
    desk.press(&no);
    assert_eq!(to(&desk.answered()[1]), [(2, false)]);
    assert_eq!(shown(&desk), None);
}

/// What the system is to say of commands, each a title and a line.
fn told(desk: &Desk) -> Vec<(String, String)> {
    let notices = desk.app.screen().frame.notices.iter();
    let said = notices.map(|notice| match &notice.of {
        Noticed::Command(one) => (one.title.clone(), one.line.clone()),
        Noticed::Pairing(_) => panic!("a command waits: {notice:?}"),
    });
    said.collect()
}

fn by_hand(number: u8) -> ApprovalRequest {
    ApprovalRequest {
        from: Some(From::Command(FromCommand {})),
        why: String::new(),
        ..asked::deploys(number)
    }
}

const NEEDS_KEY: &str = "A command on mac needs your Hetzner key";

#[test]
fn a_command_that_waits_while_amux_is_hidden_is_told_of_until_it_is_answered() {
    let mut desk = desk(Secrets::in_use);
    desk.mac.waits_in_terminals(vec![by_hand(1)]);
    desk.w.settle();
    assert_eq!(told(&desk), [], "its card is in front of them");
    desk.app.host(HostNews::Active(false));
    desk.mac.waits_in_terminals(vec![by_hand(1), by_hand(2)]);
    desk.w.settle();
    let line = "hcloud server change-type shop-1 cpx31";
    assert_eq!(told(&desk), [(NEEDS_KEY.to_owned(), line.to_owned())]);
    desk.mac.waits_in_terminals(Vec::new());
    desk.w.settle();
    assert_eq!(told(&desk), []);
}

#[test]
fn a_command_of_a_profile_that_is_not_in_front_is_told_of_and_opened_there() {
    let mut desk = desk(Secrets::in_use);
    let work = desk.mac.add_profile("work");
    work.waits_in_terminals(vec![by_hand(1)]);
    desk.w.settle();
    assert_eq!(desk.app.screen().pages.typed, None);
    let line = "hcloud server change-type shop-1 cpx31 · work";
    assert_eq!(told(&desk), [(NEEDS_KEY.to_owned(), line.to_owned())]);
    let open = desk.app.screen().frame.notices[0].open.clone();
    desk.app.press(&open);
    desk.w.settle();
    assert_eq!(told(&desk), []);
    let typed = desk.app.screen().pages.typed.as_ref();
    let place = &typed.expect("its card is over the window").place;
    assert_eq!(place.profile, work.profile());
}

/// The system asks the person whether amux may, so it is asked once they have
/// a key that a command could wait for.
#[test]
fn the_system_is_asked_to_let_amux_tell_of_commands_once_a_key_is_saved() {
    let asks = |desk: &mut Desk| {
        let effects = desk.app.effects().into_iter();
        effects.filter(|one| *one == Effect::AskToNotify).count()
    };
    let mut desk = desk(|at, opens| at.of(Vec::new(), opens));
    assert_eq!(asks(&mut desk), 0);
    let devices = [desk.mac.as_opener()];
    desk.mac.secrets(|at| at.in_use(&devices));
    desk.w.settle();
    assert_eq!(asks(&mut desk), 1);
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
    desk.waits(&[new_key(1)]);
    desk.pastes(0, KEY);
    let ask = desk.card().card.key.clone();
    desk.waits(&[]);
    desk.waits(&[new_key(1)]);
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
