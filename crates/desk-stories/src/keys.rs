//! A key an agent asks for, in its chat.

use app_core::asks::{AskField, AsksView};
use app_core::feed::FeedAct;
use app_core::secrets::SecretLine;
use app_core::{Act, ChoiceOutcome, FieldId, Offer, Row, RowKind};
use app_desk::{DeskConfig, DeskIntent};
use app_world::{Machine, Secrets, World, asked};
use ui_state::AgentKey;
use wire::approval_request::From;
use wire::{ApprovalEnd, ApprovalRequest, FromCommand, SecretDevice};

use crate::desk::{Scene, Screens};
use crate::fleet::{MAC, Window, finishes, repositories, titled};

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
    window: Window,
    mac: Machine,
    agent: AgentKey,
}

/// The chat of an agent that looks into a slow server.
fn asking(change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Asking {
    asking_where(true, change)
}

/// The same, where the app keeps what opens secrets only if it `guards`.
fn asking_where(
    guards_secrets: bool,
    change: impl FnOnce(&mut Secrets, &[SecretDevice]),
) -> Asking {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let phone = w.phone("iPhone");
    w.pair(mac, phone);
    mac.secrets(|at| {
        let devices = [mac.as_opener(), phone.as_opener()];
        change(
            at,
            if guards_secrets {
                &devices
            } else {
                &devices[1..]
            },
        );
    });
    repositories(mac, &["src/shop", "src/website"]);
    let copy = titled(mac, "codex", "src/website", "Rewrite the pricing page");
    finishes(mac, &copy, "Rewrite the pricing page.", "It’s rewritten.");
    let agent = titled(mac, "claude", "src/shop", "Find out why the shop is slow");
    finishes(mac, &agent, asked::TASK, asked::SAYS);
    let config = DeskConfig {
        guards_secrets,
        ..DeskConfig::default()
    };
    let mut window = Window::at_with(w, mac, config);
    window.w.settle();
    window.go(DeskIntent::OpenChat(mac.chat(&agent)));
    Asking { window, mac, agent }
}

impl Asking {
    fn waits(&mut self, requests: Vec<ApprovalRequest>) {
        let shop = self.mac.home().join("src/shop");
        let requests = requests.into_iter().map(|one| asked::in_shop(one, &shop));
        self.mac
            .approvals(&self.agent, |asked| asked.waiting = requests.collect());
        self.window.w.settle();
    }

    fn show(&mut self, screens: &Screens, name: &str) {
        self.window.show(screens, name);
    }

    /// Opens the newest row that `opens`.
    fn unfolds(&mut self, opens: impl Fn(&Row) -> Option<FeedAct>) {
        let chat = self.mac.chat(&self.agent);
        let rows = self.window.app.screen().chats[&chat].rows.iter();
        let act = rows.rev().find_map(|row| opens(row));
        self.window
            .go(Act::Feed(chat, act.expect("there is one to open")));
    }

    fn card(&self) -> &AsksView {
        let chat = self.window.app.screen().chats.values().next();
        let asks = chat.and_then(|chat| chat.asks.as_ref());
        asks.expect("a key is asked for")
    }

    fn press(&mut self, offer: &Offer) {
        self.window.app.press(offer);
        self.window.w.settle();
    }

    fn pastes(&mut self) {
        let ask = self.card().card.key.clone();
        let field = FieldId::Ask(
            self.mac.chat(&self.agent),
            ask,
            AskField::Key(0, SecretLine::Key),
        );
        self.window
            .app
            .type_into(&field, "not-a-key-only-a-picture");
    }

    fn allows(&mut self) {
        let card = self.card();
        let mut all = card.main.iter().chain(&card.others);
        let allow = all.find(|it| matches!(it.outcome, ChoiceOutcome::AllowKey { .. }));
        let allow = allow.expect("it can be allowed").press.clone();
        self.press(&allow);
    }
}

fn pasting(screens: &Screens) {
    let mut at = asking(|at, opens| at.of(Vec::new(), opens));
    at.waits(vec![asked::with_a_new_key(asked::servers(1))]);
    at.show(screens, "keys.paste");
    at.pastes();
    at.show(screens, "keys.pasted");
    at.mac
        .secrets(|at| at.refuses = Some("The disk is full.".to_owned()));
    at.allows();
    at.show(screens, "keys.not-saved");
    at.waits(vec![asked::takes_two(2)]);
    at.show(screens, "keys.paste-two");
}

fn using(screens: &Screens) {
    let mut at = asking(Secrets::two_of_one_name);
    at.waits(vec![asked::servers(1)]);
    at.show(screens, "keys.choose");
    at.mac.secrets(|at| {
        at.said.secrets.pop();
    });
    at.window.w.settle();
    at.show(screens, "keys.use");
    at.allows();
    at.show(screens, "keys.reading");
    let doing = vec![asked::restarts(2)];
    at.mac.approvals(&at.agent, |asked| asked.doing = doing);
    at.window.w.settle();
    at.show(screens, "keys.doing");
}

/// The agent asks for a new key, and the person has one that will do.
fn choosing_a_saved_one(screens: &Screens) {
    let mut at = asking(Secrets::in_use);
    let mut request = asked::with_a_new_key(asked::servers(1));
    request.secrets[0].name = "Hetzner servers".to_owned();
    at.waits(vec![request]);
    let slots = at.card().key.iter().flat_map(|key| &key.slots);
    let other = slots.into_iter().find_map(|slot| slot.other.as_ref());
    let turn = other.expect("there are saved ones").turn.clone();
    at.press(&turn);
    at.show(screens, "keys.choose-saved");
}

/// What the chat keeps of a key that was allowed, while the agent reads with
/// it and once it is done.
fn asked_with_it(screens: &Screens) {
    let mut at = asking(Secrets::in_use);
    asked::reads_there(at.mac, &at.agent);
    at.window.w.settle();
    at.unfolds(|row| row.run.as_ref().map(|run| FeedAct::Run(run.last.clone())));
    at.show(screens, "keys.asked");
    asked::is_done(at.mac, &at.agent);
    at.window.w.settle();
    at.unfolds(|row| match &row.kind {
        RowKind::TurnLine(line) => Some(FeedAct::Turn(line.turn)),
        _ => None,
    });
    at.show(screens, "keys.locked");
}

fn changing(screens: &Screens) {
    let mut at = asking(Secrets::can_change);
    at.waits(vec![asked::resizes(1)]);
    at.show(screens, "keys.change");
    let metrics = "https://api.hetzner.cloud/v1/servers/4711/metrics?type=cpu";
    at.waits(vec![
        asked::servers(1),
        asked::reads(2, metrics),
        asked::restarts(3),
    ]);
    at.show(screens, "keys.several");
}

/// The first only does what it says. The second is a script of the project's.
fn running(screens: &Screens) {
    let mut at = asking(Secrets::can_change);
    at.waits(vec![asked::deploys(1)]);
    at.show(screens, "keys.command");
    at.waits(vec![asked::runs_a_script(2)]);
    at.show(screens, "keys.script");
    at.waits(Vec::new());
    let request = asked::deploys(1);
    at.mac
        .asks_with_a_key(&at.agent, &request, "Asked: this is request 1.");
    let told = asked::ran(1);
    at.mac
        .tells_what_came(&at.agent, &request, ApprovalEnd::Allowed, false, &told);
    at.window.w.settle();
    at.show(screens, "keys.ran");
    let mut request = asked::deploys(2);
    request.from = Some(From::Command(FromCommand {}));
    request.why.clear();
    at.mac.waits_in_terminals(vec![request]);
    at.window.w.settle();
    at.show(screens, "keys.typed");
}

fn at_a_new_site(screens: &Screens) {
    let mut at = asking(Secrets::in_use);
    at.waits(vec![asked::elsewhere(1)]);
    at.show(screens, "keys.new-site");
}

/// A PC, which opens none itself.
fn opened_elsewhere(screens: &Screens) {
    let mut at = asking_where(false, Secrets::in_use);
    at.waits(vec![asked::servers(1)]);
    at.show(screens, "keys.elsewhere");
}
