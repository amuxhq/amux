//! Runs of the desk.

use app_core::Page;
use app_core::kit::ChatId;
use app_desk::{DeskCore, DeskIntent, Shows, SidebarAct, ToolsAct};
use app_world::seeds::{Walk, Walker};

/// Things that happen in one seed's run: few, as 2,000 seeds of each app
/// run with every change, and a block of seeds shares one world, so each
/// run goes on from where the one before it left off.
const STEPS: usize = 8;

/// What only the desk does: chats, pages, tool tabs and the sidebar.
fn at_the_desk(walk: &mut Walk<DeskCore>) -> Option<DeskIntent> {
    let chat = walk.chat();
    let intent = match walk.rng.below(10) {
        0 | 1 => DeskIntent::OpenChat(chat?),
        2 => {
            let pages = [
                Page::Fleet,
                Page::NewAgent,
                Page::Devices,
                Page::Usage,
                Page::Settings,
                Page::Accounts,
                Page::Setup,
            ];
            DeskIntent::OpenPage(walk.pick(&pages)?)
        }
        3 => DeskIntent::Tools(chat?, walk.pick(&[ToolsAct::NewTab, ToolsAct::Browser])?),
        4 => {
            let shows = [
                Shows::Review,
                Shows::Files,
                Shows::Choosing,
            ];
            DeskIntent::Tools(chat?, ToolsAct::Open(walk.pick(&shows)?))
        }
        5 => DeskIntent::Tools(chat?, ToolsAct::Terminal),
        6 => {
            let (chat, view) = walk.pick(&terminal_tabs(walk))?;
            DeskIntent::Tools(chat, ToolsAct::Open(Shows::Terminal(view)))
        }
        7 => {
            let tab = walk.rng.below(6) as u64;
            match walk.rng.chance(500) {
                true => DeskIntent::Tools(chat?, ToolsAct::Show(tab)),
                false => DeskIntent::Tools(chat?, ToolsAct::Close(tab)),
            }
        }
        8 => DeskIntent::Tools(chat?, ToolsAct::Toggle),
        _ => DeskIntent::Sidebar(SidebarAct::Toggle),
    };
    Some(intent)
}

/// The terminal tabs of the open chats.
fn terminal_tabs(walk: &Walk<DeskCore>) -> Vec<(ChatId, u64)> {
    let chats = walk.app.screen().chats.iter();
    let terminals = chats.filter_map(|(chat, pane)| Some((chat, pane.terminals.as_ref()?)));
    let tabs = terminals.flat_map(|(chat, terminals)| {
        let views = terminals.tabs.iter().map(|tab| tab.view);
        views.map(|view| (chat.clone(), view))
    });
    tabs.collect()
}

fn walk(seeds: std::ops::Range<u64>) {
    let walker = Walker {
        phone: false,
        config: Default::default(),
        start: |_| {},
        steps: STEPS,
        own: at_the_desk,
    };
    walker.walk(seeds);
}

#[test]
fn seeds_0_to_500() {
    walk(0..500);
}

#[test]
fn seeds_500_to_1000() {
    walk(500..1000);
}

#[test]
fn seeds_1000_to_1500() {
    walk(1000..1500);
}

#[test]
fn seeds_1500_to_2000() {
    walk(1500..2000);
}
