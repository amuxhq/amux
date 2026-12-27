//! A key an agent asks for, in its chat.

use app_core::asks::{AskField, AsksView};
use app_core::{ChoiceOutcome, FieldId, Offer};
use app_desk::{DeskConfig, DeskIntent};
use app_world::{Machine, Secrets, World, asked};
use ui_state::AgentKey;
use wire::{ApprovalRequest, SecretDevice};

use crate::desk::{Scene, Screens};
use crate::fleet::{MAC, Window, finishes, repositories, titled};

pub const SCENES: &[Scene] = &[pasting, using, changing, at_a_new_site, opened_elsewhere];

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
        self.mac
            .approvals(&self.agent, |asked| asked.waiting = requests);
        self.window.w.settle();
    }

    fn show(&mut self, screens: &Screens, name: &str) {
        self.window.show(screens, name);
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
        let field = FieldId::Ask(self.mac.chat(&self.agent), ask, AskField::Key(0));
        self.window
            .app
            .type_into(&field, "not-a-key-only-a-picture");
    }

    fn allows(&mut self) {
        let card = self.card();
        let mut all = card.main.iter().chain(&card.others);
        let allow = all.find(|it| it.outcome == ChoiceOutcome::AllowKey);
        let allow = allow.expect("it can be allowed").press.clone();
        self.press(&allow);
    }
}

fn pasting(screens: &Screens) {
    let mut at = asking(|at, opens| at.of(Vec::new(), opens));
    at.waits(vec![asked::servers(1)]);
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
    let mut at = asking(Secrets::two_for_one_site);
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

fn changing(screens: &Screens) {
    let mut at = asking(Secrets::in_use);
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
