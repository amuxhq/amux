//! Agents that run in a sandbox: starting one, the page about them, and
//! what is said when one is not at work. Each is reached by the keys a
//! person would press.

use app_core::devices::DevicesAct;
use app_core::fleet::FleetAct;
use app_core::kit::Kind;
use app_core::new_agent::{NewAgentAct, RunsIn};
use app_core::sandboxes::{SandboxesAct, SharedText};
use app_core::{Act, ByteKey, FieldId};
use app_world::shown::{self, SHOP, SITE};
use app_world::{Machine, Sandboxes, World};
use crossterm::event::KeyCode;
use tui::Theme;
use ui_state::AgentKey;
use wire::{RootAccess, SandboxStatus, SandboxTrouble};

use super::Shown;
use super::world::{press, term};
use crate::seen::Seen;

const ADA: &str = "ada@example.com";
const TASK: &str = "Round the cart totals once, at the end.";

/// A device whose sandboxes run on boat, and one of them.
/// Its person pays for Pro.
fn boxed(theme: Theme, change: impl FnOnce(&mut Sandboxes)) -> (Seen, Machine) {
    let mut w = World::new(1);
    w.at_account(ADA, |account| account.pays = true);
    let here = w.machine("studio");
    here.sign_in(ADA);
    boxed_on(w, here, theme, change)
}

fn boxed_on(
    mut w: World,
    here: Machine,
    theme: Theme,
    change: impl FnOnce(&mut Sandboxes),
) -> (Seen, Machine) {
    let sandbox = w.machine("boat");
    w.pair(here, sandbox);
    let checked_out = [
        (here, "src/shop", SHOP),
        (here, "src/website", SITE),
        (sandbox, "work/shop", SHOP),
    ];
    for (at, folder, address) in checked_out {
        at.write(&format!("{folder}/README.md"), "# Read me\n");
        at.repo(folder);
        let url = format!("https://{address}.git");
        at.git(folder, &["remote", "add", "origin", &url]);
    }
    let agents = [
        (
            "claude",
            "pricing-page",
            "src/website",
            "Rewrite the pricing page.",
            "It’s rewritten.",
        ),
        (
            "codex",
            "cart-tests",
            "src/shop",
            "Make the cart tests faster.",
            "They take 4 seconds.",
        ),
    ];
    for (provider, name, folder, task, saying) in agents {
        let agent = here.agent_of(provider, name, &format!("~/{folder}"));
        here.say(&agent, task);
        here.agent_says(&agent, saying);
    }
    here.sandboxes(change);
    here.has_as_a_sandbox(sandbox, false);
    (term(w, here, theme), sandbox)
}

fn does(seen: &mut Seen, act: SandboxesAct) {
    let profile = ByteKey(seen.here.profile());
    seen.send(Act::Sandboxes(profile, act));
    seen.draw();
}

/// Ctrl+S, then a setting's letter.
fn set(seen: &mut Seen, letter: char) {
    seen.ctrl('s');
    seen.press(letter);
}

/// The New Agent page with a sandbox of `shop` chosen and a task written.
fn new_sandbox(seen: &mut Seen) {
    seen.press('n');
    let profile = ByteKey(seen.here.profile());
    let sandbox = NewAgentAct::RunIn(RunsIn::NewSandbox);
    seen.send(Act::NewAgent(profile, sandbox));
    seen.draw();
    set(seen, 'd');
    seen.typed("shop");
    seen.code(KeyCode::Enter);
    seen.typed(TASK);
}

// --- their page ---------------------------------------------------------------

/// Two repositories, one with a file of secrets, sandboxes awake and
/// asleep, and Codex signed out there.
fn on_the_page(theme: Theme, change: impl FnOnce(&mut Sandboxes)) -> Seen {
    let (mut seen, _) = boxed(theme, change);
    seen.press('w');
    seen
}

pub fn notice(theme: Theme) -> Shown {
    boxed(theme, Sandboxes::in_use).0.into()
}

pub fn page(theme: Theme) -> Shown {
    on_the_page(theme, Sandboxes::in_use).into()
}

pub fn none(theme: Theme) -> Shown {
    on_the_page(theme, |at| at.on = true).into()
}

/// A device nobody has said is theirs, and machines none of them knows.
pub fn left_over(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    let laptop = seen.w.machine("laptop");
    seen.w.pair(seen.here, laptop);
    seen.w.nobody_said_whose(seen.here, laptop);
    seen.here.sandboxes(Sandboxes::left_over);
    seen.w.settle();
    seen.press('w');
    seen.into()
}

/// Shop's sandboxes, by how they stand.
fn on_a_repository(theme: Theme) -> Seen {
    let mut w = World::new(1);
    w.at_account(ADA, |account| account.pays = true);
    let here = w.machine("studio");
    here.sign_in(ADA);
    shown::sandboxes_of_shop(&mut w, here, here);
    let mut seen = term(w, here, theme);
    seen.press('w');
    does(&mut seen, SandboxesAct::OpenRepository(SHOP.to_owned()));
    seen
}

pub fn repository(theme: Theme) -> Shown {
    on_a_repository(theme).into()
}

pub fn forget_set_up(theme: Theme) -> Shown {
    let mut seen = on_a_repository(theme);
    does(&mut seen, SandboxesAct::ForgetSetUp(SHOP.to_owned()));
    seen.into()
}

pub fn delete_all(theme: Theme) -> Shown {
    let mut seen = on_a_repository(theme);
    let here = seen.here;
    does(
        &mut seen,
        SandboxesAct::DeleteAllAt(ByteKey(here.host_id())),
    );
    seen.into()
}

pub fn edit_file(theme: Theme) -> Shown {
    let mut seen = on_the_page(theme, Sandboxes::in_use);
    let env = SharedText::File {
        repository: SHOP.to_owned(),
        path: ".env".to_owned(),
    };
    does(&mut seen, SandboxesAct::EditText(env));
    seen.into()
}

/// What every agent is told, and the person's skills, on a page of their own.
fn on_the_personal_page(theme: Theme) -> Seen {
    let mut seen = on_the_page(theme, |at| {
        at.in_use();
        at.told();
        at.to_import();
    });
    does(&mut seen, SandboxesAct::OpenPersonal);
    seen
}

pub fn personal(theme: Theme) -> Shown {
    on_the_personal_page(theme).into()
}

pub fn import(theme: Theme) -> Shown {
    let mut seen = on_the_personal_page(theme);
    does(&mut seen, SandboxesAct::FindPersonal);
    seen.into()
}

pub fn disconnect(theme: Theme) -> Shown {
    let mut seen = on_the_page(theme, Sandboxes::in_use);
    // Past those that aren't connected.
    for _ in 0..3 {
        seen.code(KeyCode::Down);
    }
    seen.press('d');
    seen.into()
}

/// The Mac in front, before it runs any.
pub fn this_computer(theme: Theme) -> Shown {
    here(theme, shown::offered_here, None)
}

pub fn this_computer_set_up(theme: Theme) -> Shown {
    here(
        theme,
        shown::offered_here,
        Some(SandboxesAct::SetUpOnDevice),
    )
}

pub fn this_computer_on(theme: Theme) -> Shown {
    here(theme, shown::held_here, None)
}

pub fn this_computer_change(theme: Theme) -> Shown {
    here(theme, shown::held_here, Some(SandboxesAct::ChangeOnDevice))
}

pub fn this_computer_turn_off(theme: Theme) -> Shown {
    here(theme, shown::held_here, Some(SandboxesAct::TurnOffOnDevice))
}

fn here(
    theme: Theme,
    stands: fn(&mut World, Machine),
    act: Option<fn(ByteKey) -> SandboxesAct>,
) -> Shown {
    let (mut seen, _) = boxed(theme, |at| at.on = true);
    stands(&mut seen.w, seen.here);
    seen.press('w');
    if let Some(act) = act {
        let id = ByteKey(seen.here.host_id());
        does(&mut seen, act(id));
    }
    seen.into()
}

/// The person's own computers beside boat, each as it stands.
pub fn computers(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    shown::computers(&mut seen.w, seen.here);
    seen.w.settle();
    seen.press('w');
    seen.into()
}

/// A computer of the person's that says this of itself.
fn a_computer(theme: Theme, says: wire::SandboxesOnHost) -> (Seen, Machine) {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    let atlas = seen.w.server("atlas");
    seen.w.pair(seen.here, atlas);
    atlas.says_of_sandboxes(Some(says));
    seen.w.settle();
    seen.press('w');
    (seen, atlas)
}

fn setting_up(theme: Theme, account: &str, root: RootAccess) -> (Seen, Machine) {
    let (mut seen, atlas) = a_computer(theme, shown::offered(account, root, ""));
    atlas.sandboxes(|at| at.sudo = "open sesame".to_owned());
    does(
        &mut seen,
        SandboxesAct::SetUpOnDevice(ByteKey(atlas.host_id())),
    );
    (seen, atlas)
}

pub fn computer_set_up(theme: Theme) -> Shown {
    setting_up(theme, "ada", RootAccess::Password).0.into()
}

fn with_password(theme: Theme, text: &str) -> Shown {
    let (mut seen, _) = setting_up(theme, "ada", RootAccess::Password);
    seen.typed(text);
    seen.code(KeyCode::Enter);
    seen.into()
}

pub fn computer_wrong_password(theme: Theme) -> Shown {
    with_password(theme, "open says me")
}

pub fn computer_begun(theme: Theme) -> Shown {
    with_password(theme, "open sesame")
}

pub fn computer_administrator(theme: Theme) -> Shown {
    setting_up(theme, "jlw", RootAccess::Administrator).0.into()
}

fn on_a_computer(theme: Theme, does_there: impl FnOnce(ByteKey) -> SandboxesAct) -> Seen {
    let (mut seen, atlas) = a_computer(theme, shown::held(|_| {}));
    let id = atlas.host_id();
    seen.here
        .sandboxes(|it| it.on_a_computer(id.clone(), "atlas"));
    seen.w.settle();
    does(&mut seen, does_there(ByteKey(id)));
    seen
}

pub fn computer_change(theme: Theme) -> Shown {
    let mut seen = on_a_computer(theme, SandboxesAct::ChangeOnDevice);
    does(&mut seen, SandboxesAct::GiveMemory(48));
    seen.into()
}

pub fn computer_turn_off(theme: Theme) -> Shown {
    on_a_computer(theme, SandboxesAct::TurnOffOnDevice).into()
}

/// With nothing connected, a computer the person has comes first.
pub fn new_computer(theme: Theme) -> Shown {
    let says = shown::offered("ada", RootAccess::Password, "");
    let (mut seen, _) = a_computer(theme, says);
    seen.here.sandboxes(|at| at.said.providers.clear());
    seen.w.settle();
    seen.code(KeyCode::Esc);
    new_sandbox(&mut seen);
    seen.into()
}

// --- a new agent ---------------------------------------------------------------

pub fn new(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    new_sandbox(&mut seen);
    seen.into()
}

pub fn new_from(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    new_sandbox(&mut seen);
    set(&mut seen, 'f');
    seen.into()
}

pub fn new_from_outside(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    new_sandbox(&mut seen);
    set(&mut seen, 'f');
    seen.typed("490");
    seen.code(KeyCode::Enter);
    seen.code(KeyCode::Tab);
    seen.into()
}

/// Where it can run: the folder, a worktree, and everything a sandbox can run
/// on.
pub fn new_places(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    shown::computers(&mut seen.w, seen.here);
    seen.w.settle();
    new_sandbox(&mut seen);
    set(&mut seen, 'w');
    seen.into()
}

/// Nothing is connected or signed in to, and nobody has an account.
fn unconnected(theme: Theme) -> Seen {
    let mut w = World::new(1);
    w.at_account(ADA, |account| account.pays = true);
    let here = w.machine("studio");
    let (mut seen, _) = boxed_on(w, here, theme, |at| {
        at.first();
        at.said.providers.clear();
        at.said.sign_ins.clear();
    });
    shown::offered_here(&mut seen.w, here);
    new_sandbox(&mut seen);
    seen
}

pub fn new_connect(theme: Theme) -> Shown {
    unconnected(theme).into()
}

/// Everything there is to choose.
fn choosing(theme: Theme) -> Seen {
    let mut seen = unconnected(theme);
    does(&mut seen, SandboxesAct::AddProvider);
    seen
}

pub fn new_where(theme: Theme) -> Shown {
    choosing(theme).into()
}

pub fn new_signed_out(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::signs_in);
    new_sandbox(&mut seen);
    set(&mut seen, 'a');
    seen.typed("codex");
    seen.code(KeyCode::Enter);
    seen.into()
}

/// The first sandbox of all, whose repository has files git leaves out.
fn first(theme: Theme) -> Seen {
    let (mut seen, _) = boxed(theme, |at| {
        at.first();
        at.said.sign_ins[0].works = false;
    });
    new_sandbox(&mut seen);
    seen
}

pub fn new_first(theme: Theme) -> Shown {
    first(theme).into()
}

/// The same once everything is there.
pub fn new_ready(theme: Theme) -> Shown {
    let mut seen = first(theme);
    seen.here.sandboxes(|at| at.said.sign_ins[0].works = true);
    seen.w.settle();
    seen.draw();
    seen.into()
}

/// The repositories one can be of: those the devices know, then GitHub's.
pub fn choose_repository(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, |at| {
        at.all_well();
        at.to_choose();
        at.said.repositories.truncate(1);
    });
    new_sandbox(&mut seen);
    set(&mut seen, 'd');
    seen.into()
}

/// Which files its sandboxes are to get, one of them added by its path.
pub fn share_files(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::to_share);
    does(&mut seen, SandboxesAct::FindFiles(SHOP.to_owned()));
    // Past the two that are offered.
    seen.code(KeyCode::Down);
    seen.code(KeyCode::Down);
    seen.typed("config/payments.json");
    seen.code(KeyCode::Enter);
    seen.into()
}

// --- what is asked ---------------------------------------------------------------

/// The first cloud offered: a cloud needs Pro, which nobody here has.
fn without_pro(theme: Theme) -> Seen {
    let mut seen = choosing(theme);
    seen.click_on("Fly Sprites");
    seen
}

pub fn connect_pro(theme: Theme) -> Shown {
    without_pro(theme).into()
}

/// It goes on by itself once they have it.
fn connecting(theme: Theme) -> Seen {
    let mut seen = without_pro(theme);
    seen.here.sign_in(ADA);
    seen.w.settle();
    seen.draw();
    seen
}

pub fn connect(theme: Theme) -> Shown {
    connecting(theme).into()
}

fn typed(theme: Theme) -> Seen {
    let mut seen = connecting(theme);
    seen.typed("not_a_real_key");
    let key = FieldId::SandboxKey(ByteKey(seen.here.profile()));
    let written = seen.app.written(&key).text;
    assert_eq!(written, "not_a_real_key", "the field had the keys");
    seen
}

pub fn connect_typed(theme: Theme) -> Shown {
    typed(theme).into()
}

pub fn connect_refused(theme: Theme) -> Shown {
    let mut seen = typed(theme);
    seen.code(KeyCode::Enter);
    seen.into()
}

fn signing_in(theme: Theme, program: &str) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::signs_in);
    does(&mut seen, SandboxesAct::SignIn(program.to_owned()));
    seen.into()
}

pub fn sign_in(theme: Theme) -> Shown {
    signing_in(theme, "claude")
}

pub fn sign_in_code(theme: Theme) -> Shown {
    signing_in(theme, "github")
}

// --- one sandbox -------------------------------------------------------------------

/// The agent in the sandbox, at work on `shop`, with its chat open.
fn in_chat(theme: Theme) -> (Seen, Machine, AgentKey) {
    let (mut seen, sandbox) = boxed(theme, Sandboxes::all_well);
    let agent = sandbox.agent_in("cart-totals", "~/work/shop");
    sandbox.say(
        &agent,
        "The totals in the cart are off by a cent. Find out why and fix it.",
    );
    sandbox.agent_says(
        &agent,
        "Each line was rounded before the sum. Now only the sum is, and the tests cover carts of \
         up to fifty lines.",
    );
    seen.w.settle();
    seen.open(&agent);
    (seen, sandbox, agent)
}

fn trouble(theme: Theme, trouble: SandboxTrouble) -> Shown {
    said_of(theme, |said, _| said.trouble = trouble as i32).into()
}

/// The chat once its device says of the sandbox what `change` makes of it.
fn said_of(theme: Theme, change: impl FnOnce(&mut SandboxStatus, &AgentKey)) -> Seen {
    let (mut seen, sandbox, agent) = in_chat(theme);
    let mut said = shown::one(sandbox.host_id());
    change(&mut said, &agent);
    seen.here.sandboxes(|at| at.said.sandboxes = vec![said]);
    seen.w.settle();
    seen.draw();
    seen
}

pub fn set_up(theme: Theme) -> Shown {
    let mut seen = said_of(theme, |said, agent| shown::proposes(said, &agent.agent));
    seen.here.sandboxes(Sandboxes::shop_is_not_set_up);
    seen.w.settle();
    seen.draw();
    seen.into()
}

/// The chat works on the pull request of a stranger.
pub fn set_up_change(theme: Theme) -> Shown {
    let changes = |said: &mut SandboxStatus, agent: &AgentKey| {
        shown::proposes_a_change(said, &agent.agent);
        said.outside_author = Some("pat-dev".to_owned());
    };
    said_of(theme, changes).into()
}

pub fn add_key(theme: Theme) -> Shown {
    said_of(theme, |said, agent| {
        shown::proposes_a_key(said, &agent.agent)
    })
    .into()
}

pub fn set_up_ready(theme: Theme) -> Shown {
    let ready = |said: &mut SandboxStatus, agent: &AgentKey| {
        said.set_up_ready = Some(wire::SetUpReady {
            agent_id: agent.agent.clone(),
            at_ms: i64::MAX,
        });
    };
    said_of(theme, ready).into()
}

pub fn set_up_script(theme: Theme) -> Shown {
    let mut seen = said_of(theme, |_, _| {});
    let script = SandboxesAct::ViewScript(SHOP.to_owned());
    does(&mut seen, script);
    seen.into()
}

pub fn chat_memory(theme: Theme) -> Shown {
    trouble(theme, SandboxTrouble::OutOfMemory)
}

pub fn chat_waits(theme: Theme) -> Shown {
    let (mut seen, sandbox, _) = in_chat(theme);
    let said = shown::waits_for_memory(&mut seen.w, seen.here, sandbox.host_id());
    seen.here.sandboxes(|at| at.said.sandboxes = said);
    seen.w.settle();
    seen.draw();
    seen.into()
}

pub fn chat_offline(theme: Theme) -> Shown {
    let (mut seen, sandbox, _) = in_chat(theme);
    let said = shown::on_an_offline_computer(seen.here, sandbox.host_id());
    seen.here.sandboxes(|at| at.said.sandboxes = vec![said]);
    seen.w.settle();
    seen.draw();
    seen.into()
}

/// An agent here in a worktree.
pub fn chat_worktree(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    let here = seen.here;
    let folder = here.worktree("src/shop", "cart-totals");
    let agent = here.agent_in("cart-totals", &format!("~/{folder}"));
    here.say(&agent, TASK);
    let done =
        "Each line was rounded before the sum. Now only the sum is, and the cart tests pass.";
    here.agent_says(&agent, done);
    seen.w.settle();
    seen.open(&agent);
    seen.into()
}

pub fn chat_getting_ready(theme: Theme) -> Shown {
    let (mut seen, sandbox, _) = in_chat(theme);
    let said = shown::waits_for_a_computer(&mut seen.w, seen.here, sandbox.host_id());
    seen.here.sandboxes(|at| at.said.sandboxes = vec![said]);
    seen.w.settle();
    seen.draw();
    seen.into()
}

pub fn chat_never_answered(theme: Theme) -> Shown {
    trouble(theme, SandboxTrouble::NeverAnswered)
}

pub fn chat_pro(theme: Theme) -> Shown {
    trouble(theme, SandboxTrouble::NeedsPro)
}

/// A message waits for a start that is slow, or refused: as far as the state
/// `N` of [`shown::STARTS`].
pub fn chat_starts<const N: usize>(theme: Theme) -> Shown {
    let (mut seen, sandbox, agent) = in_chat(theme);
    let _held = seen.w.hold_request(&seen.app, Kind::SendInput, &agent);
    seen.typed(shown::ASKS);
    seen.code(KeyCode::Enter);
    let asked = seen.now();
    for (_, after, change) in &shown::STARTS[..=N] {
        let said = shown::starts(sandbox.host_id(), *change, asked);
        seen.here.sandboxes(|at| at.said.sandboxes = vec![said]);
        seen.w.advance(*after);
    }
    seen.w.settle();
    seen.draw();
    seen.into()
}

/// Its files or its changes, opened while it sleeps: the state `N` of
/// [`shown::TOOLS`].
pub fn tool<const N: usize>(theme: Theme) -> Shown {
    let (mut seen, sandbox, _) = in_chat(theme);
    let (_, after, change) = shown::TOOLS[N];
    let said = shown::starts(sandbox.host_id(), change, seen.now());
    seen.here.sandboxes(|at| at.said.sandboxes = vec![said]);
    seen.w.settle();
    let _held = [Kind::ListFolder, Kind::OpenReview]
        .map(|kind| seen.w.hold_request(&seen.app, kind, sandbox));
    seen.chord(if N == 0 { 'f' } else { 'r' });
    seen.w.advance(after);
    seen.w.settle();
    seen.draw();
    seen.into()
}

/// The list says why, of the agents whose sandboxes cannot start.
pub fn list(theme: Theme) -> Shown {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    let now = seen.now();
    shown::cannot_start(&mut seen.w, seen.here, now);
    seen.draw();
    seen.into()
}

/// With work in it that is nowhere else.
pub fn delete(theme: Theme) -> Shown {
    let (mut seen, sandbox, agent) = in_chat(theme);
    seen.here.sandboxes(|at| {
        at.said.sandboxes = vec![shown::one(sandbox.host_id())];
        at.holds_work(sandbox.host_id());
    });
    seen.w.settle();
    seen.chord('s');
    seen.fleet(FleetAct::Settle(agent.clone()));
    seen.fleet(FleetAct::Delete(agent));
    seen.draw();
    seen.into()
}

/// A laptop unpaired everywhere because it was lost, and what it had.
fn losing(theme: Theme) -> Seen {
    let (mut seen, _) = boxed(theme, Sandboxes::all_well);
    let laptop = seen.w.machine("laptop");
    let den = seen.w.machine("den-mini");
    seen.w.pair(seen.here, laptop);
    seen.w.pair(seen.here, den);
    seen.here.sandboxes(Sandboxes::had_everything);
    (seen.here).secrets(|it| it.in_use(&[laptop.as_opener()]));
    seen.w.settle();
    seen.press('h');
    let profile = ByteKey(seen.here.profile());
    let id = ByteKey(laptop.host_id());
    seen.send(Act::Devices(profile, DevicesAct::Unpair(id)));
    seen.draw();
    seen
}

pub fn lost(theme: Theme) -> Shown {
    losing(theme).into()
}

pub fn replace(theme: Theme) -> Shown {
    let mut seen = losing(theme);
    let list = seen.app.screen().pages.devices.as_ref();
    let asked = list.and_then(|list| list.unpair.as_ref());
    let unpair = asked.expect("it is asked about").unpair.clone();
    press(&mut seen, &unpair);
    seen.draw();
    seen.into()
}
