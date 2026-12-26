//! Agents that run in a sandbox: starting one, the page about them, and
//! what is said when one is not at work.

use app_core::devices::DevicesAct;
use app_core::fleet::FleetAct;
use app_core::new_agent::{NewAgentAct, RunsIn, StartPoint};
use app_core::sandboxes::{ProviderKind, SandboxButton, SandboxesAct};
use app_core::{Act, FieldId, Page};
use app_desk::DeskIntent;
use app_world::{Machine, Sandboxes, World};
use ui_state::AgentKey;
use wire::{ByteKey, SandboxPower, SandboxSize, SandboxStatus, SandboxTrouble};

use crate::desk::{Scene, Screens};
use crate::fleet::{MAC, Window, finishes, repositories, titled};

const SHOP: &str = "github.com/acme/shop";
const SITE: &str = "github.com/acme/website";

/// A Mac whose sandboxes run on boat, and one of them.
struct Boxed {
    window: Window,
    mac: Machine,
    sandbox: Machine,
}

fn size(memory_gb: u32, cpus: u32) -> SandboxSize {
    SandboxSize { cpus, memory_gb }
}

fn signed_in(program: &str, works: bool) -> wire::ProgramSignInStatus {
    wire::ProgramSignInStatus {
        program: program.to_owned(),
        works,
        ..Default::default()
    }
}

fn repository(address: &str, standing: wire::SetUpStanding) -> wire::SandboxRepositoryStatus {
    wire::SandboxRepositoryStatus {
        address: address.to_owned(),
        set_up_standing: standing as i32,
        ..Default::default()
    }
}

/// Boat is connected, every program is signed in, and both repositories are
/// set up.
fn all_well(at: &mut Sandboxes) {
    at.on = true;
    at.said.providers = vec![wire::SandboxProviderStatus {
        provider_id: b"boat".to_vec(),
        kind: wire::SandboxProviderKind::Boat as i32,
        label: "ada@example.com".to_owned(),
        sizes: vec![size(8, 4), size(16, 8), size(32, 16)],
        default_size: Some(size(8, 4)),
        resizes: true,
        ..Default::default()
    }];
    at.said.sign_ins = ["claude", "codex", "github"]
        .map(|program| signed_in(program, true))
        .into();
    let ready = wire::SetUpStanding::Ready;
    at.said.repositories = vec![repository(SHOP, ready), repository(SITE, ready)];
    let pull = |number, title: &str, branch: &str, from_outside| wire::StartPullRequest {
        number,
        title: title.to_owned(),
        branch: branch.to_owned(),
        from_outside,
        comments: 2,
        checks_failing: number == 482,
    };
    let branch = |name: &str, unpushed_commits| wire::StartBranch {
        name: name.to_owned(),
        checked_out: unpushed_commits > 0,
        unpushed_commits,
    };
    let from = wire::ListStartPointsResponse {
        default_branch: "main".to_owned(),
        branches: vec![branch("rails-8-1", 3), branch("checkout-copy", 0)],
        pull_requests: vec![
            pull(482, "Round the cart totals once", "cart-totals", false),
            pull(490, "Add a dark theme", "dark-theme", true),
        ],
        no_pull_requests: None,
    };
    at.start_points.insert(SHOP.to_owned(), from);
}

fn boxed(change: impl FnOnce(&mut Sandboxes)) -> Boxed {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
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

    fn choose(&mut self, buttons: &[SandboxButton], label: &str) {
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
        let shop = (sandbox.repositories.iter()).find(|one| one.name == "shop");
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
        let mut said = SandboxStatus {
            sandbox_id: self.sandbox.host_id(),
            provider_id: b"boat".to_vec(),
            repository: SHOP.to_owned(),
            power: SandboxPower::Awake as i32,
            size: Some(size(8, 4)),
            ..Default::default()
        };
        change(&mut said);
        self.says(|at| at.said.sandboxes = vec![said]);
    }

    fn in_trouble(&mut self, trouble: SandboxTrouble) {
        self.sandbox_is(|at| at.trouble = trouble as i32);
    }
}

pub const SCENES: &[Scene] = &[
    the_page,
    nothing_connected,
    left_over,
    connecting,
    a_server,
    signing_in,
    starting_one,
    the_first,
    in_its_chat,
    deleting,
    a_lost_device,
];

/// Two repositories, one with a file of secrets, sandboxes awake and
/// asleep, and Codex signed out there.
fn the_page(screens: &Screens) {
    let mut at = boxed(all_well);
    let ids = [(SHOP, true), (SHOP, false), (SHOP, false), (SITE, false)];
    at.says(|it| {
        it.said.sign_ins[1].works = false;
        it.said.repositories[0].env_paths = vec![".env".to_owned()];
        it.said.repositories[1].set_up_standing = wire::SetUpStanding::Failed as i32;
        let each = ids.into_iter().zip(0u8..);
        let each = each.map(|((repository, awake), n)| SandboxStatus {
            sandbox_id: vec![n; 32],
            provider_id: b"boat".to_vec(),
            repository: repository.to_owned(),
            power: match awake {
                true => SandboxPower::Awake as i32,
                false => SandboxPower::Asleep as i32,
            },
            size: Some(size(8, 4)),
            ..Default::default()
        });
        it.said.sandboxes = each.collect();
    });
    at.show(screens, "sandboxes.notice");
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.show(screens, "sandboxes.page");
    let page = at.window.app.screen().pages.sandboxes.as_ref();
    let disconnect = page.expect("the page is open").providers[0]
        .disconnect
        .act
        .clone();
    at.window.press(&disconnect);
    at.show(screens, "sandboxes.disconnect");
}

fn nothing_connected(screens: &Screens) {
    let mut at = boxed(|at| at.on = true);
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.show(screens, "sandboxes.none");
}

/// A device nobody has said is theirs, and machines from another setup.
fn left_over(screens: &Screens) {
    let mut at = boxed(all_well);
    let studio = at.window.w.machine("studio");
    at.window.w.pair(at.mac, studio);
    at.says(|it| {
        let machine = |name: &str| wire::UnknownMachine {
            provider_id: b"boat".to_vec(),
            name: name.to_owned(),
        };
        it.said.unknown_machines = vec![machine("amux-1f"), machine("amux-2c")];
        it.said.ask_about_host_ids = vec![studio.host_id()];
    });
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.show(screens, "sandboxes.left-over");
}

/// Boat is connected from the New Agent page, with a key it does not take.
fn connecting(screens: &Screens) {
    let mut at = boxed(|at| {
        all_well(at);
        at.said.providers.clear();
    });
    at.new_sandbox("Round the cart totals once, at the end.");
    at.show(screens, "sandboxes.new-connect");
    at.does(SandboxesAct::Connect(ProviderKind::Boat));
    at.show(screens, "sandboxes.connect");
    let key = FieldId::SandboxKey(at.window.profile());
    at.window.app.type_into(&key, "boat_not_a_key");
    at.show(screens, "sandboxes.connect-typed");
    at.choose_in_sheet("Connect");
    at.show(screens, "sandboxes.connect-refused");
}

/// A server of the person's own: how to come by one, and one that runs none
/// yet.
fn a_server(screens: &Screens) {
    let mut at = boxed(all_well);
    at.window.go(DeskIntent::OpenPage(Page::Sandboxes));
    at.does(SandboxesAct::AskServer);
    at.show(screens, "sandboxes.server-first");
    at.does(SandboxesAct::PutAwaySheet);
    let server = ByteKey(at.mac.host_id());
    let refuses = format!("{MAC} isn’t set up for sandboxes.");
    at.says(|it| it.refuses = Some(refuses));
    at.does(SandboxesAct::ConnectServer(server));
    at.show(screens, "sandboxes.server");
}

fn signing_in(screens: &Screens) {
    let mut at = boxed(|at| {
        all_well(at);
        at.said.sign_ins.remove(1);
        let page = |url: &str, code: &str, wants_answer| wire::ProgramSignInPage {
            url: url.to_owned(),
            code: code.to_owned(),
            wants_answer,
            said: String::new(),
        };
        let claude = page("https://claude.ai/oauth", "", true);
        let github = page("https://github.com/login/device", "4F2A-91C7", false);
        at.sign_ins.insert("claude".to_owned(), vec![claude]);
        at.sign_ins.insert("github".to_owned(), vec![github]);
    });
    at.new_sandbox("Round the cart totals once, at the end.");
    at.show(screens, "sandboxes.new-signed-out");
    at.does(SandboxesAct::SignIn("claude".to_owned()));
    at.show(screens, "sandboxes.sign-in");
    at.does(SandboxesAct::PutAwaySheet);
    at.does(SandboxesAct::SignIn("github".to_owned()));
    at.show(screens, "sandboxes.sign-in-code");
}

fn starting_one(screens: &Screens) {
    let mut at = boxed(all_well);
    at.new_sandbox("Round the cart totals once, at the end.");
    at.show(screens, "sandboxes.new");
    let page = at.window.app.screen().pages.new_agent.as_ref();
    let from = page.and_then(|page| page.start_from.as_ref());
    let turn = from.expect("there is a menu").turn.clone();
    at.window.press(&turn);
    at.show(screens, "sandboxes.new-from");
    at.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(490)));
    at.show(screens, "sandboxes.new-from-outside");
}

/// The first sandbox of a repository, which has files git leaves out.
fn the_first(screens: &Screens) {
    let mut at = boxed(|at| {
        all_well(at);
        at.said.repositories.clear();
        let file = |path: &str, picked| wire::FoundEnvFile {
            path: path.to_owned(),
            picked,
        };
        let found = wire::FindEnvFilesResponse {
            files: vec![file(".env", true), file(".env.production", false)],
            has_script: false,
        };
        at.env.insert(SHOP.to_owned(), found);
    });
    at.new_sandbox("Round the cart totals once, at the end.");
    at.show(screens, "sandboxes.new-first");
}

fn in_its_chat(screens: &Screens) {
    let mut at = boxed(all_well);
    at.in_chat();
    at.in_trouble(SandboxTrouble::OutOfMemory);
    at.show(screens, "sandboxes.chat-memory");
    at.in_trouble(SandboxTrouble::TooManyAwake);
    at.show(screens, "sandboxes.chat-waits");
    at.in_trouble(SandboxTrouble::NeverAnswered);
    at.show(screens, "sandboxes.chat-never-answered");
    at.in_trouble(SandboxTrouble::NeedsPro);
    at.show(screens, "sandboxes.chat-pro");
}

/// With work in it that is nowhere else.
fn deleting(screens: &Screens) {
    let mut at = boxed(all_well);
    let agent = at.in_chat();
    at.sandbox_is(|_| {});
    at.says(|it| {
        let shop = wire::UnpushedWork {
            folder: "/work/shop".to_owned(),
            changed_files: 3,
            stashes: 0,
            branches: vec![wire::UnpushedBranch {
                name: "cart-totals".to_owned(),
                commits: 2,
            }],
        };
        let holds = wire::PreviewDeleteSandboxResponse {
            unpushed: vec![shop],
            unreachable: None,
        };
        it.holds.insert(agent.host.clone(), holds);
    });
    let profile = at.window.profile();
    for act in [FleetAct::Settle(agent.clone()), FleetAct::Delete(agent)] {
        at.window.go(Act::Fleet(profile.clone(), act));
    }
    at.show(screens, "sandboxes.delete");
}

/// A laptop unpaired everywhere because it was lost, and what it had.
fn a_lost_device(screens: &Screens) {
    let mut at = boxed(all_well);
    let laptop = at.window.w.machine("laptop");
    let studio = at.window.w.machine("studio");
    at.window.w.pair(at.mac, laptop);
    at.window.w.pair(at.mac, studio);
    at.says(|it| {
        let boat = b"boat".map(|byte| format!("{byte:02x}")).concat();
        it.to_replace = vec![
            "sign-in/claude".to_owned(),
            "sign-in/github".to_owned(),
            format!("sandbox-provider/{boat}"),
            format!("env/{SHOP}/.env"),
        ];
    });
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
