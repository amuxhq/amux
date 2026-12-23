//! Pages an agent's device serves, and `.html` files it wrote, opened beside
//! the chat. The tests stand in for the web view: they report what it did,
//! and the proxy on this device, which the world does not carry.

use std::path::PathBuf;

use app_core::feed::FeedAct;
use app_core::files::{FilesAct, FilesOf};
use app_core::fleet::FleetAct;
use app_core::kit::{self, Edit, Effect, HostNews, Input, KeysTarget, PageFile, ProxySaid, Words};
use app_core::previews::{
    NotLoaded, PageKind, PageProblem, PageTo, PageView, PreviewsAct, PreviewsView, page_may_go,
};
use app_core::terminals::{TerminalLink, TerminalLinkKind, TerminalsAct};
use app_core::{Act, FieldId, FilesProblem};
use app_desk::{DeskIntent, Shows, ToolsAct};
use app_world::{Experiment, Machine, World};
use ui_format::FileLink;
use wire::{ErrorCode, ErrorReason};

use crate::support::Desk;

const PORT: u16 = 49152;

/// An agent on `studio`, whose folder is a workspace there while the
/// device runs workspaces.
fn agent_in_a_workspace(studio: Machine) -> ui_state::AgentKey {
    studio.agent("fix-login")
}

fn browsing(running: &[&'static Experiment], far: bool) -> Desk {
    let mut w = World::new(1);
    let studio = w.machine_running("studio", running);
    let here = match far {
        true => {
            let laptop = w.machine("laptop");
            w.pair(studio, laptop);
            laptop
        }
        false => studio,
    };
    let agent = agent_in_a_workspace(studio);
    let mut desk = Desk::open_at(w, studio, here, agent);
    desk.app.effects();
    desk
}

/// A chat open on another device than its agent's, whose pages it can
/// preview.
fn far_away() -> Desk {
    browsing(&[], true)
}

/// The same, on the agent's own device.
fn at_the_desk() -> Desk {
    browsing(&[], false)
}

impl Desk {
    fn previews(&self) -> &PreviewsView {
        self.pane().previews.as_ref().expect("previews are shown")
    }

    /// The page whose tab is in front.
    fn page(&self) -> &PageView {
        let front = self.front_page().expect("a page is in front");
        let pages = &self.previews().pages;
        pages
            .iter()
            .find(|page| page.id == front)
            .expect("it is there")
    }

    fn front_page(&self) -> Option<u64> {
        let tools = self.app.screen().frame.tools.as_ref()?;
        let front = tools.tabs.iter().find(|tab| tab.front)?;
        match front.shows {
            Shows::Page(page) => Some(page),
            _ => None,
        }
    }

    fn page_tabs(&self) -> usize {
        let tools = self.app.screen().frame.tools.as_ref();
        let tabs = tools.into_iter().flat_map(|tools| &tools.tabs);
        tabs.filter(|tab| matches!(tab.shows, Shows::Page(_)))
            .count()
    }

    /// Presses a link in the chat.
    fn follow(&mut self, url: &str) {
        let link = FeedAct::Link(url.to_owned());
        self.app.press_stale(Act::Feed(self.chat.clone(), link));
        self.w.settle();
    }

    /// Writes this over all that is in the page's address field.
    fn write_address(&mut self, words: &str) {
        let (page, given) = (self.page().id, &self.page().typed);
        let edit = Edit {
            rev: given.rev,
            start: 0,
            end: given.words.text.encode_utf16().count() as u32,
            words: Words::plain(words.to_owned()),
        };
        self.web(PreviewsAct::Type { page, edit });
    }

    /// What the person did to the page in front, or its web view did.
    fn web(&mut self, act: PreviewsAct) {
        self.app.press_stale(Act::Previews(self.chat.clone(), act));
        self.w.settle();
    }

    fn proxy_says(&mut self, proxy: u64, said: ProxySaid) {
        self.app.step(Input::Proxy { proxy, said });
        self.w.settle();
    }

    /// The proxy opened last, now listening.
    fn listening(&mut self) -> u64 {
        let effects = self.app.effects();
        let opened = effects.iter().rev().find_map(|effect| match effect {
            Effect::OpenProxy { proxy, .. } => Some(*proxy),
            _ => None,
        });
        let proxy = opened.expect("a proxy was opened");
        self.proxy_says(proxy, ProxySaid::Listening(PORT));
        proxy
    }

    /// Where the page in front is to go.
    fn goes(&self) -> Option<PageTo> {
        self.page().go.as_ref().map(|go| go.to.clone())
    }

    fn going_to(&self) -> String {
        match self.goes() {
            Some(PageTo::Address(url)) => url,
            other => panic!("it goes to an address: {other:?}"),
        }
    }

    fn number(&self) -> u64 {
        self.page().go.as_ref().map_or(0, |go| go.number)
    }

    /// The web view loads where the page in front goes, and ends at `url`.
    fn loads(&mut self, url: &str) {
        let page = self.page().id;
        self.web(PreviewsAct::Started { page });
        let url = url.to_owned();
        self.web(PreviewsAct::At { page, url });
        self.web(PreviewsAct::Loaded { page });
    }

    fn fails(&mut self, url: &str) {
        let page = self.page().id;
        self.web(PreviewsAct::Started { page });
        self.web(PreviewsAct::NotLoaded {
            page,
            url: Some(url.to_owned()),
            why: NotLoaded::Failed("Could not connect to the server.".to_owned()),
        });
    }

    /// The workspace's name under `.localhost`, as the page in front uses
    /// it.
    fn name(&self) -> String {
        let url = self.going_to();
        let host = url.split("://").nth(1).unwrap().split([':', '/']).next();
        host.unwrap().to_owned()
    }

    fn opened(&mut self) -> Vec<String> {
        let effects = self.app.effects().into_iter();
        let urls = effects.filter_map(|effect| match effect {
            Effect::OpenUrl(url) => Some(url),
            _ => None,
        });
        urls.collect()
    }

    fn closed_proxies(&mut self) -> Vec<u64> {
        let effects = self.app.effects().into_iter();
        let closed = effects.filter_map(|effect| match effect {
            Effect::CloseProxy { proxy } => Some(proxy),
            _ => None,
        });
        closed.collect()
    }

    fn close_page_tab(&mut self) {
        let tools = self.app.screen().frame.tools.as_ref().unwrap();
        let front = tools.tabs.iter().find(|tab| tab.front).unwrap().id;
        let close = DeskIntent::Tools(self.chat.clone(), ToolsAct::Close(front));
        self.app.press_stale(close);
        self.w.settle();
    }

    /// A page of the workspace that has loaded `path`.
    fn on_a_page(&mut self, path: &str) -> String {
        self.follow(&format!("http://localhost:5173{path}"));
        self.listening();
        let url = self.going_to();
        self.loads(&url);
        url
    }

    /// The agent's folder on its device.
    fn folder(&self) -> PathBuf {
        let rows = self.studio.store(|store| store.agents().unwrap());
        PathBuf::from(&rows[0].folder)
    }

    /// Opens an `.html` file of the agent's folder as a page.
    fn open_page_file(&mut self, name: &str, html: &str) -> String {
        let path = self.folder().join(name);
        std::fs::write(&path, html).unwrap();
        let link = FileLink::whole(name);
        let open = FilesAct::Open { link, aside: false };
        self.app
            .press_stale(Act::Files(FilesOf::Agent(self.chat.clone()), open));
        self.w.settle();
        let Some(PageTo::File(path)) = self.goes() else {
            panic!("it opens as a page: {:?}", self.goes());
        };
        path
    }
}

fn refused(code: ErrorCode, reason: Option<ErrorReason>) -> Option<wire::Error> {
    Some(match reason {
        Some(reason) => wire::Error::because(reason, "said"),
        None => wire::Error::new(code, "said"),
    })
}

// --- where a link opens ------------------------------------------------------

#[test]
fn a_localhost_link_opens_on_the_agents_device_in_a_tab_in_front() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/app");
    let effects = desk.app.effects();
    let studio = desk.studio.host_id();
    let [Effect::OpenProxy { proxy, host, .. }] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(*host, studio);
    assert!(desk.front_page().is_some());
    assert_eq!(
        desk.page().go,
        None,
        "nowhere to go until its proxy listens"
    );
    desk.proxy_says(*proxy, ProxySaid::Listening(PORT));
    let url = desk.going_to();
    assert!(url.ends_with(".localhost:5173/app"), "{url}");
    assert!(matches!(
        desk.page().kind,
        PageKind::Preview {
            port: Some(PORT),
            ..
        }
    ));
    assert_eq!(desk.page().address, "localhost:5173/app");
    let tools = desk.app.screen().frame.tools.as_ref();
    let front = tools.and_then(|tools| tools.tabs.iter().find(|tab| tab.front));
    assert_eq!(front.expect("its tab").name, "5173/app");
}

#[test]
fn every_name_a_device_reads_as_itself_means_the_agents_device() {
    let mut desk = far_away();
    for url in [
        "http://127.0.0.1:3000/",
        "http://[::1]:3000/",
        "http://0.0.0.0:3000/",
        "http://api.localhost:3000/",
    ] {
        desk.follow(url);
    }
    assert_eq!(desk.page_tabs(), 4);
    let effects = desk.app.effects();
    let proxies = effects
        .iter()
        .filter(|effect| matches!(effect, Effect::OpenProxy { .. }));
    assert_eq!(proxies.count(), 1, "one proxy for the workspace");
    assert_eq!(desk.opened(), [""; 0]);
}

#[test]
fn any_other_web_or_mail_link_opens_in_the_systems_browser() {
    let mut desk = far_away();
    desk.follow("https://example.com/");
    desk.follow("mailto:ada@example.com");
    desk.follow("file:///etc/passwd");
    assert_eq!(
        desk.opened(),
        ["https://example.com/", "mailto:ada@example.com"]
    );
    assert_eq!(desk.page_tabs(), 0);
}

#[test]
fn an_address_a_shell_printed_opens_as_the_same_link_in_the_chat_does() {
    let mut desk = browsing(&[], true);
    let chat = desk.chat.clone();
    desk.app
        .press_stale(Act::Terminals(chat.clone(), TerminalsAct::Open));
    desk.w.settle();
    let terminals = desk.pane().terminals.as_ref().unwrap();
    let view = terminals.screen.as_ref().unwrap().view;
    let link = TerminalLink {
        column: 0,
        cells: 22,
        target: "http://localhost:8000/".to_owned(),
        kind: TerminalLinkKind::Url,
        line: None,
    };
    desk.app
        .press_stale(Act::Terminals(chat, TerminalsAct::OpenLink { view, link }));
    desk.w.settle();
    desk.listening();
    assert!(desk.going_to().ends_with(".localhost:8000/"));
}

#[test]
fn the_same_link_twice_opens_two_tabs() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    desk.follow("http://localhost:5173/");
    assert_eq!(desk.page_tabs(), 2);
}

#[test]
fn open_as_preview_opens_the_link_as_written_and_sends_its_host_to_the_device() {
    let mut desk = far_away();
    let url = "http://myapp.test:3000/".to_owned();
    desk.web(PreviewsAct::AsPreview { url: url.clone() });
    desk.listening();
    assert_eq!(desk.going_to(), url);
    let PageKind::Preview { names, .. } = &desk.page().kind else {
        panic!("{:?}", desk.page().kind);
    };
    assert_eq!(names, &["myapp.test"]);
}

#[test]
fn pages_are_offered_for_an_agent_with_a_folder() {
    let mut desk = far_away();
    assert_eq!(desk.previews().device.as_deref(), Some("studio"));
    desk.app
        .press_stale(DeskIntent::Tools(desk.chat.clone(), ToolsAct::NewTab));
    desk.w.settle();
    let tools = desk.app.screen().frame.tools.as_ref().unwrap();
    assert!(matches!(tools.previews, kit::Offer::Ready(_)));
}

#[test]
fn a_providers_own_subagent_opens_pages_in_its_parents_workspace() {
    let mut desk = far_away();
    let row = desk.studio.row_of(&desk.agent);
    let expected = wire::workspace_id(&row.host_id, &row.folder).to_string();
    let inside = desk.studio.starts_inside(&desk.agent, "look-around");
    let chat = desk.here.chat(&inside);
    desk.open(&chat);
    desk.chat = chat;
    desk.follow("http://localhost:5173/");
    let PageKind::Preview { workspace_id, .. } = &desk.page().kind else {
        panic!("{:?}", desk.page().kind);
    };
    assert_eq!(*workspace_id, expected);
}

#[test]
fn a_blank_tab_has_the_keys_in_its_address_field() {
    let mut desk = far_away();
    desk.app
        .press_stale(DeskIntent::Tools(desk.chat.clone(), ToolsAct::NewTab));
    desk.w.settle();
    let browser = desk
        .app
        .screen()
        .frame
        .tools
        .as_ref()
        .unwrap()
        .previews
        .clone();
    desk.app.press(&browser);
    desk.w.settle();
    let page = desk.front_page().unwrap();
    assert_eq!(desk.page().go, None);
    assert_eq!(desk.page().address, "");
    assert_eq!(
        desk.app.keys(),
        Some(KeysTarget::Address(desk.chat.clone(), page))
    );
}

// --- the address field -------------------------------------------------------

#[test]
fn a_typed_port_or_device_name_opens_here_and_anywhere_else_in_the_browser() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let name = desk.name();
    let page = desk.page().id;
    desk.web(PreviewsAct::Go {
        page,
        typed: "8080".to_owned(),
    });
    assert_eq!(desk.going_to(), format!("http://{name}:8080/"));
    desk.web(PreviewsAct::Go {
        page,
        typed: "localhost:3000/admin".to_owned(),
    });
    assert_eq!(desk.going_to(), format!("http://{name}:3000/admin"));
    desk.app.effects();
    desk.web(PreviewsAct::Go {
        page,
        typed: "example.com".to_owned(),
    });
    let opened = desk.opened();
    assert!(
        opened.len() == 1 && opened[0].contains("example.com"),
        "{opened:?}"
    );
    assert_eq!(desk.page_tabs(), 1);
}

#[test]
fn what_is_typed_stays_while_it_is_and_the_address_comes_back_after() {
    let mut desk = far_away();
    let url = desk.on_a_page("/");
    let page = desk.page().id;
    let field = KeysTarget::Address(desk.chat.clone(), page);
    let shows = |desk: &Desk| desk.page().typed.words.text.clone();
    assert_eq!(shows(&desk), "localhost:5173");

    // The page goes on by itself meanwhile.
    desk.app.click_into(Some(field.clone()));
    desk.write_address("80");
    desk.loads(&format!("{url}orders"));
    assert_eq!(desk.page().address, "localhost:5173/orders");
    assert_eq!(shows(&desk), "80");

    // Left without Return, it says where the page is.
    let message = KeysTarget::Field(FieldId::Message(desk.chat.clone()));
    desk.app.click_into(Some(message));
    assert_eq!(shows(&desk), "localhost:5173/orders");

    // With it the page goes there, and has what is typed next.
    desk.app.click_into(Some(field));
    desk.write_address("8080");
    let visit = desk.page().visit.clone();
    desk.app.press(&visit);
    let name = desk.name();
    assert_eq!(desk.going_to(), format!("http://{name}:8080/"));
    assert_eq!(shows(&desk), desk.page().address);
    let keys = KeysTarget::Page(desk.chat.clone(), page);
    assert_eq!(desk.app.keys(), Some(keys));
}

#[test]
fn what_is_no_address_opens_nowhere_and_is_said_until_something_else_is_typed() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let page = desk.page().id;
    let went = desk.page().go.clone();
    let field = KeysTarget::Address(desk.chat.clone(), page);
    desk.app.click_into(Some(field.clone()));
    desk.app.effects();
    desk.write_address("99999/pop");
    let visit = desk.page().visit.clone();
    desk.app.press(&visit);
    assert_eq!(desk.page().mistyped.as_deref(), Some("99999/pop"));
    assert_eq!(desk.page().typed.words.text, "99999/pop", "to be put right");
    assert_eq!(desk.app.keys(), Some(field));
    assert_eq!(desk.page().go, went);
    assert_eq!(desk.opened(), Vec::<String>::new());

    desk.write_address("9201/pop");
    assert_eq!(desk.page().mistyped, None);
    let visit = desk.page().visit.clone();
    desk.app.press(&visit);
    let name = desk.name();
    assert_eq!(desk.going_to(), format!("http://{name}:9201/pop"));
}

#[test]
fn the_address_reads_as_localhost_and_copy_gives_the_real_one() {
    let mut desk = far_away();
    let url = desk.on_a_page("/login?next=1");
    assert_eq!(desk.page().address, "localhost:5173/login?next=1");
    let copy = desk.page().copy_address.clone();
    desk.app.effects();
    desk.app.press(&copy);
    assert_eq!(desk.app.effects(), [Effect::Copy(url)]);
}

// --- what the page does by itself --------------------------------------------

#[test]
fn a_link_in_the_page_to_literal_localhost_goes_to_the_agents_device_in_the_page() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let name = desk.name();
    let url = "http://localhost:3000/api/login";
    assert!(!page_may_go(url));
    let page = desk.page().id;
    desk.web(PreviewsAct::Went {
        page,
        url: url.to_owned(),
        post: false,
    });
    assert_eq!(desk.going_to(), format!("http://{name}:3000/api/login"));
    assert_eq!(desk.page_tabs(), 1);
}

#[test]
fn a_link_in_the_page_to_another_site_stays_in_the_page() {
    for url in [
        "https://example.com/",
        "http://site-7c2e.localhost:5173/next",
        "about:blank",
        "data:text/html,hello",
    ] {
        assert!(page_may_go(url), "{url}");
    }
}

#[test]
fn a_page_can_open_no_other_app_but_mail() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let page = desk.page().id;
    desk.app.effects();
    for url in ["tel:123", "slack://open", "mailto:ada@example.com"] {
        assert!(!page_may_go(url), "{url}");
        let url = url.to_owned();
        desk.web(PreviewsAct::Went {
            page,
            url,
            post: false,
        });
    }
    assert_eq!(desk.opened(), ["mailto:ada@example.com"]);
}

#[test]
fn a_page_calling_localhost_itself_is_told_once_a_load_unless_the_agent_is_here() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let page = desk.page().id;
    for address in ["localhost:8000", "127.0.0.1:9000"] {
        let address = address.to_owned();
        desk.web(PreviewsAct::Called { page, address });
    }
    assert_eq!(desk.page().notice.as_deref(), Some("localhost:8000"));
    desk.web(PreviewsAct::Started { page });
    assert_eq!(desk.page().notice, None, "a new load");

    let mut desk = at_the_desk();
    desk.on_a_page("/");
    let page = desk.page().id;
    let address = "localhost:8000".to_owned();
    desk.web(PreviewsAct::Called { page, address });
    assert_eq!(desk.page().notice, None);
    assert!(desk.page().here);
}

#[test]
fn a_form_sent_to_literal_localhost_is_stopped_and_said_not_to_have_gone() {
    let mut desk = far_away();
    let at = desk.on_a_page("/");
    let page = desk.page().id;
    let number = desk.number();
    desk.web(PreviewsAct::Went {
        page,
        url: "http://localhost:8000/login".to_owned(),
        post: true,
    });
    assert_eq!(desk.page().notice.as_deref(), Some("localhost:8000"));
    assert_eq!((desk.number(), desk.going_to()), (number, at));
}

// --- failures ----------------------------------------------------------------

#[test]
fn a_page_with_nothing_running_on_its_port_says_so() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    let proxy = desk.listening();
    let (url, name) = (desk.going_to(), desk.name());
    let refused = refused(ErrorCode::FailedPrecondition, None);
    let host = name.clone();
    desk.proxy_says(
        proxy,
        ProxySaid::Failed {
            host,
            port: 5173,
            refused,
        },
    );
    desk.fails(&url);
    assert_eq!(
        desk.page().failure,
        Some(PageProblem::NothingListening { port: 5173 })
    );
    assert_eq!(desk.page().address, "localhost:5173");
}

#[test]
fn a_lapsed_plan_and_another_devices_address_are_each_said() {
    for (code, reason, problem) in [
        (
            ErrorCode::PermissionDenied,
            Some(ErrorReason::PaymentRequired),
            PageProblem::PlanLapsed,
        ),
        (
            ErrorCode::PermissionDenied,
            None,
            PageProblem::NotTheDevice {
                address: "NAME:5173".to_owned(),
            },
        ),
    ] {
        let mut desk = far_away();
        desk.follow("http://localhost:5173/");
        let proxy = desk.listening();
        let (url, name) = (desk.going_to(), desk.name());
        let refused = refused(code, reason);
        let host = name.clone();
        desk.proxy_says(
            proxy,
            ProxySaid::Failed {
                host,
                port: 5173,
                refused,
            },
        );
        desk.fails(&url);
        let problem = match problem {
            PageProblem::NotTheDevice { .. } => PageProblem::NotTheDevice {
                address: format!("{name}:5173"),
            },
            problem => problem,
        };
        assert_eq!(desk.page().failure, Some(problem));
    }
}

#[test]
fn something_else_the_page_asked_for_failing_is_not_blamed_on_the_page() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    let proxy = desk.listening();
    let url = desk.going_to();
    let refused = refused(ErrorCode::FailedPrecondition, None);
    desk.proxy_says(
        proxy,
        ProxySaid::Failed {
            host: "api.localhost".to_owned(),
            port: 9000,
            refused,
        },
    );
    desk.fails(&url);
    assert_eq!(
        desk.page().failure,
        Some(PageProblem::NotLoaded {
            said: "Could not connect to the server.".to_owned()
        })
    );
}

#[test]
fn a_page_whose_device_is_away_keeps_saying_so_and_loads_by_itself_once_it_is_back() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    let proxy = desk.listening();
    let (url, name) = (desk.going_to(), desk.name());
    let failed = ProxySaid::Failed {
        host: name,
        port: 5173,
        refused: None,
    };
    desk.proxy_says(proxy, failed.clone());
    desk.fails(&url);
    assert_eq!(desk.page().failure, Some(PageProblem::Unreachable));
    let number = desk.number();
    desk.w.advance(500);
    assert_eq!((desk.number(), desk.going_to()), (number + 1, url.clone()));
    let page = desk.page().id;
    desk.web(PreviewsAct::Started { page });
    assert_eq!(
        desk.page().failure,
        Some(PageProblem::Unreachable),
        "kept up"
    );
    desk.fails(&url);
    desk.w.advance(500);
    assert_eq!(desk.number(), number + 1, "it waits longer each time");
    desk.w.advance(500);
    assert_eq!(desk.number(), number + 2);
    desk.proxy_says(proxy, ProxySaid::Opened);
    desk.loads(&url);
    assert_eq!(desk.page().failure, None);
}

#[test]
fn a_page_left_while_it_waits_for_its_device_stops_trying() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    let proxy = desk.listening();
    let (url, name) = (desk.going_to(), desk.name());
    let failed = ProxySaid::Failed {
        host: name,
        port: 5173,
        refused: None,
    };
    desk.proxy_says(proxy, failed);
    desk.fails(&url);
    desk.close_page_tab();
    assert_eq!(desk.closed_proxies(), [proxy]);
    desk.w.advance(10_000);
    assert_eq!(desk.app.wakes_at(), None);
    assert_eq!(desk.pane().previews.as_ref().unwrap().pages, []);
}

#[test]
fn reload_tries_the_address_that_failed_not_the_page_before_it() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let name = desk.name();
    let page = desk.page().id;
    desk.web(PreviewsAct::Reload { page });
    assert_eq!(desk.goes(), Some(PageTo::Again), "a page that loaded");
    let next = format!("http://{name}:5173/next");
    desk.fails(&next);
    assert_eq!(desk.page().address, "localhost:5173/next");
    desk.web(PreviewsAct::Reload { page });
    assert_eq!(desk.going_to(), next);
}

#[test]
fn a_load_given_up_or_replaced_is_no_failure() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let page = desk.page().id;
    desk.web(PreviewsAct::Started { page });
    desk.web(PreviewsAct::NotLoaded {
        page,
        url: None,
        why: NotLoaded::GivenUp,
    });
    assert_eq!(desk.page().failure, None);
}

#[test]
fn a_page_whose_process_stops_loads_again_once_then_leaves_reload_to_the_person() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let page = desk.page().id;
    let number = desk.number();
    desk.web(PreviewsAct::Stopped { page });
    assert_eq!(
        (desk.number(), desk.goes()),
        (number + 1, Some(PageTo::Again))
    );
    desk.w.advance(5_000);
    desk.web(PreviewsAct::Stopped { page });
    assert_eq!(desk.page().failure, Some(PageProblem::Stopped));
    assert_eq!(desk.number(), number + 1);
    desk.w.advance(10_000);
    desk.web(PreviewsAct::Stopped { page });
    assert_eq!(desk.number(), number + 2, "not just now");
}

// --- the app put away --------------------------------------------------------

#[test]
fn connections_cut_while_the_app_was_away_load_the_page_again_and_say_why() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    let proxy = desk.listening();
    let url = desk.going_to();
    desk.loads(&url);
    let number = desk.number();
    desk.proxy_says(proxy, ProxySaid::Cut);
    assert_eq!(
        (desk.number(), desk.goes()),
        (number + 1, Some(PageTo::Again))
    );
    assert!(desk.page().reloaded);
    let dismiss = desk.page().dismiss.clone();
    desk.press(&dismiss);
    assert!(!desk.page().reloaded);
}

#[test]
fn cut_reload_that_hits_reconnecting_link_retries_and_keeps_reloaded_banner() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    let proxy = desk.listening();
    let url = desk.going_to();
    desk.loads(&url);
    desk.proxy_says(proxy, ProxySaid::Cut);
    assert!(desk.page().reloaded);

    let host = url
        .strip_prefix("http://")
        .unwrap()
        .split(':')
        .next()
        .unwrap()
        .to_owned();
    let page = desk.page().id;
    desk.web(PreviewsAct::Started { page });
    desk.proxy_says(
        proxy,
        ProxySaid::Failed {
            host,
            port: 5173,
            refused: None,
        },
    );
    desk.web(PreviewsAct::NotLoaded {
        page,
        url: Some(url.clone()),
        why: NotLoaded::Failed("net::ERR_SOCKS_CONNECTION_FAILED".into()),
    });
    assert_eq!(desk.page().failure, Some(PageProblem::Unreachable));
    assert!(desk.page().reloaded);

    let before_retry = desk.number();
    desk.w.advance(500);
    assert_eq!(desk.number(), before_retry + 1);
    assert!(desk.page().reloaded);
    desk.loads(&url);
    assert_eq!(desk.page().failure, None);
    assert!(desk.page().reloaded);
}

#[test]
fn away_with_no_connection_cut_leaves_the_page_exactly_as_it_was() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let before = desk.page().clone();
    desk.app.host(HostNews::Foreground(false));
    desk.w.advance(60_000);
    desk.app.host(HostNews::Foreground(true));
    desk.w.settle();
    assert_eq!(*desk.page(), before);
}

// --- tabs and proxies --------------------------------------------------------

#[test]
fn the_last_page_of_a_workspace_closes_its_proxy() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    let proxy = desk.listening();
    desk.follow("http://localhost:3000/");
    desk.close_page_tab();
    assert_eq!(desk.closed_proxies(), [0; 0], "another page uses it");
    desk.close_page_tab();
    assert_eq!(desk.closed_proxies(), [proxy]);
}

#[test]
fn a_workspaces_last_page_closes_its_proxy_while_another_workspace_has_pages() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    let first = desk.listening();
    desk.studio.write("plans/index.html", "<p>Plans</p>\n");
    let other = desk.studio.agent_in("other", "~/plans");
    desk.chat = desk.here.chat(&other);
    desk.open(&desk.chat.clone());
    desk.follow("http://localhost:5173/");
    let second = desk.listening();
    assert_ne!(first, second, "each workspace has its own");
    desk.close_page_tab();
    assert_eq!(desk.closed_proxies(), [second]);
}

#[test]
fn a_page_closed_while_its_proxy_opens_closes_the_proxy_again() {
    let mut desk = far_away();
    desk.follow("http://localhost:5173/");
    desk.close_page_tab();
    let effects = desk.app.effects();
    assert!(matches!(
        effects[..],
        [
            Effect::OpenProxy { proxy: 1, .. },
            Effect::CloseProxy { proxy: 1 }
        ]
    ));
    desk.proxy_says(1, ProxySaid::Listening(PORT));
    assert_eq!(desk.app.effects(), []);
}

#[test]
fn pages_behind_other_tabs_and_chats_stay_as_they_were() {
    let mut desk = far_away();
    let first = desk.on_a_page("/cart");
    let page = desk.page().id;
    desk.follow("http://localhost:5173/other");
    let other = desk.studio.agent("other");
    let chat = desk.chat.clone();
    desk.open(&desk.here.chat(&other));
    desk.open(&chat);
    let show = DeskIntent::Tools(chat, ToolsAct::Open(Shows::Page(page)));
    desk.app.press_stale(show);
    desk.w.settle();
    assert_eq!(desk.page().address, "localhost:5173/cart");
    assert_eq!(
        desk.going_to(),
        first,
        "a web view made afresh comes back here"
    );
}

#[test]
fn settling_the_agent_closes_its_pages_once_it_is_off_the_screen() {
    let mut desk = far_away();
    desk.on_a_page("/");
    let agent = desk.agent.clone();
    let profile = wire::ByteKey(desk.chat.profile.clone());
    desk.app
        .press_stale(Act::Fleet(profile, FleetAct::Settle(agent)));
    desk.w.settle();
    assert_eq!(desk.page_tabs(), 1, "still on screen");
    desk.leave();
    assert_eq!(desk.closed_proxies(), [1]);
}

#[test]
fn web_data_is_kept_for_the_workspaces_the_fleet_has_settled_ones_too() {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    let agent = agent_in_a_workspace(studio);
    let mut desk = Desk::open_at(w, studio, laptop, agent.clone());
    let kept = |desk: &mut Desk| {
        let effects = desk.app.effects().into_iter();
        let kept = effects.filter_map(|effect| match effect {
            Effect::KeepPreviewData { workspaces, .. } => Some(workspaces),
            _ => None,
        });
        kept.collect::<Vec<_>>()
    };
    let row = studio.row_of(&agent);
    let expected = wire::workspace_id(&row.host_id, &row.folder).to_string();
    assert_eq!(kept(&mut desk), [vec![expected]]);
    let profile = wire::ByteKey(laptop.profile());
    desk.app
        .press_stale(Act::Fleet(profile, FleetAct::Settle(agent.clone())));
    desk.w.settle();
    assert_eq!(
        kept(&mut desk),
        Vec::<Vec<String>>::new(),
        "a settled agent still counts"
    );
    studio.delete(&agent);
    desk.w.settle();
    assert_eq!(kept(&mut desk), [Vec::<String>::new()]);
}

// --- `.html` files -----------------------------------------------------------

#[test]
fn an_html_file_opens_as_a_page_whose_files_are_read_beside_it() {
    let mut desk = far_away();
    let path = desk.open_page_file("report.html", "<link href=style.css>");
    std::fs::write(desk.folder().join("style.css"), "p {}").unwrap();
    assert_eq!(desk.page().address, "report.html");
    assert!(matches!(desk.page().kind, PageKind::File { .. }));
    let page = desk.page().id;
    let css = path.replace("report.html", "style.css");
    desk.web(PreviewsAct::Read {
        page,
        request: 7,
        path: css,
    });
    let effects = desk.app.effects();
    assert_eq!(
        effects,
        [Effect::PageFile {
            request: 7,
            answer: PageFile::Read {
                mime: "text/css; charset=utf-8".to_owned(),
                bytes: b"p {}".to_vec(),
            },
        }]
    );
}

#[test]
fn a_file_an_html_page_asks_for_that_cannot_be_read_says_why() {
    let mut desk = far_away();
    let path = desk.open_page_file("report.html", "<img src=gone.png>");
    let page = desk.page().id;
    let gone = path.replace("report.html", "gone.png");
    desk.web(PreviewsAct::Read {
        page,
        request: 8,
        path: gone,
    });
    let effects = desk.app.effects();
    assert_eq!(
        effects,
        [Effect::PageFile {
            request: 8,
            answer: PageFile::Not(FilesProblem::Gone),
        }]
    );
}

#[test]
fn an_address_typed_into_an_html_page_opens_the_agents_preview_and_a_port_never_this_device() {
    let mut desk = far_away();
    desk.open_page_file("report.html", "<p>hi</p>");
    let page = desk.page().id;
    desk.web(PreviewsAct::Go {
        page,
        typed: "5173".to_owned(),
    });
    assert_eq!(desk.page_tabs(), 2);
    desk.listening();
    assert!(desk.going_to().ends_with(".localhost:5173/"));
    desk.web(PreviewsAct::Go {
        page,
        typed: "https://example.com".to_owned(),
    });
    assert_eq!(desk.opened(), ["https://example.com"]);
}

#[test]
fn a_localhost_link_in_an_html_page_goes_where_the_same_link_in_the_chat_goes() {
    let mut desk = far_away();
    desk.open_page_file("report.html", "<a href=http://localhost:3000/>");
    let page = desk.page().id;
    let url = "http://localhost:3000/".to_owned();
    desk.web(PreviewsAct::Went {
        page,
        url,
        post: false,
    });
    assert_eq!(desk.page_tabs(), 2);
}

#[test]
fn an_html_page_loads_again_once_the_agent_has_written_one_of_its_files() {
    let mut desk = far_away();
    let agent = desk.agent.clone();
    let path = desk.open_page_file("report.html", "<link href=style.css>");
    let css = desk.folder().join("style.css");
    std::fs::write(&css, "p {}").unwrap();
    let page = desk.page().id;
    for (request, path) in [path.clone(), path.replace("report.html", "style.css")]
        .into_iter()
        .enumerate()
    {
        let request = request as u64;
        desk.web(PreviewsAct::Read {
            page,
            request,
            path,
        });
    }
    let url = format!("amux-page://file{path}");
    desk.loads(&url);

    desk.studio.say(&agent, "Look it over");
    desk.w.settle();
    desk.studio.agent_says(&agent, "Nothing to change.");
    desk.w.settle();
    assert_eq!(desk.goes(), Some(PageTo::Address(url)), "it is as it was");

    desk.studio.say(&agent, "Make it teal");
    desk.w.settle();
    std::fs::write(&css, "p { color: teal }").unwrap();
    assert_ne!(desk.goes(), Some(PageTo::Again), "it is still at it");
    desk.studio.agent_says(&agent, "It is teal.");
    desk.w.settle();
    assert_eq!(desk.goes(), Some(PageTo::Again));
}

#[test]
fn a_blank_page_offers_what_a_terminal_of_the_chat_serves_while_it_does() {
    let mut desk = far_away();
    let chat = desk.chat.clone();
    let new = Act::Terminals(chat.clone(), TerminalsAct::New);
    desk.app.press_stale(new);
    desk.w.settle();
    let view = desk.pane().terminals.as_ref().unwrap().tabs[0].view;
    let sized = TerminalsAct::Sized {
        view,
        cols: 80,
        rows: 24,
    };
    desk.app.press_stale(Act::Terminals(chat, sized));
    desk.w.settle();
    let shell = desk.studio.terminals()[0];
    shell.runs("python3 -m http.server 8123");
    shell.prints("Serving on http://127.0.0.1:8123/ (see https://example.com)\r\n");
    desk.w.advance(300);

    desk.web(PreviewsAct::Browse);
    desk.listening();
    let served = desk.page().served.clone();
    let addresses: Vec<_> = served.iter().map(|it| &*it.address).collect();
    assert_eq!(addresses, ["localhost:8123"]);
    desk.app.press(&served[0].open);
    desk.w.settle();
    assert!(desk.going_to().ends_with(".localhost:8123"));
    assert!(desk.page().served.is_empty(), "it is there now");

    shell.command_ends(0);
    desk.w.advance(300);
    desk.web(PreviewsAct::Browse);
    assert!(desk.page().served.is_empty(), "nothing serves it");
}
