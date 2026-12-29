//! Agents that run in a sandbox, started and looked after from a phone whose
//! one device is a Mac.

use app_core::devices::DevicesAct;
use app_core::fleet::FleetAct;
use app_core::kit::Kind;
use app_core::new_agent::{NewAgentAct, RunsIn, StartPoint};
use app_core::previews::PreviewsAct;
use app_core::sandboxes::{ProviderKind, SandboxesAct, SharedText};
use app_core::{Act, AgentKey, FieldId, Tool};
use app_phone::{PhoneConfig, PhoneIntent, PhonePage, Tab};
use app_world::shown::{self, SHOP, SITE};
use app_world::{Machine, Sandboxes, World};
use wire::{ByteKey, RootAccess, SandboxStatus, SandboxTrouble};

use crate::pocket::{ADA, MAC, PHONE, Pocket, Scene, Screens, finishes, repositories, titled};

pub const SCENES: &[Scene] = &[
    the_page,
    of_one_repository,
    nothing_connected,
    left_over,
    connecting,
    signing_in,
    starting_one,
    the_first,
    with_only_a_phone,
    a_shared_file,
    instructions_and_skills,
    in_its_chat,
    in_a_worktree,
    starting_slowly,
    its_tools,
    cannot_start,
    setting_up,
    deleting,
    a_lost_device,
    their_computers,
    setting_a_computer_up,
    a_computer_for_an_administrator,
    changing_a_computer,
    a_computer_to_start_on,
];

struct Boxed {
    p: Pocket,
    sandbox: Machine,
    mac: Machine,
}

/// Its person pays for Pro.
fn boxed(change: impl FnOnce(&mut Sandboxes)) -> Boxed {
    boxed_for(true, change)
}

fn boxed_for(pays: bool, change: impl FnOnce(&mut Sandboxes)) -> Boxed {
    let mut w = World::new(1);
    w.at_account(ADA, |account| {
        account.pays = pays;
        account.trial_days = Some(7);
    });
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    let sandbox = w.machine("boat");
    phone.sign_in(ADA);
    w.pair(phone, mac);
    w.pair(phone, sandbox);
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
    phone.sandboxes(change);
    phone.has_as_a_sandbox(sandbox, false);
    let p = Pocket::at(w, phone, PhoneConfig::android());
    Boxed { p, sandbox, mac }
}

impl Boxed {
    fn does(&mut self, act: SandboxesAct) {
        let profile = self.p.profile();
        self.p.go(Act::Sandboxes(profile, act));
    }

    fn says(&mut self, change: impl FnOnce(&mut Sandboxes)) {
        self.p.phone.sandboxes(change);
        self.p.w.settle();
    }

    fn show(&mut self, screens: &Screens, name: &str) {
        self.p.write(screens, name);
    }

    fn new_does(&mut self, act: NewAgentAct) {
        let profile = self.p.profile();
        self.p.go(Act::NewAgent(profile, act));
    }

    /// The New Agent page with a sandbox of `shop` chosen.
    fn new_sandbox(&mut self) {
        self.p.go(PhoneIntent::Open(PhonePage::NewAgent));
        self.new_does(NewAgentAct::RunIn(RunsIn::NewSandbox));
        self.new_does(NewAgentAct::Repository(SHOP.to_owned()));
    }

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
        self.p.w.settle();
        let chat = self.p.phone.chat(&agent);
        self.p.go(PhoneIntent::Open(PhonePage::Chat(chat)));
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

fn the_page(screens: &Screens) {
    let mut at = boxed(Sandboxes::in_use);
    at.show(screens, "sandboxes.notice");
    at.p.go(PhoneIntent::Accounts);
    at.show(screens, "sandboxes.the-way-there");
    at.p.go(PhoneIntent::Open(PhonePage::Sandboxes));
    at.show(screens, "sandboxes.page");
    let page = at.p.app.screen().pages.sandboxes.as_ref();
    let runs = page.expect("the page is open").providers.iter();
    let mut runs = runs.flat_map(|group| &group.rows);
    let boat = runs.find(|row| row.name == "boat");
    let disconnect = boat.expect("it is connected").menu[0].act.clone();
    at.p.press(&disconnect);
    at.show(screens, "sandboxes.disconnect");
}

/// Shop's sandboxes, by how they stand; then forgetting how they are set up,
/// and deleting all of them at a provider before it is disconnected.
fn of_one_repository(screens: &Screens) {
    let mut w = World::new(1);
    w.at_account(ADA, |account| account.pays = true);
    let phone = w.phone(PHONE);
    phone.sign_in(ADA);
    let mac = w.machine(MAC);
    w.pair(phone, mac);
    shown::sandboxes_of_shop(&mut w, phone, mac);
    let mut at = Boxed {
        p: Pocket::at(w, phone, PhoneConfig::android()),
        sandbox: phone,
        mac,
    };
    at.p.go(PhoneIntent::Open(PhonePage::Sandboxes));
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
    at.p.go(PhoneIntent::Open(PhonePage::Sandboxes));
    at.show(screens, "sandboxes.none");
}

/// A device nobody has said is theirs, and machines none of them knows.
fn left_over(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let studio = at.p.w.machine("studio");
    at.p.w.pair(at.p.phone, studio);
    at.p.w.nobody_said_whose(at.p.phone, studio);
    at.says(Sandboxes::left_over);
    at.p.go(PhoneIntent::Open(PhonePage::Sandboxes));
    at.show(screens, "sandboxes.left-over");
}

/// Fly is connected from the New Agent page, by somebody without Pro, with a
/// token it does not take.
fn connecting(screens: &Screens) {
    let mut at = boxed_for(false, |at| {
        at.first();
        at.files.clear();
        at.said.providers.clear();
        at.said.sign_ins.clear();
    });
    at.new_sandbox();
    at.show(screens, "sandboxes.new-connect");
    at.does(SandboxesAct::AddProvider);
    at.show(screens, "sandboxes.new-where");
    at.does(SandboxesAct::Connect(ProviderKind::Sprites));
    at.show(screens, "sandboxes.connect-pro");
    at.p.w.at_account(ADA, |account| account.pays = true);
    at.p.w.settle();
    at.show(screens, "sandboxes.connect");
    let key = FieldId::SandboxKey(at.p.profile());
    at.p.app.type_into(&key, "not_a_token");
    at.show(screens, "sandboxes.connect-typed");
    at.does(SandboxesAct::SendKey);
    at.show(screens, "sandboxes.connect-refused");
}

fn signing_in(screens: &Screens) {
    let mut at = boxed(Sandboxes::signs_in);
    at.new_sandbox();
    let page = at.p.app.screen().pages.new_agent.as_ref();
    let mut agents = page.expect("New Agent is open").agents.iter();
    let codex = agents.find(|agent| agent.name == "Codex");
    let pick = codex.expect("Codex is offered").pick.clone();
    at.p.press(&pick);
    at.show(screens, "sandboxes.new-signed-out");
    at.does(SandboxesAct::SignIn("claude".to_owned()));
    at.show(screens, "sandboxes.sign-in");
    at.does(SandboxesAct::PutAwaySheet);
    at.does(SandboxesAct::SignIn("github".to_owned()));
    at.show(screens, "sandboxes.sign-in-code");
}

fn starting_one(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    at.new_sandbox();
    at.show(screens, "sandboxes.new");
    let page = at.p.app.screen().pages.new_agent.as_ref();
    let from = page.and_then(|page| page.start_from.as_ref());
    let turn = from.expect("there is a list").turn.clone();
    at.p.press(&turn);
    at.show(screens, "sandboxes.new-from");
    at.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(490)));
    at.show(screens, "sandboxes.new-from-outside");
}

/// The first sandbox of all, with a sign-in missing, and once everything is
/// there. A phone has no checkout, and so none of the files git leaves out.
fn the_first(screens: &Screens) {
    let mut at = boxed(|at| {
        at.first();
        at.files.clear();
        at.said.sign_ins[0].works = false;
    });
    at.new_sandbox();
    at.show(screens, "sandboxes.new-first");
    at.says(|at| at.said.sign_ins[0].works = true);
    at.show(screens, "sandboxes.new-ready");
}

/// Started from a phone with no computer: what is needed, and the repositories
/// on GitHub.
fn with_only_a_phone(screens: &Screens) {
    let mut w = World::new(1);
    w.at_account(ADA, |account| account.pays = true);
    let phone = w.phone(PHONE);
    phone.sign_in(ADA);
    phone.sandboxes(Sandboxes::alone);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    let profile = p.profile();
    p.go(PhoneIntent::UseTheCloud);
    p.write(screens, "sandboxes.new-alone");
    phone.sandboxes(Sandboxes::signed_in_to_github);
    p.w.settle();
    p.go(Act::NewAgent(
        profile,
        NewAgentAct::ChoosingRepository(true),
    ));
    p.write(screens, "sandboxes.choose-repository");
}

/// The shop's `.env` open to be changed.
fn a_shared_file(screens: &Screens) {
    let mut at = boxed(Sandboxes::in_use);
    at.p.go(PhoneIntent::Open(PhonePage::Sandboxes));
    let env = SharedText::File {
        repository: SHOP.to_owned(),
        path: ".env".to_owned(),
    };
    at.does(SandboxesAct::EditText(env));
    at.show(screens, "sandboxes.edit-file");
}

/// What every agent is told, and the person's skills.
fn instructions_and_skills(screens: &Screens) {
    let mut at = boxed(|at| {
        at.in_use();
        at.told();
    });
    at.p.go(PhoneIntent::Open(PhonePage::Sandboxes));
    at.does(SandboxesAct::OpenPersonal);
    at.show(screens, "sandboxes.personal");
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
    let (of, sandbox) = (at.p.phone, at.sandbox.host_id());
    let said = shown::waits_for_memory(&mut at.p.w, of, sandbox.clone());
    at.says(|at| at.said.sandboxes = said);
    at.show(screens, "sandboxes.chat-waits");
    let said = shown::waits_for_a_computer(&mut at.p.w, of, sandbox);
    at.sandbox_is(|at| *at = said);
    at.show(screens, "sandboxes.chat-getting-ready");
    let sandbox = at.sandbox.host_id();
    let said = shown::on_an_offline_computer(of, sandbox);
    at.sandbox_is(|at| *at = said);
    let chat = at.p.app.screen().chats.keys().next().cloned();
    let field = FieldId::Message(chat.expect("a chat is open"));
    at.p.app
        .type_into(&field, "Add a test for carts with a gift card.");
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
    at.p.w.settle();
    let chat = at.p.phone.chat(&agent);
    at.p.go(PhoneIntent::Open(PhonePage::Chat(chat)));
    at.show(screens, "chat.worktree");
}

/// A message waits for a start that is slow, or refused.
fn starting_slowly(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let agent = at.in_chat();
    let sandbox = at.sandbox.host_id();
    let held = (at.p.w).hold_request(&at.p.app, Kind::SendInput, &agent);
    let chat = at.p.phone.chat(&agent);
    let field = FieldId::Message(chat.clone());
    at.p.app.type_into(&field, shown::ASKS);
    let send = at.p.app.screen().chats[&chat].composer.send.clone();
    at.p.press(&send);
    let asked = at.p.app.now();
    for (name, after, change) in shown::STARTS {
        at.sandbox_is(|at| *at = shown::starts(sandbox.clone(), change, asked));
        at.p.w.advance(after);
        at.show(screens, name);
    }
    at.p.w.release(held);
}

/// Its files, a terminal, its changes and a page it serves, opened while it
/// sleeps.
fn its_tools(screens: &Screens) {
    for (name, after, change) in shown::TOOLS {
        let mut at = boxed(Sandboxes::all_well);
        let agent = at.in_chat();
        let (chat, sandbox) = (at.p.phone.chat(&agent), at.sandbox.host_id());
        let asked = at.p.app.now();
        at.sandbox_is(|at| *at = shown::starts(sandbox, change, asked));
        let p = &mut at.p;
        let _held = [Kind::ListFolder, Kind::CreateTerminal, Kind::OpenReview]
            .map(|kind| p.w.hold_request(&p.app, kind, at.sandbox));
        let tool = |tool| PhoneIntent::Open(PhonePage::Tool(chat.clone(), tool));
        match name {
            "sandboxes.tool-files" => p.go(tool(Tool::Folder(String::new()))),
            "sandboxes.tool-changes" => p.go(tool(Tool::Review)),
            "sandboxes.tool-terminal" => {
                let terminals = p.app.screen().chats[&chat].terminals.as_ref();
                let open = terminals.expect("terminals are offered").open.clone();
                p.press(&open);
            }
            _ => {
                let url = "http://localhost:3000/".to_owned();
                p.go(Act::Previews(chat, PreviewsAct::Link { url }));
            }
        }
        p.w.advance(after);
        at.show(screens, name);
    }
}

/// The list says why, of the agents whose sandboxes cannot start.
fn cannot_start(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let (phone, now) = (at.p.phone, at.p.app.now());
    shown::cannot_start(&mut at.p.w, phone, now);
    at.show(screens, "sandboxes.list");
}

/// With work in it that is nowhere else. The question itself is the
/// system's to draw.
fn deleting(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let agent = at.in_chat();
    at.sandbox_is(|_| {});
    at.says(|it| it.holds_work(agent.host.clone()));
    let profile = at.p.profile();
    for act in [FleetAct::Settle(agent.clone()), FleetAct::Delete(agent)] {
        at.p.go(Act::Fleet(profile.clone(), act));
    }
    at.show(screens, "sandboxes.delete");
}

/// A laptop unpaired everywhere because it was lost, and what it had.
fn a_lost_device(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    let laptop = at.p.w.machine("laptop");
    at.p.w.pair(at.p.phone, laptop);
    at.says(Sandboxes::had_everything);
    at.p.phone.secrets(|it| it.in_use(&[laptop.as_opener()]));
    at.p.go(PhoneIntent::Tab(Tab::Devices));
    let profile = at.p.profile();
    let id = ByteKey(laptop.host_id());
    at.p.go(Act::Devices(profile, DevicesAct::Unpair(id)));
    at.show(screens, "sandboxes.lost");
    let list = at.p.app.screen().pages.devices.as_ref();
    let asked = list.and_then(|list| list.unpair.as_ref());
    let unpair = asked.expect("it is asked about").unpair.clone();
    at.p.press(&unpair);
    at.show(screens, "sandboxes.replace");
}

/// A computer that can run sandboxes, paired with the phone, from its row.
fn a_computer(says: wire::SandboxesOnHost) -> (Boxed, Machine) {
    let mut at = boxed(Sandboxes::all_well);
    let atlas = at.p.w.server("atlas");
    at.p.w.pair(at.p.phone, atlas);
    atlas.says_of_sandboxes(Some(says));
    at.p.w.settle();
    at.p.go(PhoneIntent::Open(PhonePage::Sandboxes));
    (at, atlas)
}

fn type_password(at: &mut Boxed, text: &str) {
    let field = FieldId::SandboxKey(at.p.profile());
    at.p.app.type_into(&field, text);
}

/// The person's own computers beside boat, each as it stands.
fn their_computers(screens: &Screens) {
    let mut at = boxed(Sandboxes::all_well);
    shown::computers(&mut at.p.w, at.p.phone);
    at.p.w.settle();
    at.p.go(PhoneIntent::Open(PhonePage::Sandboxes));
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
    at.new_sandbox();
    at.show(screens, "sandboxes.new-computer");
}
