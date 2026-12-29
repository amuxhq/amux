//! A key an agent asks for, in its chat and in the list of agents.

use app_core::asks::{AskField, AsksView};
use app_core::secrets::SecretLine;
use app_core::{AgentKey, ChoiceOutcome, FieldId};
use app_phone::{PhoneConfig, PhoneIntent, PhonePage};
use app_world::{Machine, Secrets, World, asked};
use wire::approval_request::From;
use wire::{ApprovalEnd, ApprovalRequest, FromCommand, SecretDevice};

use crate::pocket::{ADA, MAC, PHONE, Pocket, Scene, Screens, finishes, repositories, titled};

pub const SCENES: &[Scene] = &[
    pasting,
    using,
    choosing_a_saved_one,
    asked_with_it,
    changing,
    running,
    at_a_new_site,
    opened_elsewhere,
];

struct Asking {
    p: Pocket,
    mac: Machine,
    agent: AgentKey,
}

/// The chat of an agent on a Mac that looks into a slow server.
fn asking(change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Asking {
    asking_where(true, change)
}

/// The same, on a phone that opens secrets only if it `opens`.
fn asking_where(opens: bool, change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Asking {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    phone.sign_in(ADA);
    w.pair(phone, mac);
    phone.secrets(|at| {
        let devices = [mac.as_opener(), phone.as_opener()];
        change(at, if opens { &devices } else { &devices[..1] });
    });
    repositories(mac, &["src/shop", "src/website"]);
    let copy = titled(mac, "codex", "src/website", "Rewrite the pricing page");
    finishes(mac, &copy, "Rewrite the pricing page.", "It’s rewritten.");
    let agent = titled(mac, "claude", "src/shop", "Find out why the shop is slow");
    finishes(mac, &agent, asked::TASK, asked::SAYS);
    let config = PhoneConfig {
        guards_secrets: true,
        ..PhoneConfig::android()
    };
    let mut p = Pocket::at(w, phone, config);
    p.w.settle();
    Asking { p, mac, agent }
}

impl Asking {
    fn waits(&mut self, requests: Vec<ApprovalRequest>) {
        let shop = self.mac.home().join("src/shop");
        let requests = requests.into_iter().map(|one| asked::in_shop(one, &shop));
        self.mac
            .approvals(&self.agent, |asked| asked.waiting = requests.collect());
        self.p.w.settle();
    }

    fn opens(&mut self) {
        let chat = self.p.phone.chat(&self.agent);
        self.p.go(PhoneIntent::Open(PhonePage::Chat(chat)));
    }

    fn card(&self) -> &AsksView {
        let chat = self.p.app.screen().chats.values().next();
        let asks = chat.and_then(|chat| chat.asks.as_ref());
        asks.expect("a key is asked for")
    }

    fn pastes(&mut self) {
        let ask = self.card().card.key.clone();
        let field = FieldId::Ask(
            self.p.phone.chat(&self.agent),
            ask,
            AskField::Key(0, SecretLine::Key),
        );
        self.p.app.type_into(&field, "not-a-key-only-a-picture");
    }

    fn allows(&mut self) {
        let card = self.card();
        let mut all = card.main.iter().chain(&card.others);
        let allow = all.find(|it| matches!(it.outcome, ChoiceOutcome::AllowKey { .. }));
        let allow = allow.expect("it can be allowed").press.clone();
        self.p.press(&allow);
    }
}

fn pasting(screens: &Screens) {
    let mut at = asking(|at, opens| at.of(Vec::new(), opens));
    at.waits(vec![asked::with_a_new_key(asked::servers(1))]);
    at.p.write(screens, "keys.fleet");
    at.opens();
    at.p.write(screens, "keys.paste");
    at.pastes();
    at.p.write(screens, "keys.pasted");
    at.p.phone
        .secrets(|at| at.refuses = Some("The disk is full.".to_owned()));
    at.allows();
    at.p.write(screens, "keys.not-saved");
    at.waits(vec![asked::takes_two(2)]);
    at.p.write(screens, "keys.paste-two");
}

fn using(screens: &Screens) {
    let mut at = asking(Secrets::two_of_one_name);
    at.waits(vec![asked::servers(1)]);
    at.opens();
    at.p.write(screens, "keys.choose");
    at.p.phone.secrets(|at| {
        at.said.secrets.pop();
    });
    at.p.w.settle();
    at.p.write(screens, "keys.use");
    at.allows();
    at.p.write(screens, "keys.reading");
    let doing = vec![asked::restarts(2)];
    at.mac.approvals(&at.agent, |asked| asked.doing = doing);
    at.p.w.settle();
    at.p.write(screens, "keys.doing");
}

/// The agent asks for a new key, and the person has one that will do.
fn choosing_a_saved_one(screens: &Screens) {
    let mut at = asking(Secrets::in_use);
    let mut request = asked::with_a_new_key(asked::servers(1));
    request.secrets[0].name = "Hetzner servers".to_owned();
    at.waits(vec![request]);
    at.opens();
    let slots = at.card().key.iter().flat_map(|key| &key.slots);
    let other = slots.into_iter().find_map(|slot| slot.other.as_ref());
    let turn = other.expect("there are saved ones").turn.clone();
    at.p.press(&turn);
    at.p.write(screens, "keys.choose-saved");
}

/// What the chat keeps of a key that was allowed, while the agent reads with
/// it and once it is done.
fn asked_with_it(screens: &Screens) {
    let mut at = asking(Secrets::in_use);
    asked::reads_there(at.mac, &at.agent);
    at.opens();
    at.p.write(screens, "keys.asked");
    asked::is_done(at.mac, &at.agent);
    at.p.w.settle();
    at.p.write(screens, "keys.locked");
}

fn changing(screens: &Screens) {
    let mut at = asking(Secrets::can_change);
    at.waits(vec![asked::resizes(1)]);
    at.opens();
    at.p.write(screens, "keys.change");
    let metrics = "https://api.hetzner.cloud/v1/servers/4711/metrics?type=cpu";
    at.waits(vec![
        asked::servers(1),
        asked::reads(2, metrics),
        asked::restarts(3),
    ]);
    at.p.write(screens, "keys.several");
}

/// The first only does what it says. The second is a script of the project's.
fn running(screens: &Screens) {
    let mut at = asking(Secrets::can_change);
    at.waits(vec![asked::deploys(1)]);
    at.opens();
    at.p.write(screens, "keys.command");
    at.waits(vec![asked::runs_a_script(2)]);
    at.p.write(screens, "keys.script");
    at.waits(Vec::new());
    let request = asked::deploys(1);
    at.mac
        .asks_with_a_key(&at.agent, &request, "Asked: this is request 1.");
    let told = asked::ran(1);
    at.mac
        .tells_what_came(&at.agent, &request, ApprovalEnd::Allowed, false, &told);
    at.p.w.settle();
    at.p.write(screens, "keys.ran");
    let mut request = asked::deploys(2);
    request.from = Some(From::Command(FromCommand {}));
    request.why.clear();
    at.mac.waits_in_terminals(vec![request]);
    at.p.w.settle();
    at.p.write(screens, "keys.typed");
}

fn at_a_new_site(screens: &Screens) {
    let mut at = asking(Secrets::in_use);
    at.waits(vec![asked::elsewhere(1)]);
    at.opens();
    at.p.write(screens, "keys.new-site");
}

/// On a phone that was not let in yet.
fn opened_elsewhere(screens: &Screens) {
    let mut at = asking_where(false, Secrets::in_use);
    at.waits(vec![asked::servers(1)]);
    at.opens();
    at.p.write(screens, "keys.elsewhere");
}
