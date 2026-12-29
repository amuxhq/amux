//! Home: the agent list, the devices over it, adding a machine, pairing
//! and starting an agent.

use app_core::devices::DevicesAct;
use app_core::fleet::FleetAct;
use app_core::sandboxes::SandboxesAct;
use app_core::{Act, ByteKey, FieldId};
use app_world::{Machine, Sandboxes, Step, World, shown};
use crossterm::event::KeyCode;
use tui::Theme;
use ui_state::AgentKey;
use wire::claude_ask::Body as Ask;

use super::Shown;
use super::world::{ADA, command, lonely, read, term, text, walk_home};
use crate::seen::Seen;

/// A day's agents on three devices, one of them away: one asking, one at
/// work, idle ones, a family with work inside, and one settled.
fn day(theme: Theme) -> (Seen, Machine) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let laptop = w.machine("laptop");
    let den = w.machine("den-mini");
    w.pair(here, laptop);
    w.pair(here, den);
    let mut seen = term(w, here, theme);

    let asking = seen.agent("fix-login");
    seen.here
        .say(&asking, "Clear the build and run the tests again.");
    let ask = wire::ClaudePermissionAsk {
        tool_name: "Bash".to_owned(),
        input: Some(wire::ClaudeToolInput {
            subject: "rm -r build && just test".to_owned(),
            ..Default::default()
        }),
        ..Default::default()
    };
    seen.here.agent_asks(&asking, "one", Ask::Permission(ask));

    let working = seen.agent("spec-review");
    seen.here
        .say(&working, "Review the store spec against the code.");
    seen.here.agent_does(
        &working,
        &[
            read("docs/STORE.md"),
            command("just test //crates/store:", "ok"),
            Step::Pause { ms: 600_000 },
        ],
    );

    let idle = seen.agent("tidy-docs");
    seen.here.say(&idle, "Tidy the user guide's headings.");
    seen.here.agent_says(
        &idle,
        "The headings now follow one style, and the links still resolve.",
    );

    let planner = seen.agent("planner");
    seen.here.say(&planner, "Plan the relay's next release.");
    seen.here.starts_inside(&planner, "survey-redraws");

    let exited = seen.agent("lint-fix");
    seen.here
        .say(&exited, "Fix the lint warnings in the relay.");
    seen.here.agent_does(
        &exited,
        &[text("Fixed all eleven."), Step::Exit { code: 1 }],
    );

    let settled = seen.agent("old-work");
    seen.here.agent_says(&settled, "Merged.");
    seen.w.settle();
    seen.fleet(FleetAct::SettleNow(settled));

    let api = laptop.agent("api-tests");
    seen.w.settle();
    laptop.agent_says(&api, "All 214 tests pass.");
    let nightly = den.agent("nightly-build");
    seen.w.settle();
    den.agent_says(&nightly, "The nightly is built.");
    seen.w.settle();
    seen.w.cut(here, den);
    seen.w.settle();
    seen.draw();
    (seen, laptop)
}

pub fn first_run(theme: Theme) -> Shown {
    lonely(theme).into()
}

pub fn busy(theme: Theme) -> Shown {
    day(theme).0.into()
}

fn filtered(theme: Theme, word: &str) -> Shown {
    let (mut seen, _) = day(theme);
    seen.press('/');
    seen.typed(word);
    seen.into()
}

pub fn filter(theme: Theme) -> Shown {
    filtered(theme, "spec")
}

pub fn no_matches(theme: Theme) -> Shown {
    filtered(theme, "zebra")
}

fn named(seen: &Seen, name: &str) -> AgentKey {
    let agents = seen.here.agents();
    let found = agents
        .into_iter()
        .find(|agent| seen.here.name_of(agent) == name);
    found.unwrap_or_else(|| panic!("{name} is listed"))
}

pub fn settle(theme: Theme) -> Shown {
    let (mut seen, _) = day(theme);
    let working = named(&seen, "spec-review");
    seen.fleet(FleetAct::Highlight(Some(working)));
    seen.press('x');
    seen.into()
}

/// Asking to delete a settled agent here brings it back among the idle
/// ones with no question asked: the nearest is the settled agent lit,
/// where `x` would ask.
pub fn delete(theme: Theme) -> Shown {
    let (mut seen, _) = day(theme);
    seen.fleet(FleetAct::Fold {
        section: app_core::SectionKind::Closed,
        folded: false,
    });
    let settled = named(&seen, "old-work");
    seen.fleet(FleetAct::Highlight(Some(settled)));
    seen.into()
}

pub fn rename(theme: Theme) -> Shown {
    let (mut seen, _) = day(theme);
    let idle = named(&seen, "tidy-docs");
    seen.fleet(FleetAct::Highlight(Some(idle)));
    seen.press('r');
    seen.typed("-v2");
    seen.into()
}

pub fn finish_setup(theme: Theme) -> Shown {
    let mut seen = super::world::first_run(theme);
    walk_home(&mut seen);
    seen.code(KeyCode::Down);
    seen.into()
}

/// Devices: the laptop paired, the den away, and a computer nearby that
/// is not paired.
pub fn hosts(theme: Theme) -> Shown {
    let (mut seen, _) = day(theme);
    let attic = seen.w.machine("attic");
    let here = seen.here;
    seen.w.nearby(here, attic);
    seen.press('h');
    seen.into()
}

pub fn hosts_empty(theme: Theme) -> Shown {
    let mut seen = lonely(theme);
    seen.press('h');
    seen.into()
}

/// The coding tools of a paired computer nobody sits at.
fn tools(theme: Theme) -> (Seen, Machine) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let atlas = w.machine("atlas");
    w.pair(here, atlas);
    shown::tools(atlas, ADA);
    here.sandboxes(|at| at.on = true);
    atlas.says_of_sandboxes(Some(shown::offered("ada", wire::RootAccess::Free, "")));
    let mut seen = term(w, here, theme);
    seen.press('h');
    devices(&mut seen, DevicesAct::Open(ByteKey(atlas.host_id())));
    (seen, atlas)
}

fn signs_in(theme: Theme, program: &str) -> Shown {
    signs_in_on(tools(theme), program)
}

fn signs_in_on((mut seen, atlas): (Seen, Machine), program: &str) -> Shown {
    let act = SandboxesAct::SignInOn {
        device: ByteKey(atlas.host_id()),
        program: program.to_owned(),
    };
    seen.send(Act::Sandboxes(ByteKey(seen.here.profile()), act));
    seen.into()
}

pub fn hosts_tools(theme: Theme) -> Shown {
    tools(theme).0.into()
}

pub fn hosts_sign_in(theme: Theme) -> Shown {
    signs_in(theme, "claude")
}

pub fn hosts_sign_in_code(theme: Theme) -> Shown {
    signs_in(theme, "codex")
}

pub fn hosts_sign_in_locked(theme: Theme) -> Shown {
    let (seen, atlas) = tools(theme);
    let locked = wire::program_sign_in_card::State::Locked(true);
    atlas.sandboxes(|at| {
        at.sign_ins.insert("claude".to_owned(), vec![locked]);
    });
    signs_in_on((seen, atlas), "claude")
}

// --- adding a machine over SSH ---------------------------------------------------

/// The studio reaches a machine called nova over SSH, which SSH asks
/// `asks` of first, and the devices are open.
fn over_ssh(theme: Theme, asks: &[(&str, &str)]) -> Seen {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let nova = w.machine("nova");
    w.reaches_over_ssh(here, nova, asks);
    let mut seen = term(w, here, theme);
    seen.press('h');
    seen
}

fn devices(seen: &mut Seen, act: DevicesAct) {
    let profile = ByteKey(seen.here.profile());
    seen.send(Act::Devices(profile, act));
}

fn adds_nova(seen: &mut Seen) {
    let ssh = seen
        .app
        .screen()
        .pages
        .devices
        .as_ref()
        .map(|devices| devices.ssh.clone());
    let nova = ssh
        .into_iter()
        .flatten()
        .find(|machine| machine.name == "nova");
    if let Some(nova) = nova {
        super::world::press(seen, &nova.add);
    } else {
        devices(seen, DevicesAct::Add("nova".to_owned()));
    }
    let confirm = seen
        .app
        .screen()
        .pages
        .devices
        .as_ref()
        .and_then(|devices| devices.choosing.as_ref())
        .map(|choosing| choosing.add.clone());
    if let Some(confirm) = confirm {
        super::world::press(seen, &confirm);
    }
}

pub fn add_machine(theme: Theme) -> Shown {
    over_ssh(theme, &[]).into()
}

pub fn add_question(theme: Theme) -> Shown {
    let mut seen = over_ssh(theme, &[("ada@nova's password:", "hunter2")]);
    adds_nova(&mut seen);
    seen.into()
}

/// Answers what SSH asks, as typing it and pressing send does.
fn answers_ssh(seen: &mut Seen, words: &str) {
    let profile = ByteKey(seen.here.profile());
    seen.app.type_into(&FieldId::SshReply(profile), words);
    let devices = seen.app.screen().pages.devices.as_ref();
    let adding = devices.and_then(|devices| devices.adding.as_ref());
    let send = adding
        .and_then(|adding| adding.question.as_ref())
        .map(|question| question.send.clone());
    if let Some(send) = send {
        super::world::press(seen, &send);
    }
    seen.draw();
}

/// Part way: SSH has been answered once and asks again, so the step under
/// way shows with the ones to come.
pub fn add_steps(theme: Theme) -> Shown {
    let asks = [
        (
            "The authenticity of host 'nova' can't be established. Continue connecting (yes/no)?",
            "yes",
        ),
        ("ada@nova's password:", "hunter2"),
    ];
    let mut seen = over_ssh(theme, &asks);
    adds_nova(&mut seen);
    answers_ssh(&mut seen, "yes");
    seen.into()
}

/// The wrong password, which ends the adding with why and a way to try
/// again.
pub fn add_failed(theme: Theme) -> Shown {
    let mut seen = over_ssh(theme, &[("ada@nova's password:", "hunter2")]);
    adds_nova(&mut seen);
    answers_ssh(&mut seen, "hunter3");
    seen.into()
}

pub fn add_done(theme: Theme) -> Shown {
    let mut seen = over_ssh(theme, &[]);
    adds_nova(&mut seen);
    seen.into()
}

/// One that can run sandboxes says so where adding it ends.
pub fn add_done_computer(theme: Theme) -> Shown {
    let mut w = World::new(1);
    let (here, atlas) = (w.machine("studio"), w.server("nova"));
    here.sandboxes(Sandboxes::all_well);
    let says = shown::offered("ada", wire::RootAccess::Password, "");
    atlas.says_of_sandboxes(Some(says));
    w.reaches_over_ssh(here, atlas, &[]);
    let mut seen = term(w, here, theme);
    seen.press('h');
    adds_nova(&mut seen);
    seen.into()
}

// --- pairing -----------------------------------------------------------------

/// The studio and a computer nearby, the devices open on the studio;
/// SSH reaches it from the studio or not.
fn nearby(theme: Theme, ssh: bool) -> (Seen, Machine) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let den = w.machine("den-mini");
    w.nearby(here, den);
    if ssh {
        w.reaches_over_ssh(here, den, &[]);
    }
    let mut seen = term(w, here, theme);
    seen.press('h');
    (seen, den)
}

fn pairs_with(seen: &mut Seen, name: &str) {
    let rows = seen
        .app
        .screen()
        .pages
        .devices
        .as_ref()
        .map(|devices| devices.rows.clone());
    let row = rows.into_iter().flatten().find(|row| row.name == name);
    if let Some(row) = row {
        super::world::press(seen, &row.pair);
    }
}

pub fn pair_compare(theme: Theme) -> Shown {
    let (mut seen, _den) = nearby(theme, false);
    pairs_with(&mut seen, "den-mini");
    seen.into()
}

pub fn pair_nobody(theme: Theme) -> Shown {
    let (mut seen, den) = nearby(theme, false);
    pairs_with(&mut seen, "den-mini");
    let here = seen.here;
    seen.w.cut(here, den);
    seen.w.advance(60_000);
    seen.into()
}

pub fn pair_nobody_over_ssh(theme: Theme) -> Shown {
    let (mut seen, den) = nearby(theme, true);
    let here = seen.here;
    pairs_with(&mut seen, "den-mini");
    seen.w.cut(here, den);
    seen.w.advance(60_000);
    seen.into()
}

/// The den, nearby, asks the studio to pair: an app on it presses Pair.
/// The terminal shows a device's ask on its devices, nowhere else.
fn asked(theme: Theme) -> (Seen, app_test::TestApp<app_desk::DeskCore>) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let den = w.machine("den-mini");
    w.nearby(here, den);
    let mut there = w.attach::<app_desk::DeskCore>(den);
    let mut seen = term(w, here, theme);
    let agent = seen.agent("fix-login");
    seen.here.agent_says(&agent, "The login works again.");
    there.press_stale(app_desk::DeskIntent::OpenPage(app_core::Page::Devices));
    seen.w.settle();
    let rows = there
        .screen()
        .pages
        .devices
        .as_ref()
        .map(|devices| devices.rows.clone());
    let studio = rows.into_iter().flatten().find(|row| row.name == "studio");
    let studio = studio.expect("the den lists the studio");
    there.press(&studio.pair);
    seen.w.settle();
    seen.press('h');
    (seen, there)
}

pub fn pair_asked(theme: Theme) -> Shown {
    let (seen, there) = asked(theme);
    Shown::from(seen).keeping(there)
}

pub fn pair_asked_open(theme: Theme) -> Shown {
    pair_asked(theme)
}

pub fn pair_add(theme: Theme) -> Shown {
    let mut seen = lonely(theme);
    seen.press('h');
    devices(&mut seen, DevicesAct::ShowCode);
    seen.into()
}

// --- a new agent ---------------------------------------------------------------

pub fn new_agent(theme: Theme) -> Shown {
    let (mut seen, _) = day(theme);
    seen.press('n');
    seen.typed("Find why the relay drops idle links");
    seen.into()
}

/// The terminal starts an agent where amux was started, and draws no
/// folder chooser: the nearest is the new agent with its folder named.
pub fn new_agent_browsing(theme: Theme) -> Shown {
    let (mut seen, _) = day(theme);
    seen.press('n');
    seen.into()
}

pub fn new_agent_path(theme: Theme) -> Shown {
    new_agent_browsing(theme)
}

/// Which agent it is shows on the box's edge, a click stepping through
/// those the device offers.
pub fn new_agent_agents(theme: Theme) -> Shown {
    new_agent_browsing(theme)
}
