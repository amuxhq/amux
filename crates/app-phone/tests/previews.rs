//! Pages of an agent's device, one at a time over its chat.

use app_core::accounts::AccountsAct;
use app_core::feed::FeedAct;
use app_core::kit::{Effect, Input, ProxySaid};
use app_core::previews::{PageTo, PreviewsAct};
use app_core::{Act, Tool};
use app_phone::{PhoneConfig, PhoneCore, PhonePage};
use app_world::{World, experiments};

use crate::support::Pocket;

/// A phone paired with a computer that serves its agents' pages, with the
/// chat of one of them open.
fn browsing(config: PhoneConfig) -> (Pocket, ui_state::AgentKey) {
    let mut w = World::new(1);
    let running = [&experiments::WORKSPACES, &experiments::TUNNELS];
    let studio = w.machine_running("studio", &running);
    let phone = w.phone("phone");
    w.pair(phone, studio);
    let app = w.attach_with::<PhoneCore>(phone, config.clone());
    let mut p = Pocket {
        w,
        studio,
        phone,
        app,
        config,
    };
    p.go(Act::Accounts(AccountsAct::Switch(p.profile())));
    let agent = p.agent("fix-login");
    p.open(&agent);
    (p, agent)
}

fn each_phone(test: impl Fn(Pocket, ui_state::AgentKey)) {
    for config in [PhoneConfig::iphone(), PhoneConfig::android()] {
        let (p, agent) = browsing(config);
        test(p, agent);
    }
}

/// Presses a link in the chat, and the page's proxy listens.
fn follow(p: &mut Pocket, agent: &ui_state::AgentKey, url: &str) {
    let chat = p.chat(agent);
    p.go(Act::Feed(chat, FeedAct::Link(url.to_owned())));
    p.app.step(Input::Proxy {
        proxy: 1,
        said: ProxySaid::Listening(49152),
    });
    p.w.settle();
}

fn closed(p: &mut Pocket) -> bool {
    let effects = p.app.effects();
    effects.contains(&Effect::CloseProxy { proxy: 1 })
}

#[test]
fn a_page_opens_over_its_chat_and_leaving_it_closes_it_with_its_connections() {
    each_phone(|mut p, agent| {
        follow(&mut p, &agent, "http://localhost:5173/");
        let chat = p.chat(&agent);
        let page = PhonePage::Tool(chat.clone(), Tool::Page(1));
        assert_eq!(p.stack(), [PhonePage::Chat(chat), page]);
        assert!(!closed(&mut p));
        p.back();
        assert!(closed(&mut p));
    });
}

#[test]
fn a_page_covered_by_another_comes_back_where_it_was() {
    each_phone(|mut p, agent| {
        follow(&mut p, &agent, "http://localhost:5173/");
        let chat = p.chat(&agent);
        let at = |p: &Pocket| {
            let pane = &p.app.screen().chats[&chat];
            let page = &pane.previews.as_ref().unwrap().pages[0];
            page.go.clone().map(|go| go.to)
        };
        let Some(PageTo::Address(url)) = at(&p) else {
            panic!("it goes somewhere");
        };
        let cart = url.replace(":5173/", ":5173/cart");
        p.go(Act::Previews(
            chat.clone(),
            PreviewsAct::At {
                page: 1,
                url: cart.clone(),
            },
        ));
        p.open_over(PhonePage::Tool(chat.clone(), Tool::Review));
        p.back();
        assert!(!closed(&mut p));
        assert_eq!(
            at(&p),
            Some(PageTo::Address(cart)),
            "made afresh, it loads here"
        );
    });
}
