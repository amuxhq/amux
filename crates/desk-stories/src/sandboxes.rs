//! Agents that run in a sandbox: starting one, the page about them, and
//! what is said when one is not at work.

use app_core::devices::DevicesAct;
use app_core::fleet::FleetAct;
use app_core::kit::Kind;
use app_core::new_agent::{NewAgentAct, RunsIn, StartPoint};
use app_core::previews::PreviewsAct;
use app_core::sandboxes::{ProviderKind, SandboxesAct, SharedText};
use app_core::{Act, Button, FieldId, Page};
use app_desk::{DeskIntent, Shows, ToolsAct};
use app_world::shown::{self, SHOP, SITE};
use app_world::{Machine, Sandboxes, World};
use ui_state::AgentKey;
use wire::{ByteKey, RootAccess, SandboxStatus, SandboxTrouble};

use crate::desk::{Scene, Screens};
use crate::fleet::{MAC, Window, finishes, repositories, titled};

const ADA: &str = "ada@example.com";
/// What a new agent is asked to do.
const TASK: &str = "Round the cart totals once, at the end.";

/// A Mac whose sandboxes run on boat, and one of them.
struct Boxed {
    window: Window,
    mac: Machine,
    sandbox: Machine,
}

/// Its person pays for Pro.
fn boxed(change: impl FnOnce(&mut Sandboxes)) -> Boxed {
    let mut w = World::new(1);
    w.at_account(ADA, |account| account.pays = true);
    let mac = w.machine(MAC);
    mac.sign_in(ADA);
    boxed_on(w, mac, change)
}

fn boxed_on(mut w: World, mac: Machine, change: impl FnOnce(&mut Sandboxes)) -> Boxed {
    let sandbox = w.machine("boat");
    w.pair(mac, sandbox);
    repositories(mac, &["src/shop", "src/website"]);
    repositories(sandbox, &["work/shop"]);
    let checked_out = [
        (mac, "src/shop", SHOP),
        (mac, "src/website", SITE),
        (sandbox, "work/shop", SHOP),
    ];
    for (at, folder, address) in checked_out {
        let url = format!("https://{address}.git");
        at.git(folder, &["remote", "add", "origin", &url]);
    }
    let copy = titled(mac, "claude", "src/website", "Rewrite the pricing page");
    finishes(mac, &copy, "Rewrite the pricing page.", "It’s rewritten.");
    let cart = titled(mac, "codex", "src/shop", "Speed up the cart tests");
    finishes(
        mac,
        &cart,
        "Make the cart tests faster.",
        "They take 4 seconds.",
    );
    mac.sandboxes(change);
    mac.has_as_a_sandbox(sandbox, false);
    let window = Window::at(w, mac);
    Boxed {
        window,
        mac,
        sandbox,
    }
}

impl Boxed {
    fn does(&mut self, act: SandboxesAct) {
        let profile = self.window.profile();
        self.window.go(Act::Sandboxes(profile, act));
    }

    fn says(&mut self, change: impl FnOnce(&mut Sandboxes)) {
        self.mac.sandboxes(change);
        self.window.w.settle();
    }

    fn show(&mut self, screens: &Screens, name: &str) {
        self.window.show(screens, name);
    }

    fn choose(&mut self, buttons: &[Button], label: &str) {
        let button = buttons.iter().find(|button| button.label == label);
        let act = button.expect("the button is there").act.clone();
        self.window.press(&act);
    }

    fn choose_in_sheet(&mut self, label: &str) {
        let around = &self.window.app.screen().pages.sandboxes_around;
        let sheet = around.sheet.as_ref().expect("something is asked");
        let buttons = sheet.buttons.clone();
        self.choose(&buttons, label);
    }

    // --- a new agent ----------------------------------------------------------

    fn new_does(&mut self, act: NewAgentAct) {
        let profile = self.window.profile();
        self.window.go(Act::NewAgent(profile, act));
    }

    /// The New Agent page with a sandbox of `shop` chosen and this written.
    fn new_sandbox(&mut self, task: &str) {
        self.window.go(DeskIntent::OpenPage(Page::NewAgent));
        self.new_does(NewAgentAct::RunIn(RunsIn::NewSandbox));
        let page = self.window.app.screen().pages.new_agent.as_ref();
        let sandbox = page.and_then(|page| page.sandbox.as_ref());
        let sandbox = sandbox.expect("it runs in a sandbox");
        let shop = (sandbox.choose.yours.iter()).find(|one| one.name == "shop");
        let pick = shop.expect("shop is offered").pick.clone();
        self.window.press(&pick);
        let field = FieldId::NewAgent(self.window.profile());
        self.window.app.type_into(&field, task);
    }

    // --- one sandbox -----------------------------------------------------------

    /// The agent in the sandbox, at work on `shop`, with its chat open.
    fn in_chat(&mut self) -> AgentKey {
        let agent = titled(self.sandbox, "claude", "work/shop", "Fix the cart totals");
        finishes(
            self.sandbox,
            &agent,
            "The totals in the cart are off by a cent. Find out why and fix it.",
            "Each line was rounded before the sum. Now only the sum is, and the tests cover carts \
             of up to fifty lines.",
        );
        self.window.w.settle();
        let chat = self.mac.chat(&agent);
        self.window.go(DeskIntent::OpenChat(chat));
        agent
    }

    /// What its daemon says of the sandbox from now on.
    fn sandbox_is(&mut self, change: impl FnOnce(&mut SandboxStatus)) {
        let mut said = shown::one(self.sandbox.host_id());
        change(&mut said);
        self.says(|at| at.said.sandboxes = vec![said]);
    }

    fn in_trouble(&mut self, trouble: SandboxTrouble) {
        self.sandbox_is(|at| at.trouble = trouble as i32);
    }
}

pub const SCENES: &[Scene] = &[
    the_page,
    of_one_repository,
    nothing_connected,
    left_over,
    connecting,
    signing_in,
    starting_one,
    the_first,
    sharing_files,
    a_shared_file,
    instructions_and_skills,
    in_its_chat,
    in_a_worktree,
    starting_slowly,
    tools_beside_it,
    cannot_start,
    setting_up,
    deleting,
    a_lost_device,
    this_mac,
    this_mac_runs_them,
    their_computers,
    setting_a_computer_up,
    a_computer_for_an_administrator,
    changing_a_computer,
    a_computer_to_start_on,
];

/// Two repositories, one with a file of secrets, sandboxes awake and
/// asleep, and Codex signed out there.
fn the_page(screens: &Screens) {
    let mut at = boxed(Sandboxes::in_use);
    at.show(screens, "sandboxes.notice");
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.show(screens, "sandboxes.page");
    let page = at.window.app.screen().pages.sandboxes.as_ref();
    let runs = page.expect("the page is open").providers.iter();
    let mut runs = runs.flat_map(|group| &group.rows);
    let boat = runs.find(|row| row.name == "boat");
    let disconnect = boat.expect("it is connected").menu[0].act.clone();
    at.window.press(&disconnect);
    at.show(screens, "sandboxes.disconnect");
}

/// Shop's sandboxes, by how they stand; then forgetting how they are set up,
/// and deleting all of them at a provider before it is disconnected.
fn of_one_repository(screens: &Screens) {
    let mut w = World::new(1);
    w.at_account(ADA, |account| account.pays = true);
    let mac = w.machine(MAC);
    mac.sign_in(ADA);
    shown::sandboxes_of_shop(&mut w, mac, mac);
    let mut at = Boxed {
        window: Window::at(w, mac),
        mac,
        sandbox: mac,
    };
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.does(SandboxesAct::OpenRepository(SHOP.to_owned()));
    at.show(screens, "sandboxes.repository");
    at.does(SandboxesAct::ForgetSetUp(SHOP.to_owned()));
    at.show(screens, "sandboxes.forget-set-up");
    at.does(SandboxesAct::PutAwaySheet);
    at.does(SandboxesAct::DeleteAllAt(ByteKey(mac.host_id())));
    at.show(screens, "sandboxes.delete-all");
}

fn nothing_connected(screens: &Screens) {
    let mut at = boxed(|at| at.on = true);
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.show(screens, "sandboxes.none");
}

/// A device nobody has said is theirs, and machines none of them knows.
fn left_over(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let studio = at.window.w.machine("studio");
    at.window.w.pair(at.mac, studio);
    at.window.w.nobody_said_whose(at.mac, studio);
    at.says(Sandboxes::left_over);
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.show(screens, "sandboxes.left-over");
}

/// Fly is connected from the New Agent page, by somebody with no account yet,
/// with a token it does not take.
fn connecting(screens: &Screens) {
    let mut w = World::new(1);
    w.at_account(ADA, |account| account.pays = true);
    let mac = w.machine(MAC);
    let mut at = boxed_on(w, mac, |at| {
        at.first();
        at.said.providers.clear();
        at.said.sign_ins.clear();
    });
    shown::offered_here(&mut at.window.w, mac);
    at.new_sandbox(TASK);
    at.show(screens, "sandboxes.new-connect");
    at.does(SandboxesAct::AddProvider);
    at.show(screens, "sandboxes.new-where");
    at.does(SandboxesAct::Connect(ProviderKind::Sprites));
    at.show(screens, "sandboxes.connect-pro");
    mac.sign_in(ADA);
    at.window.w.settle();
    at.show(screens, "sandboxes.connect");
    let key = FieldId::SandboxKey(at.window.profile());
    at.window.app.type_into(&key, "not_a_token");
    at.show(screens, "sandboxes.connect-typed");
    at.choose_in_sheet("Connect");
    at.show(screens, "sandboxes.connect-refused");
}

fn signing_in(screens: &Screens) {
    let mut at = boxed(Sandboxes::signs_in);
    at.new_sandbox(TASK);
    at.show(screens, "sandboxes.new-signed-out");
    at.does(SandboxesAct::SignIn("claude".to_owned()));
    at.show(screens, "sandboxes.sign-in");
    at.does(SandboxesAct::PutAwaySheet);
    at.does(SandboxesAct::SignIn("github".to_owned()));
    at.show(screens, "sandboxes.sign-in-code");
}

fn starting_one(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    at.new_sandbox(TASK);
    at.show(screens, "sandboxes.new");
    let page = at.window.app.screen().pages.new_agent.as_ref();
    let from = page.and_then(|page| page.start_from.as_ref());
    let turn = from.expect("there is a menu").turn.clone();
    at.window.press(&turn);
    at.show(screens, "sandboxes.new-from");
    at.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(490)));
    at.show(screens, "sandboxes.new-from-outside");
}

/// The first sandbox of all, whose repository has files git leaves out: with
/// a sign-in missing, and once everything is there.
fn the_first(screens: &Screens) {
    let mut at = boxed(|at| {
        at.first();
        at.said.sign_ins[1].works = false;
    });
    at.new_sandbox(TASK);
    at.show(screens, "sandboxes.new-first");
    at.says(|at| at.said.sign_ins[1].works = true);
    at.show(screens, "sandboxes.new-ready");
    at.says(Sandboxes::to_choose);
    at.new_does(NewAgentAct::ChoosingRepository(true));
    at.show(screens, "sandboxes.choose-repository");
}

/// Which files its sandboxes are to get, one of them added by hand.
fn sharing_files(screens: &Screens) {
    let mut at = boxed(Sandboxes::to_share);
    at.does(SandboxesAct::FindFiles(SHOP.to_owned()));
    let added = "/Users/ada/src/shop/config/payments.json".to_owned();
    at.does(SandboxesAct::AddFiles(vec![added]));
    at.show(screens, "sandboxes.share-files");
}

/// The shop's `.env` open to be changed.
fn a_shared_file(screens: &Screens) {
    let mut at = boxed(Sandboxes::in_use);
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    let env = SharedText::File {
        repository: SHOP.to_owned(),
        path: ".env".to_owned(),
    };
    at.does(SandboxesAct::EditText(env));
    at.show(screens, "sandboxes.edit-file");
}

/// What every agent is told, and the person's skills, on
/// a page of their own, and what is on this Mac to copy.
fn instructions_and_skills(screens: &Screens) {
    let mut at = boxed(|at| {
        at.in_use();
        at.told();
        at.to_import();
    });
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.does(SandboxesAct::OpenPersonal);
    at.show(screens, "sandboxes.personal");
    let told = FieldId::SandboxInstructions(at.window.profile());
    at.window.app.type_into(&told, "\nAnswer in English.");
    at.show(screens, "sandboxes.personal-changed");
    at.does(SandboxesAct::UndoInstructions);
    at.does(SandboxesAct::FindPersonal);
    at.show(screens, "sandboxes.import");
}

/// An agent proposes how the shop is set up, then another line of it where
/// what it works on is a stranger's; and what is said once one is used.
fn setting_up(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let agent = at.in_chat();
    at.says(Sandboxes::shop_is_not_set_up);
    at.sandbox_is(|it| shown::proposes(it, &agent.agent));
    at.show(screens, "sandboxes.set-up");
    at.says(Sandboxes::all_well);
    at.sandbox_is(|it| {
        shown::proposes_a_change(it, &agent.agent);
        it.outside_author = Some("pat-dev".to_owned());
    });
    at.show(screens, "sandboxes.set-up-change");
    at.sandbox_is(|it| shown::proposes_a_key(it, &agent.agent));
    at.show(screens, "sandboxes.add-key");
    at.sandbox_is(|it| {
        it.set_up_ready = Some(wire::SetUpReady {
            agent_id: agent.agent.clone(),
            at_ms: i64::MAX,
        });
    });
    at.show(screens, "sandboxes.set-up-ready");
    at.does(SandboxesAct::ViewScript(SHOP.to_owned()));
    at.show(screens, "sandboxes.set-up-script");
}

fn in_its_chat(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    at.in_chat();
    at.in_trouble(SandboxTrouble::OutOfMemory);
    at.show(screens, "sandboxes.chat-memory");
    at.in_trouble(SandboxTrouble::NeverAnswered);
    at.show(screens, "sandboxes.chat-never-answered");
    at.in_trouble(SandboxTrouble::NeedsPro);
    at.show(screens, "sandboxes.chat-pro");
    let (of, sandbox) = (at.mac, at.sandbox.host_id());
    let said = shown::waits_for_memory(&mut at.window.w, of, sandbox.clone());
    at.says(|at| at.said.sandboxes = said);
    at.show(screens, "sandboxes.chat-waits");
    let said = shown::waits_for_a_computer(&mut at.window.w, of, sandbox);
    at.sandbox_is(|at| *at = said);
    at.show(screens, "sandboxes.chat-getting-ready");
    let sandbox = at.sandbox.host_id();
    let said = shown::on_an_offline_computer(of, sandbox);
    at.sandbox_is(|at| *at = said);
    at.show(screens, "sandboxes.chat-offline");
}

/// An agent on the Mac in a worktree.
fn in_a_worktree(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let mac = at.mac;
    let folder = mac.worktree("src/shop", "cart-totals");
    let agent = titled(mac, "claude", &folder, "Round the cart totals once");
    let done =
        "Each line was rounded before the sum. Now only the sum is, and the cart tests pass.";
    finishes(mac, &agent, "Round the cart totals once, at the end.", done);
    at.window.w.settle();
    let chat = at.mac.chat(&agent);
    at.window.go(DeskIntent::OpenChat(chat));
    at.show(screens, "chat.worktree");
}

/// A message waits for a start that is slow, or refused.
fn starting_slowly(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let agent = at.in_chat();
    let sandbox = at.sandbox.host_id();
    let window = &mut at.window;
    let held = (window.w).hold_request(&window.app, Kind::SendInput, &agent);
    let chat = at.mac.chat(&agent);
    let field = FieldId::Message(chat.clone());
    window.app.type_into(&field, shown::ASKS);
    let send = window.app.screen().chats[&chat].composer.send.clone();
    window.press(&send);
    let asked = window.app.now();
    for (name, after, change) in shown::STARTS {
        at.sandbox_is(|at| *at = shown::starts(sandbox.clone(), change, asked));
        at.window.w.advance(after);
        at.show(screens, name);
    }
    at.window.w.release(held);
}

/// Its files, a terminal, its changes and a page it serves, opened while it
/// sleeps.
fn tools_beside_it(screens: &Screens) {
    let open = |tool| Err(ToolsAct::Open(tool));
    let page = "http://localhost:3000/".to_owned();
    let tools = [
        open(Shows::Files),
        Err(ToolsAct::Terminal),
        open(Shows::Review),
        Ok(PreviewsAct::Link { url: page }),
    ];
    for ((name, after, change), opens) in shown::TOOLS.into_iter().zip(tools) {
        let mut at = boxed(Sandboxes::all_well);
        let agent = at.in_chat();
        let (chat, sandbox) = (at.mac.chat(&agent), at.sandbox.host_id());
        let asked = at.window.app.now();
        at.sandbox_is(|at| *at = shown::starts(sandbox, change, asked));
        let window = &mut at.window;
        let _held = [Kind::ListFolder, Kind::CreateTerminal, Kind::OpenReview]
            .map(|kind| window.w.hold_request(&window.app, kind, at.sandbox));
        window.go(match opens {
            Ok(link) => Act::Previews(chat, link).into(),
            Err(tool) => DeskIntent::Tools(chat, tool),
        });
        window.w.advance(after);
        at.show(screens, name);
    }
}

/// The list says why, of the agents whose sandboxes cannot start.
fn cannot_start(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let now = at.window.app.now();
    shown::cannot_start(&mut at.window.w, at.mac, now);
    at.window.go(DeskIntent::OpenPage(Page::NewAgent));
    at.show(screens, "sandboxes.list");
}

/// With work in it that is nowhere else.
fn deleting(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let agent = at.in_chat();
    at.sandbox_is(|_| {});
    at.says(|it| it.holds_work(agent.host.clone()));
    let profile = at.window.profile();
    for act in [FleetAct::Settle(agent.clone()), FleetAct::Delete(agent)] {
        at.window.go(Act::Fleet(profile.clone(), act));
    }
    at.show(screens, "sandboxes.delete");
}

/// A laptop unpaired everywhere because it was lost, and what it had.
fn a_lost_device(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let laptop = at.window.w.machine("laptop");
    let studio = at.window.w.machine("studio");
    at.window.w.pair(at.mac, laptop);
    at.window.w.pair(at.mac, studio);
    at.says(Sandboxes::had_everything);
    at.mac.secrets(|it| it.in_use(&[laptop.as_opener()]));
    at.window.go(DeskIntent::OpenPage(Page::Devices));
    let profile = at.window.profile();
    let id = ByteKey(laptop.host_id());
    at.window.go(Act::Devices(profile, DevicesAct::Unpair(id)));
    at.show(screens, "sandboxes.lost");
    let list = at.window.app.screen().pages.devices.as_ref();
    let asked = list.and_then(|list| list.unpair.as_ref());
    let unpair = asked.expect("it is asked about").unpair.clone();
    at.window.press(&unpair);
    at.show(screens, "sandboxes.replace");
}

/// A computer that can run sandboxes, paired with the Mac, from its row.
fn a_computer(says: wire::SandboxesOnHost) -> (Boxed, Machine) {
    let mut at = boxed(Sandboxes::all_well);
    let atlas = at.window.w.server("atlas");
    at.window.w.pair(at.mac, atlas);
    atlas.says_of_sandboxes(Some(says));
    at.window.w.settle();
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    (at, atlas)
}

fn type_password(at: &mut Boxed, text: &str) {
    let field = FieldId::SandboxKey(at.window.profile());
    at.window.app.type_into(&field, text);
}

/// The Mac in front: before it runs any, and once it does.
fn this_mac(screens: &Screens) {
    let mut at = boxed(|at| at.on = true);
    shown::offered_here(&mut at.window.w, at.mac);
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.show(screens, "sandboxes.this-computer");
    at.does(SandboxesAct::SetUpOnDevice(ByteKey(at.mac.host_id())));
    at.show(screens, "sandboxes.this-computer-set-up");
}

fn this_mac_runs_them(screens: &Screens) {
    let mut at = boxed(|at| at.on = true);
    shown::held_here(&mut at.window.w, at.mac);
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.show(screens, "sandboxes.this-computer-on");
    at.does(SandboxesAct::ChangeOnDevice(ByteKey(at.mac.host_id())));
    at.show(screens, "sandboxes.this-computer-change");
    at.does(SandboxesAct::TurnOffOnDevice(ByteKey(at.mac.host_id())));
    at.show(screens, "sandboxes.this-computer-turn-off");
}

/// The person's own computers beside boat, each as it stands.
fn their_computers(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    shown::computers(&mut at.window.w, at.mac);
    at.window.w.settle();
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.show(screens, "sandboxes.computers");
}

fn setting_a_computer_up(screens: &Screens) {
    let (mut at, atlas) = a_computer(shown::offered("ada", RootAccess::Password, ""));
    atlas.sandboxes(|it| it.sudo = "open sesame".to_owned());
    let host = || ByteKey(atlas.host_id());
    at.does(SandboxesAct::SetUpOnDevice(host()));
    at.show(screens, "sandboxes.computer-set-up");
    type_password(&mut at, "open says me");
    at.does(SandboxesAct::SendOnDevice);
    at.show(screens, "sandboxes.computer-wrong-password");
    type_password(&mut at, "open sesame");
    at.does(SandboxesAct::SendOnDevice);
    at.show(screens, "sandboxes.computer-begun");
}

/// Whoever is an administrator there runs a command.
fn a_computer_for_an_administrator(screens: &Screens) {
    let (mut at, atlas) = a_computer(shown::offered("jlw", RootAccess::Administrator, ""));
    at.does(SandboxesAct::SetUpOnDevice(ByteKey(atlas.host_id())));
    at.show(screens, "sandboxes.computer-administrator");
}

fn changing_a_computer(screens: &Screens) {
    let (mut at, atlas) = a_computer(shown::held(|_| {}));
    let id = atlas.host_id();
    at.says(|it| it.on_a_computer(id.clone(), "atlas"));
    at.does(SandboxesAct::ChangeOnDevice(ByteKey(id.clone())));
    at.does(SandboxesAct::GiveMemory(48));
    at.show(screens, "sandboxes.computer-change");
    at.does(SandboxesAct::PutAwaySheet);
    at.does(SandboxesAct::TurnOffOnDevice(ByteKey(id)));
    at.show(screens, "sandboxes.computer-turn-off");
}

/// With nothing connected, a computer the person has comes first.
fn a_computer_to_start_on(screens: &Screens) {
    let (mut at, _) = a_computer(shown::offered("ada", RootAccess::Password, ""));
    at.says(|it| it.said.providers.clear());
    at.new_sandbox(TASK);
    at.show(screens, "sandboxes.new-computer");
}
