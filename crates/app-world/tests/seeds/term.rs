//! Runs of the terminal app.

use app_core::{Page, Tool};
use app_term::{Code, Go, Key, TermCore, TermIntent};
use app_world::seeds::{Walk, Walker};

/// Things that happen in one seed's run: few, as 2,000 seeds of each app
/// run with every change, and a block of seeds shares one world, so each
/// run goes on from where the one before it left off.
const STEPS: usize = 8;

/// What only the terminal app does: keys, pastes, places to go, and the
/// terminal's size.
fn at_the_terminal(walk: &mut Walk<TermCore>) -> Option<TermIntent> {
    let intent = match walk.rng.below(10) {
        0..4 => {
            let codes = [
                Code::Char('j'),
                Code::Char('k'),
                Code::Char('a'),
                Code::Char('/'),
                Code::Char(' '),
                Code::Enter,
                Code::Esc,
                Code::Tab,
                Code::BackTab,
                Code::Up,
                Code::Down,
                Code::Backspace,
            ];
            let code = walk.pick(&codes)?;
            match walk.rng.chance(150) {
                true => TermIntent::Key(Key {
                    code,
                    ctrl: true,
                    alt: false,
                }),
                false => TermIntent::Key(Key::plain(code)),
            }
        }
        4 | 5 => {
            let places = [
                Go::Home,
                Go::NewAgent,
                Go::Page(Page::Devices),
                Go::Page(Page::Usage),
                Go::Page(Page::Settings),
                Go::Devices,
                Go::Search,
                Go::Back,
                Go::Help,
                Go::LeaderPanel,
                Go::Overview,
                Go::Composer,
                Go::Tool(Tool::Review),
                Go::Tool(Tool::Files),
                Go::Tool(Tool::Terminal(0)),
                Go::ToolSize,
                Go::CloseTool,
                Go::Leave,
            ];
            TermIntent::Go(walk.pick(&places)?)
        }
        6 => TermIntent::Paste("fix it\nplease".into()),
        7 => {
            let sizes = [(80, 24), (120, 40), (40, 12)];
            let (cols, rows) = walk.pick(&sizes)?;
            TermIntent::Size { cols, rows }
        }
        _ => {
            let agent = walk.pick(&walk.agents())?;
            let chat = walk.here.chat(&agent);
            TermIntent::Act(app_core::Act::Fleet(
                wire::ByteKey(chat.profile),
                app_core::fleet::FleetAct::Open(agent),
            ))
        }
    };
    Some(intent)
}

fn walk(seeds: std::ops::Range<u64>) {
    let walker = Walker {
        phone: false,
        config: Default::default(),
        start: |walk| {
            walk.app.press_stale(TermIntent::Size {
                cols: 100,
                rows: 30,
            });
        },
        steps: STEPS,
        own: at_the_terminal,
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
