//! Sandboxes from a phone: their page, starting one, and going back.

use app_core::kit::{HostNews, Request};
use app_core::new_agent::{Need, NewAgentAct, RunsIn};
use app_core::sandboxes::SandboxesAct;
use app_core::{Act, FieldId};
use app_phone::{PhoneConfig, PhoneCore, PhoneIntent, PhonePage};
use app_test::TestApp;
use app_world::shown::SHOP;
use app_world::{Sandboxes, World};
use wire::{ByteKey, SandboxPower, SandboxTrouble};

use crate::support::{Pocket, on_each_phone};

/// The phone's own daemon runs sandboxes, on boat, which an app asks as it
/// starts.
fn with_sandboxes(p: Pocket) -> Pocket {
    p.phone.sandboxes(Sandboxes::in_use);
    p.killed()
}

/// New Agent, a sandbox of the shop chosen.
fn new_sandbox(p: &mut Pocket) {
    p.new_agent();
    for act in [
        NewAgentAct::RunIn(RunsIn::NewSandbox),
        NewAgentAct::Repository(SHOP.to_owned()),
    ] {
        p.go(Act::NewAgent(p.profile(), act));
    }
}

#[test]
fn their_page_is_over_the_agents_and_shares_no_files_of_a_phone() {
    on_each_phone(|mut p| {
        assert!(!p.app.screen().pages.sandboxes_around.offered);
        p = with_sandboxes(p);
        assert!(p.app.screen().pages.sandboxes_around.offered);
        p.go(PhoneIntent::Open(PhonePage::Sandboxes));
        assert_eq!(p.stack(), [PhonePage::Sandboxes]);
        let page = p.app.screen().pages.sandboxes.as_ref().unwrap();
        let buttons = page.repositories.iter().flat_map(|it| &it.menu);
        let buttons: Vec<_> = buttons.map(|it| it.button.label.as_str()).collect();
        assert_eq!(
            buttons,
            [
                "View Setup Script",
                "Build a Clean Copy",
                "Forget This Setup…"
            ]
        );
        p.back();
        assert_eq!(p.stack(), []);
        assert!(p.app.screen().pages.sandboxes.is_none());
    });
}

/// It is a page over theirs, with nothing to copy from a phone, and a text on
/// it is written there.
#[test]
fn what_every_agent_is_told_is_written_on_a_phone_too() {
    on_each_phone(|mut p| {
        p.phone.sandboxes(Sandboxes::told);
        p = with_sandboxes(p);
        p.go(PhoneIntent::Open(PhonePage::Sandboxes));
        let page = |p: &Pocket| p.app.screen().pages.sandboxes.clone().unwrap();
        let edit = page(&p).personal.edit;
        p.app.press(&edit.act);
        assert_eq!(p.stack(), [PhonePage::Sandboxes, PhonePage::OverSandboxes]);
        p.w.settle();
        let personal = page(&p).personal_page.unwrap();
        assert_eq!(personal.import, None);
        p.app.press(&personal.edit.act);
        p.w.settle();
        let text = FieldId::SandboxText(p.profile());
        p.app.write_over(&text, "Be brief.");
        p.go(Act::Sandboxes(p.profile(), SandboxesAct::SaveText));
        let saved = p.phone.of_sandboxes(|at| match at.asked.last() {
            Some(Request::SaveSharedFile(saved)) => saved.contents.clone(),
            other => panic!("it is kept: {other:?}"),
        });
        assert_eq!(saved, b"Be brief.");
        p.back();
        assert_eq!(p.stack(), [PhonePage::Sandboxes]);
        assert_eq!(page(&p).personal_page, None);
    });
}

#[test]
fn back_leaves_the_list_of_what_it_starts_from_before_new_agent() {
    on_each_phone(|mut p| {
        p = with_sandboxes(p);
        new_sandbox(&mut p);
        p.go(Act::NewAgent(p.profile(), NewAgentAct::ChoosingFrom(true)));
        let open = |p: &Pocket| {
            let page = p.app.screen().pages.new_agent.as_ref().unwrap();
            page.start_from.as_ref().unwrap().open
        };
        assert!(open(&p));
        p.back();
        assert!(p.on_new_agent() && !open(&p));
        p.back();
        assert!(!p.on_new_agent());
    });
}

/// With no computer at all: the first screen leads to it, and everything it
/// needs is there to be had from the phone.
#[test]
fn one_is_started_in_the_cloud_with_only_a_phone() {
    for config in [PhoneConfig::iphone(), PhoneConfig::android()] {
        let mut w = World::new(1);
        let phone = w.phone("phone");
        phone.sandboxes(Sandboxes::alone);
        let mut app = w.attach_with::<PhoneCore>(phone, config);
        let profile = ByteKey(phone.profile());
        w.settle();
        app.press_stale(PhoneIntent::UseTheCloud);
        w.settle();
        let page = |app: &TestApp<PhoneCore>| app.screen().pages.new_agent.clone().unwrap();
        let rows = |app: &TestApp<PhoneCore>| {
            let needs = page(app).sandbox.unwrap().needs.unwrap();
            assert_eq!(needs.title.as_deref(), Some("Your first sandbox"));
            let row = |row: &Need| (row.name.clone(), row.line.clone());
            needs.rows.iter().map(row).collect::<Vec<_>>()
        };
        let named = |name: &str, line: &str| (name.to_owned(), line.to_owned());
        assert_eq!(
            rows(&app)[1..],
            [
                named("Claude", "Signed in"),
                named("GitHub", "To list your repositories, clone and push"),
                named("Repository", "After you sign in to GitHub"),
            ]
        );
        // Every agent sandboxes run is there to pick.
        let go = |app: &mut TestApp<PhoneCore>, w: &mut World, act| {
            app.press_stale(PhoneIntent::from(Act::NewAgent(profile.clone(), act)));
            w.settle();
        };
        go(&mut app, &mut w, NewAgentAct::Agent("codex".to_owned()));
        let chosen = page(&app).agents.into_iter().find(|agent| agent.chosen);
        assert_eq!(chosen.map(|agent| agent.name).as_deref(), Some("Codex"));
        go(&mut app, &mut w, NewAgentAct::Agent("claude".to_owned()));

        phone.sandboxes(Sandboxes::signed_in_to_github);
        go(&mut app, &mut w, NewAgentAct::ChoosingRepository(true));
        let choose = page(&app).sandbox.unwrap().choose;
        let named = choose.on_github.iter().map(|one| &*one.name);
        let named: Vec<_> = named.collect();
        assert_eq!(
            named,
            ["acme/shop", "acme/website", "ada/infra", "ada/dotfiles"]
        );
        assert_eq!(choose.on_github[0].detail.as_deref(), Some("Pushed today"));
        let search = FieldId::FindRepository(profile.clone());
        app.type_into(&search, "Lin/Notes");
        w.settle();
        let choose = page(&app).sandbox.unwrap().choose;
        assert_eq!((choose.yours.len(), choose.on_github.len()), (0, 0));
        app.press(&choose.enter);
        w.settle();
        assert_eq!(
            page(&app).sandbox.unwrap().repository.as_deref(),
            Some("notes")
        );
        let start = page(&app).start.clone();
        app.press(&start);
        w.settle();
        let asked = phone.of_sandboxes(|at| match at.asked.last() {
            Some(Request::StartTask(task)) => task.repository.clone(),
            other => panic!("one is started: {other:?}"),
        });
        assert_eq!(asked, "github.com/lin/notes");
    }
}

#[test]
fn one_starts_with_nothing_written_and_its_chat_is_on_top() {
    on_each_phone(|mut p| {
        p = with_sandboxes(p);
        new_sandbox(&mut p);
        p.start();
        let asked = p.phone.of_sandboxes(|at| {
            let mut tasks = at.asked.iter().filter_map(|asked| match asked {
                Request::StartTask(task) => Some(task.repository.clone()),
                _ => None,
            });
            (tasks.next(), tasks.next())
        });
        assert_eq!(asked, (Some(SHOP.to_owned()), None));
        assert!(!p.on_new_agent());
        assert!(matches!(p.stack()[..], [PhonePage::Chat(_)]));
    });
}

/// What the phone goes on for once it is put away: a message that waits for
/// its sandbox, and one that starts an agent again. Suspended before either
/// is taken, it has the words in the box.
#[test]
fn a_phone_goes_on_while_a_message_is_yet_to_be_taken() {
    on_each_phone(|p| {
        let mut p = with_sandboxes(p);
        p.phone.has_its_sandbox(p.studio, SandboxPower::Asleep);
        let agent = p.agent("brisk-otter");
        p.open(&agent);
        let chat = p.chat(&agent);
        let field = FieldId::Message(chat.clone());
        let sends = |p: &mut Pocket, words: &str| {
            p.app.type_into(&field, words);
            let send = p.app.screen().chats[&chat].composer.send.clone();
            p.app.press(&send);
            p.w.settle();
        };
        assert!(!p.app.beside(PhoneCore::sends));
        sends(&mut p, "go on");
        p.host(HostNews::Foreground(false));
        p.w.advance(20_000);
        assert!(p.app.beside(PhoneCore::sends));
        p.host(HostNews::Suspending);
        assert!(!p.app.beside(PhoneCore::sends) && p.app.saved());
        assert_eq!(p.app.written(&field).text, "go on");

        p.host(HostNews::Foreground(true));
        let send = p.app.screen().chats[&chat].composer.send.clone();
        p.app.press(&send);
        p.w.settle();
        p.host(HostNews::Foreground(false));
        assert!(p.app.beside(PhoneCore::sends));
        p.phone.has_its_sandbox(p.studio, SandboxPower::Awake);
        p.w.settle();
        assert!(!p.app.beside(PhoneCore::sends));
        assert_eq!(p.studio.prompts_of(&agent), ["go on"]);
    });
}

#[test]
fn a_sandbox_that_is_gone_is_begun_again_from_its_chat() {
    on_each_phone(|p| {
        let mut p = with_sandboxes(p);
        p.phone.has_its_sandbox(p.studio, SandboxPower::Gone);
        p.phone
            .sandboxes(|at| at.said.sandboxes[0].trouble = SandboxTrouble::Gone as i32);
        let agent = p.agent("brisk-otter");
        p.open(&agent);
        let says = p.app.screen().chats[&p.chat(&agent)].sandbox.clone();
        let says = says.expect("it says that it is gone");
        p.app.press(&says.buttons[0].act);
        p.w.settle();
        assert!(p.on_new_agent());
        let page = p.app.screen().pages.new_agent.as_ref().unwrap();
        assert_eq!(page.place, RunsIn::NewSandbox);
    });
}
