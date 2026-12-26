//! Sandboxes from a phone: their page, starting one, and going back.

use app_core::Act;
use app_core::kit::Request;
use app_core::new_agent::{NewAgentAct, RunsIn};
use app_core::sandboxes::SandboxesAct;
use app_phone::{PhoneIntent, PhonePage, Tab};
use app_world::Sandboxes;
use app_world::shown::SHOP;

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
        let buttons = page.repositories.iter().flat_map(|it| &it.buttons);
        let buttons: Vec<_> = buttons.map(|it| it.label.as_str()).collect();
        assert_eq!(buttons, ["Set Up Again", "Set Up Again"]);
        p.back();
        assert_eq!(p.stack(), []);
        assert!(p.app.screen().pages.sandboxes.is_none());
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

#[test]
fn a_server_of_ones_own_begins_where_devices_are_added() {
    on_each_phone(|mut p| {
        p = with_sandboxes(p);
        new_sandbox(&mut p);
        for act in [SandboxesAct::AskServer, SandboxesAct::AddDevice] {
            p.go(Act::Sandboxes(p.profile(), act));
        }
        assert_eq!(p.frame().tab, Tab::Devices);
        assert_eq!((p.stack(), p.sheet()), (vec![], None));
        assert!(p.app.screen().pages.sandboxes_around.sheet.is_none());
    });
}
