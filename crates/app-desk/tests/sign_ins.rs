//! Signing a device's own programs in from another device: where they are
//! listed, where one was missed, and the one sheet both open.

use app_core::composer::ComposerView;
use app_core::devices::{DeviceTool, DevicesAct};
use app_core::kit::Effect;
use app_core::sandboxes::SandboxSheet;
use app_core::{Act, Button, FieldId, Offer, Page};
use app_desk::{DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, World, shown};
use wire::program_sign_in_card::State;
use wire::{ByteKey, SignIn, SignInState, Snapshot};

const ADA: &str = "ada@example.com";

/// A person at their laptop, and a computer nobody sits at.
struct Desk {
    w: World,
    laptop: Machine,
    atlas: Machine,
    app: TestApp<DeskCore>,
}

fn desk() -> Desk {
    let mut w = World::new(1);
    let (laptop, atlas) = (w.machine("laptop"), w.machine("atlas"));
    w.pair(laptop, atlas);
    w.at_provider("claude", ADA, |account| account.plan = "Max".to_owned());
    shown::tools(atlas, ADA);
    let app = w.attach::<DeskCore>(laptop);
    let mut desk = Desk {
        w,
        laptop,
        atlas,
        app,
    };
    desk.w.settle();
    desk
}

impl Desk {
    fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn choose(&mut self, buttons: &[Button], label: &str) {
        let button = buttons.iter().find(|button| button.label == label);
        let act = button.unwrap_or_else(|| panic!("no {label:?} of {buttons:?}"));
        let act = act.act.clone();
        self.app.press(&act);
        self.w.settle();
    }

    /// The programs on the computer's page.
    fn tools(&mut self) -> Vec<DeviceTool> {
        self.go(DeskIntent::OpenPage(Page::Devices));
        let atlas = ByteKey(self.atlas.host_id());
        let profile = ByteKey(self.laptop.profile());
        self.go(Act::Devices(profile, DevicesAct::Open(atlas.clone())));
        let page = self.app.screen().pages.devices.as_ref();
        let mut rows = page.expect("the devices are open").rows.iter();
        let row = rows.find(|row| row.host == atlas);
        row.expect("the computer is listed").tools.clone()
    }

    fn signs_in(&mut self, program: &str) {
        let tools = self.tools();
        let tool = tools.iter().find(|tool| tool.program == program);
        self.choose(&tool.expect("it is there").buttons.clone(), "Sign In");
    }

    fn sheet(&self) -> Option<SandboxSheet> {
        let around = &self.app.screen().pages.sandboxes_around;
        around.sheet.clone()
    }

    fn composer(&self) -> ComposerView {
        let mut chats = self.app.screen().chats.values();
        chats.next().expect("a chat is open").composer.clone()
    }
}

#[test]
fn a_computers_page_says_how_each_of_its_programs_stands() {
    let mut desk = desk();
    let tools = desk.tools();
    let said: Vec<(&str, &str, Vec<&str>)> = tools
        .iter()
        .map(|tool| {
            let buttons = tool.buttons.iter().map(|it| &*it.label);
            (&*tool.name, &*tool.line, buttons.collect())
        })
        .collect();
    assert_eq!(
        said,
        [
            ("Claude Code", "Signed in · ada@example.com · Max", vec![]),
            (
                "Codex",
                "Not signed in · 0.144 is out",
                vec!["Update", "Sign In"]
            ),
            ("Antigravity", "Not signed in", vec!["Sign In"]),
            ("GitHub", "Not signed in", vec!["Sign In"]),
            (
                "OpenCode",
                "Not signed in. Run there: `opencode auth login`",
                vec!["Copy"]
            ),
        ]
    );
}

#[test]
fn a_computer_without_gh_says_where_to_get_it() {
    let mut desk = desk();
    desk.atlas.says_of_github(wire::GitHubOnHost::default());
    let tools = desk.tools();
    let github = tools.last().expect("it is listed after what is there");
    assert_eq!((&*github.name, &*github.line), ("GitHub", "Not installed"));
    desk.choose(&github.buttons.clone(), "Install…");
    let page = Effect::OpenUrl("https://cli.github.com".to_owned());
    assert!(desk.app.effects().contains(&page));
}

#[test]
fn a_sign_in_goes_on_where_the_link_to_its_computer_goes_and_comes_back() {
    let mut desk = desk();
    desk.signs_in("codex");
    let page = "https://auth.openai.com/codex/device".to_owned();
    let effects = desk.app.effects();
    assert!(
        effects.contains(&Effect::OpenUrl(page.clone())),
        "{effects:?}"
    );
    let sheet = desk.sheet().expect("it shows the code");
    assert_eq!(sheet.title, "Sign In to Codex on atlas");
    assert_eq!(sheet.code.as_deref(), Some("7KQM-49TD"));
    assert_eq!(
        sheet.words,
        [
            "Enter this code on the page that opened. atlas signs in by itself, and the sign-in \
             stays there."
        ]
    );
    desk.choose(&sheet.buttons, "Copy Code and Open Page");
    let effects = desk.app.effects();
    assert_eq!(
        effects,
        [Effect::Copy("7KQM-49TD".into()), Effect::OpenUrl(page)]
    );

    desk.w.cut(desk.laptop, desk.atlas);
    desk.w.settle();
    let kept = desk.sheet().expect("it waits for the computer");
    assert_eq!(kept.code.as_deref(), Some("7KQM-49TD"));
    // It was finished at the page meanwhile.
    desk.atlas.sandboxes(|at| {
        at.sign_ins.remove("codex");
    });
    desk.w.mend(desk.laptop, desk.atlas);
    desk.w.settle();
    assert_eq!(desk.sheet(), None);
}

#[test]
fn a_mac_whose_keychain_is_locked_is_to_be_unlocked() {
    let mut desk = desk();
    desk.atlas.sandboxes(|at| {
        let locked = vec![State::Locked(true)];
        at.sign_ins.insert("codex".to_owned(), locked);
    });
    desk.signs_in("codex");
    let problem = desk.sheet().expect("it says why").problem;
    let problem = problem.expect("it says why");
    assert_eq!(
        problem,
        "Codex can’t save its sign-in while atlas is locked. Unlock it, then try again."
    );
}

#[test]
fn a_chat_whose_agent_is_signed_out_signs_its_computer_in() {
    let mut desk = desk();
    desk.atlas.signs_out_of("claude");
    let agent = desk.atlas.agent("brisk-otter");
    desk.w.settle();
    desk.go(DeskIntent::OpenChat(desk.laptop.chat(&agent)));
    let signed_out = Snapshot {
        sign_in: Some(SignIn {
            state: SignInState::SignedOut as i32,
            ..Default::default()
        }),
        ..Default::default()
    };
    desk.atlas.agent_stands(&agent, &signed_out);
    desk.w.settle();
    let says = desk.composer().sign_in.expect("it says so");
    assert_eq!(says.title, "Claude isn’t signed in on atlas.");
    desk.choose(&says.buttons, "Sign In");
    let sheet = desk.sheet().expect("it is the same sheet");
    assert_eq!(sheet.title, "Sign In to Claude on atlas");
    let code = FieldId::SandboxCode(ByteKey(desk.laptop.profile()));
    desk.app.type_into(&code, "a-code");
    let buttons = desk.sheet().expect("it takes a code").buttons;
    desk.choose(&buttons, "Sign In");
    assert_eq!(desk.sheet(), None);
    assert_eq!(desk.composer().sign_in, None);
    assert_ne!(desk.composer().send, Offer::Hidden);
}
