//! Links, which the terminal opens in the system's browser: it draws no
//! pages.

use app_core::Act;
use app_core::feed::FeedAct;
use app_core::kit::Effect;
use app_world::{World, experiments};

use crate::support::Term;

#[test]
fn a_localhost_link_opens_in_the_systems_browser_even_where_a_preview_could_show_it() {
    let mut w = World::new(1);
    let running = [&experiments::WORKSPACES, &experiments::TUNNELS];
    let here = w.machine_running("studio", &running);
    let mut term = Term::start(w, here);
    let agent = term.agent("fix-login");
    term.open(&agent);
    term.effects();
    let link = FeedAct::Link("http://localhost:5173/".to_owned());
    term.app.press_stale(Act::Feed(term.chat_of(&agent), link));
    term.w.settle();
    assert_eq!(
        term.effects(),
        [Effect::OpenUrl("http://localhost:5173/".to_owned())]
    );
}
