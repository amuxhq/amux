//! The menu bar, and with it every shortcut. A window without a menu bar
//! still takes the shortcuts from here.

use app_core::Why;
use app_core::kit::Offer as Offered;
use app_desk::{DeskIntent, DeskScreen, Window};
use gui::el::{Choice, Item, OfWords, Offer};
use gui::window::{Edit, Key, Modifiers, Shortcut};

use crate::does::Do;
use crate::open_chat;
use crate::over::is_covered;
use crate::title::{OpensIn, agent_menu};
use crate::tools::Searched;
use crate::words::offer;

const GUIDE: &str = "https://amux.sh/docs";
const ANSWER_FIRST: &str = "Answer what is asked first";

/// What they hold while this window is in front. On the Mac the app's own
/// menu carries its name. `listed` while the shortcuts are over the window.
pub fn menus(
    desk: &DeskScreen,
    which: Window,
    app: &str,
    opens: &OpensIn,
    listed: bool,
) -> Vec<Item<Do>> {
    let bar = all(desk, which, app, opens);
    match listed || is_covered(desk, which, opens.mac) {
        true => bar.into_iter().map(set_aside).collect(),
        false => bar,
    }
}

/// An item while a sheet stands over the window: nothing changes behind that,
/// and what is typed in it is still edited. The shortcuts go by the key that
/// lists them.
fn set_aside(item: Item<Do>) -> Item<Do> {
    match item {
        Item::Do(it) if it.offer.ready().is_some_and(|it| *it != Do::Shortcuts) => {
            Item::Do(Choice {
                offer: Offer::Off(ANSWER_FIRST.to_owned()),
                ..it
            })
        }
        Item::Words {
            name,
            offer: Offer::Ready(_),
            shortcut,
        } => Item::Words {
            name,
            offer: Offer::Off(ANSWER_FIRST.to_owned()),
            shortcut,
        },
        Item::Under(name, items) => Item::Under(name, items.into_iter().map(set_aside).collect()),
        item => item,
    }
}

/// Every item, whatever stands over the window.
pub(crate) fn all(desk: &DeskScreen, which: Window, app: &str, opens: &OpensIn) -> Vec<Item<Do>> {
    let mac = opens.mac;
    let menu = &desk.frame.menu;
    let keys = Keys { mac };
    let either = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
    let settings = keys.does("Settings…", keys.main(','), &menu.settings);
    let mut file = vec![
        keys.does("New Agent", keys.main('n'), &menu.new_agent),
        keys.does("New Terminal", Some(new_terminal(mac)), &menu.new_terminal),
    ];
    file.push(Item::Line);
    let (close, closes) = match which {
        Window::Main => (either(menu.closes_tab, "Close Tab", "Close"), &menu.close),
        Window::Settings => ("Close", &desk.frame.windows.close_settings),
    };
    file.push(keys.does(close, keys.main('w'), closes));
    let mut bar = Vec::new();
    if mac {
        bar.push(Item::Under(app.to_owned(), vec![settings]));
    } else {
        file.extend([Item::Line, settings]);
    }
    let ruler = open_chat(desk).map(|(_, chat)| &chat.ruler);
    let messages =
        |name: &str, key: Key, pick: fn(&app_core::feed::RulerView) -> &app_core::Offer| {
            let ready = ruler.map_or(Offer::Hidden, |ruler| offer(pick(ruler)));
            // Always there, so its place in the menu never moves.
            let ready = match ready {
                Offer::Hidden => Offer::Off("There is nowhere to go".to_owned()),
                ready => ready,
            };
            // Elsewhere its Control is the other of the two that are held.
            let shortcut = keys.with(key, true, false, true);
            item(name, Some(shortcut), ready)
        };
    bar.extend([
        Item::Under("File".into(), file),
        Item::Under("Edit".into(), edit(&keys, desk)),
        Item::Under(
            "View".into(),
            vec![
                keys.does(
                    either(menu.sidebar_shown, "Hide Sidebar", "Show Sidebar"),
                    match mac {
                        true => Some(keys.with(Key::Char('s'), true, false, true)),
                        false => keys.main('b'),
                    },
                    &menu.sidebar,
                ),
                keys.does(
                    either(menu.tools_shown, "Hide Tools", "Show Tools"),
                    Some(keys.with(Key::Char('i'), false, true, true)),
                    &menu.tools,
                ),
                keys.does(
                    either(menu.tools_wide, "Show Chat", "Expand Tools"),
                    Some(shifted(keys.with(Key::Char('i'), false, true, true))),
                    &menu.wide,
                ),
                keys.does(
                    either(menu.terminal_shown, "Hide Terminal", "Terminal"),
                    Some(Shortcut {
                        key: Key::Char('`'),
                        modifiers: Modifiers {
                            control: true,
                            ..Modifiers::default()
                        },
                    }),
                    &menu.terminal,
                ),
                Item::Line,
                keys.does(
                    either(menu.sizes_page, "Larger Page", "Larger Code"),
                    keys.main('='),
                    &menu.larger,
                ),
                keys.does(
                    either(menu.sizes_page, "Smaller Page", "Smaller Code"),
                    keys.main('-'),
                    &menu.smaller,
                ),
                keys.does("Actual Size", keys.main('0'), &menu.usual_size),
                Item::Line,
                keys.does("Agents", keys.main('1'), &menu.agents),
                keys.does("Devices", keys.main('2'), &menu.devices),
                keys.does("Usage", keys.main('3'), &menu.usage),
                keys.does("Sandboxes", keys.main('4'), &menu.sandboxes),
                keys.does("Secrets", keys.main('5'), &menu.secrets),
            ],
        ),
        Item::Under(
            "Go".into(),
            vec![
                keys.does("Back", keys.main('['), &menu.back),
                keys.does("Forward", keys.main(']'), &menu.forward),
                Item::Line,
                keys.does("Go to File…", keys.main('p'), &menu.go_to_file),
                Item::Line,
                // The keys for these are the review's own: in a message they
                // move through its words.
                keys.does("Next Change", None, &menu.next_change),
                keys.does("Previous Change", None, &menu.previous_change),
                keys.does("Next File", None, &menu.next_file),
                keys.does("Previous File", None, &menu.previous_file),
                Item::Line,
                // Alone with Alt elsewhere, as the chats of other apps are gone
                // through there.
                keys.does(
                    "Next Agent",
                    Some(keys.with(Key::Down, false, true, mac)),
                    &menu.next_agent,
                ),
                keys.does(
                    "Previous Agent",
                    Some(keys.with(Key::Up, false, true, mac)),
                    &menu.previous_agent,
                ),
                Item::Line,
                messages("Previous Message", Key::Up, |ruler| &ruler.previous),
                messages("Next Message", Key::Down, |ruler| &ruler.next),
            ],
        ),
        Item::Under(
            "Agent".into(),
            match &menu.agent {
                Some(agent) => {
                    let stop = open_chat(desk).map(|(_, chat)| offer(&chat.composer.stop));
                    let stop = match stop {
                        None | Some(Offer::Hidden) => {
                            Offer::Off("The agent is not working".to_owned())
                        }
                        Some(stop) => stop,
                    };
                    let mut items = vec![item("Stop", keys.main('.'), stop), Item::Line];
                    let show = keys.with(Key::Char('r'), false, true, true);
                    let folder = [keys.main('o'), Some(show)];
                    items.extend(agent_menu(agent, opens, folder));
                    items
                }
                None => vec![item(
                    "Settle",
                    None,
                    Offer::Off("No agent is open".to_owned()),
                )],
            },
        ),
        Item::Under(
            "Help".into(),
            vec![
                item(
                    "amux Help",
                    mac.then(|| shifted(keys.with(Key::Char('/'), false, false, true))),
                    Offer::Ready(Do::Open(GUIDE.to_owned())),
                ),
                shortcuts_item(mac),
                Item::Line,
                report_item(),
            ],
        ),
    ]);
    bar
}

/// Control with a letter is for what runs in a terminal, so where shortcuts
/// are made with Control this one takes Shift too.
pub fn new_terminal(mac: bool) -> Shortcut {
    let keys = Keys { mac }.with(Key::Char('t'), false, false, true);
    if mac { keys } else { shifted(keys) }
}

/// What lists the shortcuts, wherever the person is.
pub(crate) fn for_shortcuts(mac: bool) -> Shortcut {
    Keys { mac }.with(Key::Char('/'), false, false, true)
}

pub(crate) fn shortcuts_item(mac: bool) -> Item<Do> {
    let lists = Offer::Ready(Do::Shortcuts);
    item("Keyboard Shortcuts", Some(for_shortcuts(mac)), lists)
}

/// Tells the people who make amux of a problem with what is on screen.
pub(crate) fn report_item() -> Item<Do> {
    item("Report a Problem…", None, Offer::Ready(Do::Report))
}

fn edit(keys: &Keys, desk: &DeskScreen) -> Vec<Item<Do>> {
    let does = |name: &str, edit, shortcut| Item::Edit {
        name: name.to_owned(),
        edit,
        on: true,
        shortcut,
    };
    let searched = Searched::in_front(desk);
    let step = |on| match searched.as_ref().and_then(|it| it.step(on)) {
        Some(step) => Offer::Ready(step),
        None => Offer::Off("Nothing is searched for".to_owned()),
    };
    let redo = match keys.mac {
        true => keys.main('z').map(shifted),
        false => keys.main('y'),
    };
    vec![
        does("Undo", Edit::Undo, keys.main('z')),
        does("Redo", Edit::Redo, redo),
        Item::Line,
        does("Cut", Edit::Cut, keys.main('x')),
        does("Copy", Edit::Copy, keys.main('c')),
        does("Paste", Edit::Paste, keys.main('v')),
        does("Delete", Edit::Delete, None),
        does("Select All", Edit::SelectAll, keys.main('a')),
        Item::Line,
        keys.does("Find…", keys.main('f'), &desk.frame.menu.find),
        item("Find Next", keys.main('g'), step(true)),
        item("Find Previous", keys.main('g').map(shifted), step(false)),
        Item::Words {
            name: "Use Selection for Find".to_owned(),
            offer: match &searched {
                Some(searched) => Offer::Ready(OfWords::new(searched.look_for())),
                None => Offer::Off("No file or review is open".to_owned()),
            },
            shortcut: keys.main('e').filter(|_| keys.mac),
        },
        does(
            "Jump to Selection",
            Edit::Reveal,
            keys.main('j').filter(|_| keys.mac),
        ),
    ]
}

fn item(name: &str, shortcut: Option<Shortcut>, offer: Offer<Do>) -> Item<Do> {
    Item::new(name, offer).keys(shortcut)
}

fn shifted(mut shortcut: Shortcut) -> Shortcut {
    shortcut.modifiers.shift = true;
    shortcut
}

struct Keys {
    mac: bool,
}

impl Keys {
    /// With Command alone on the Mac, and Control elsewhere.
    fn main(&self, key: char) -> Option<Shortcut> {
        Some(self.with(Key::Char(key), false, false, true))
    }

    /// As it is held on the Mac. Elsewhere Control stands for Command, and
    /// Alt for a Control held beside it.
    fn with(&self, key: Key, control: bool, alt: bool, command: bool) -> Shortcut {
        let modifiers = match self.mac {
            true => Modifiers {
                shift: false,
                control,
                alt,
                command,
            },
            false => Modifiers {
                shift: false,
                control: command,
                alt: alt || control,
                command: false,
            },
        };
        Shortcut { key, modifiers }
    }

    fn does(
        &self,
        name: &str,
        shortcut: Option<Shortcut>,
        offered: &Offered<DeskIntent, Why>,
    ) -> Item<Do> {
        item(name, shortcut, offer(offered))
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use app_desk::{WindowAct, Windows};

    use super::*;

    fn opens(mac: bool) -> OpensIn {
        OpensIn {
            editors: Rc::default(),
            picked: None,
            mac,
        }
    }

    fn under<'a>(menu: &'a [Item<Do>], name: &str) -> Option<&'a Offer<Do>> {
        menu.iter().find_map(|item| match item {
            Item::Under(_, items) => under(items, name),
            Item::Do(it) if it.name == name => Some(&it.offer),
            _ => None,
        })
    }

    #[test]
    fn close_is_for_the_window_whose_menu_it_is() {
        let act = |act| Offered::Ready(DeskIntent::Window(act));
        let mut desk = DeskScreen::default();
        desk.frame.windows = Windows {
            main: true,
            settings: true,
            close_settings: act(WindowAct::CloseSettings),
        };
        desk.frame.menu.close = act(WindowAct::Close);
        for (which, closes) in [
            (Window::Main, WindowAct::Close),
            (Window::Settings, WindowAct::CloseSettings),
        ] {
            let bar = menus(&desk, which, "amux", &opens(true), false);
            let does = under(&bar, "Close").and_then(Offer::ready);
            assert_eq!(does, Some(&Do::Core(DeskIntent::Window(closes))));
        }
    }

    #[test]
    fn nothing_changes_behind_a_sheet() {
        let mut desk = DeskScreen::default();
        desk.frame.menu.devices = Offered::Ready(DeskIntent::OpenPage(app_core::Page::Devices));
        let bar = |listed| menus(&desk, Window::Main, "amux", &opens(false), listed);
        let ready = |bar: &[Item<Do>], name| under(bar, name).unwrap().ready().is_some();
        assert!(ready(&bar(false), "Devices"));
        assert!(!ready(&bar(true), "Devices"));
        assert!(ready(&bar(true), "Keyboard Shortcuts"), "by its own key");
    }

    fn shortcuts(menu: &[Item<Do>], found: &mut Vec<(Shortcut, String)>) {
        for item in menu {
            match item {
                Item::Under(_, items) => shortcuts(items, found),
                Item::Do(it) => found.extend(it.shortcut.map(|keys| (keys, it.name.clone()))),
                Item::Edit { name, shortcut, .. } | Item::Words { name, shortcut, .. } => {
                    found.extend(shortcut.map(|keys| (keys, name.clone())));
                }
                Item::Line | Item::Title(_) => {}
            }
        }
    }

    #[test]
    fn no_shortcut_is_for_two_things() {
        for mac in [true, false] {
            let mut found = Vec::new();
            let bar = all(&DeskScreen::default(), Window::Main, "amux", &opens(mac));
            shortcuts(&bar, &mut found);
            for (at, (keys, name)) in found.iter().enumerate() {
                let other = found[..at].iter().find(|(its, _)| its == keys);
                assert_eq!(other, None, "{name} has the same, mac: {mac}");
            }
        }
    }
}
