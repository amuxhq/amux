//! A key an agent asks for, in its chat and in the list of agents.

use app_world::{Machine, Secrets, World, asked};
use crossterm::event::KeyCode;
use tui::Theme;
use ui_state::AgentKey;
use wire::approval_request::From;
use wire::{ApprovalRequest, FromCommand, SecretDevice};

use super::Shown;
use super::world::term;
use crate::seen::Seen;

struct Asking {
    seen: Seen,
    here: Machine,
    agent: AgentKey,
}

/// An agent that looks into a slow server, and waits for all of `requests`.
fn asking(
    theme: Theme,
    requests: Vec<ApprovalRequest>,
    change: impl FnOnce(&mut Secrets, &[SecretDevice]),
) -> Asking {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let phone = w.phone("iPhone");
    w.pair(here, phone);
    here.secrets(|at| change(at, &[here.as_opener(), phone.as_opener()]));
    here.write("src/shop/README.md", "# Shop\n");
    here.repo("src/shop");
    let shop = here.home().join("src/shop");
    let requests = requests.into_iter().map(|one| asked::in_shop(one, &shop));
    let agent = here.agent_of("claude", "slow-shop", "~/src/shop");
    here.say(&agent, asked::TASK);
    here.agent_says(&agent, asked::SAYS);
    here.approvals(&agent, |asked| asked.waiting = requests.collect());
    let mut seen = term(w, here, theme);
    seen.w.settle();
    seen.draw();
    Asking { seen, here, agent }
}

fn in_chat(
    theme: Theme,
    requests: Vec<ApprovalRequest>,
    change: impl FnOnce(&mut Secrets, &[SecretDevice]),
) -> Asking {
    let mut at = asking(theme, requests, change);
    at.seen.open(&at.agent);
    // It takes the keys once nobody types any more.
    at.seen.w.advance(1000);
    at.seen.draw();
    at
}

fn none(at: &mut Secrets, opens: &[SecretDevice]) {
    at.of(Vec::new(), opens);
}

pub fn fleet(theme: Theme) -> Shown {
    asking(theme, vec![asked::with_a_new_key(asked::servers(1))], none)
        .seen
        .into()
}

pub fn paste(theme: Theme) -> Shown {
    in_chat(theme, vec![asked::with_a_new_key(asked::servers(1))], none)
        .seen
        .into()
}

pub fn pasted(theme: Theme) -> Shown {
    let mut at = in_chat(theme, vec![asked::with_a_new_key(asked::servers(1))], none);
    at.seen.paste("not-a-key-only-a-picture");
    at.seen.into()
}

pub fn paste_two(theme: Theme) -> Shown {
    in_chat(theme, vec![asked::takes_two(1)], none).seen.into()
}

pub fn change(theme: Theme) -> Shown {
    let requests = vec![asked::resizes(1)];
    in_chat(theme, requests, Secrets::can_change).seen.into()
}

pub fn several(theme: Theme) -> Shown {
    let metrics = "https://api.hetzner.cloud/v1/servers/4711/metrics?type=cpu";
    let requests = vec![
        asked::servers(1),
        asked::reads(2, metrics),
        asked::restarts(3),
    ];
    in_chat(theme, requests, Secrets::in_use).seen.into()
}

pub fn command(theme: Theme) -> Shown {
    let requests = vec![asked::runs_a_script(1)];
    in_chat(theme, requests, Secrets::can_change).seen.into()
}

/// One typed in a terminal of this device, in the list of agents.
pub fn typed(theme: Theme) -> Shown {
    let mut at = asking(theme, Vec::new(), Secrets::can_change);
    let mut request = asked::deploys(1);
    request.from = Some(From::Command(FromCommand {}));
    at.here.waits_in_terminals(vec![request]);
    at.seen.w.settle();
    at.seen.draw();
    at.seen.into()
}

pub fn new_site(theme: Theme) -> Shown {
    let requests = vec![asked::elsewhere(1)];
    in_chat(theme, requests, Secrets::in_use).seen.into()
}

pub fn elsewhere(theme: Theme) -> Shown {
    let requests = vec![asked::servers(1)];
    in_chat(theme, requests, Secrets::in_use).seen.into()
}

fn allowed(theme: Theme) -> Asking {
    let mut at = in_chat(theme, vec![asked::servers(1)], Secrets::in_use);
    at.seen.paste("not-a-key-only-a-picture");
    at.seen.code(KeyCode::Enter);
    at.seen.w.advance(1000);
    at.seen.draw();
    at
}

pub fn reading(theme: Theme) -> Shown {
    allowed(theme).seen.into()
}

/// What the chat keeps of a key that was allowed, while the agent reads with
/// it.
fn reads_there(theme: Theme) -> Asking {
    let mut at = in_chat(theme, Vec::new(), Secrets::in_use);
    asked::reads_there(at.here, &at.agent);
    at.seen.w.settle();
    at.seen.draw();
    at
}

pub fn asked_with_it(theme: Theme) -> Shown {
    let mut at = reads_there(theme);
    at.seen.click_on("Asked Hetzner 3 times");
    at.seen.draw();
    at.seen.into()
}

/// The same once it is done.
pub fn locked(theme: Theme) -> Shown {
    let mut at = reads_there(theme);
    asked::is_done(at.here, &at.agent);
    at.seen.w.settle();
    at.seen.draw();
    at.seen.into()
}

pub fn doing(theme: Theme) -> Shown {
    let mut at = allowed(theme);
    at.here
        .approvals(&at.agent, |asked| asked.doing = vec![asked::restarts(2)]);
    at.seen.w.advance(1000);
    at.seen.draw();
    at.seen.into()
}
