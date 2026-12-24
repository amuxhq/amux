//! The phone app's pages, for the iPhone and Android: functions from what the
//! core shows to a description of a page. They keep nothing from one moment
//! to the next and decide nothing; a press returns the very action the core
//! offered ([`Do`]).
//!
//! # How a page is written
//!
//! `chat.rs` is the one to read along with.
//!
//! **A page is a function** of the core's screen and [`FromApp`]: `chat(screen,
//! id, app) -> El<Do>`. It takes its part of the screen (`screen.chats[id]`,
//! `screen.pages.usage`), and is [`nothing`] where that is not there. Each part
//! of a page is a function too, of [`Look`] and the piece of the value it draws
//! and nothing more, so that whoever reads it sees all it can depend on. A new
//! page has a file of its own, or a folder where it has several parts, and one
//! arm in [`page`] and in [`draws`] (and in [`stands_for`], if it has a clock),
//! which puts it in `just look` and in the check over every
//! story (`stories.rs`).
//!
//! **The page fills the screen and keeps clear of the system.** Its rows go
//! under the bars and the keyboard, and come out from under them by the
//! `around.clear()` its list or scroll is padded with. Words start [`MARGIN`]
//! in from the edge, and a card that floats [`FLOATS_IN`]. The bar at the top
//! with its title, back and menu, the tabs, sheets and pickers are the
//! system's: a page neither draws them nor says what is in them.
//!
//! **Colours, type and spacing** are in `look.rs`: colours are constants with
//! a light and a dark side, sizes of type are in [`Look`], where they have
//! grown with the person's text size. A height that holds words goes through
//! `look.grown`; a gap or a margin does not. Past `look.stacks()` what stood
//! side by side goes one under another. Add a colour only where none there
//! will do.
//!
//! **Controls** are in `controls.rs`: `button` and `buttons`, `switch`,
//! `radio`, `segmented`, `round`, `icon_button`, `cross`, `panel`. **Rows**,
//! the groups they stand in and a sheet's inside are in `rows.rs`. Where the two
//! systems differ the control does, and asks `look.system` itself; a page
//! asks which phone it is on only for the order its parts stand in. What a finger rests on has `.held(HELD)`.
//! Nothing is there for a pointer: no hover, no help.
//!
//! **Pressing** takes the core's own offer: `offer(&view.send)`, which is
//! ready, off with its reason, or hidden, and a control draws all three. What
//! only the app can do is in [`Do`]. A page never works out whether something
//! is allowed; if it has to, the core is missing an offer.
//!
//! **A field is the system's.** The page gives it a place with
//! `hosted(number(&field))`, within a least and a most height, and lists it in
//! `fields.rs` with what it says while empty. The app draws its own field
//! there and gives the core what is typed.
//!
//! **What both kinds of app draw alike** is in `ui_parts`: prose, code, patches,
//! pictures, icons, a provider's mark, and how a device, a time or a count is
//! said. If a page needs something `desk-ui` has, move it there with its size
//! and colour as arguments and have the desktop use it from there; the
//! desktop's pictures must come out the same. Sentences only a phone says
//! stand in the page. Words on a button are in title case, and all others are
//! as in a sentence.
//!
//! **What takes a while** (reading a picture, colouring a file) is not done
//! while describing: [`Drawn`] says what to make, and holds it once made.
//!
//! Two things of the toolkit's to know. Something of which many come and go
//! needs an `.id`, and `by_hand` leaves out a kid that is [`nothing`], so one
//! that may be missing goes in a `column` of its own where the others are told
//! apart by their number.
//!
//! A page is done when it looks right in `just look STORY` as `--iphone` and
//! `--android`, with `--dark`, `--text 2.4` and `--screen small --keyboard`.
//! What a state needs and no story has is added to `phone-stories`.
//!
//! [`nothing`]: gui::el::nothing
//! [`MARGIN`]: look::MARGIN
//! [`FLOATS_IN`]: look::FLOATS_IN

mod agents;
mod asks;
mod chat;
mod composer;
pub mod controls;
mod does;
mod drawn;
mod feed;
mod fields;
mod files;
mod foot;
pub mod look;
mod new_agent;
mod overview;
mod review;
pub mod rows;
mod step;
#[cfg(test)]
mod stories;

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

pub use agents::agent_menu;
use app_core::card::CardView;
use app_core::files::FilesOf;
use app_core::{ChatPane, Tool};
use app_phone::{PhonePage, PhonePlace, PhoneScreen, SheetKind, Tab};
pub use chat::chat;
pub use does::Do;
pub use drawn::{Drawn, Film, Made, Work};
pub use fields::{Written, number, written};
use gui::el::El;
use gui::window::Around;
pub use look::{Look, System, theme};
pub use ui_parts::said::Now;

/// What the app gives a page beside the core's value.
pub struct FromApp<'a> {
    pub around: &'a Around,
    pub look: &'a Rc<Look>,
    pub now: &'a Now,
    pub drawn: &'a Drawn,
    /// The person asked for the search of the list of agents, from the
    /// system's bar, and has not ended it ([`Do::EndSearch`]).
    pub searching: bool,
    /// What the person has unfolded there, by its name ([`Do::Fold`]). It is
    /// forgotten with the view.
    pub unfolded: &'a BTreeSet<String>,
}

/// What stands in a place and its fields, where that is drawn here and is on
/// the phone now. The `around` of a sheet is its own.
pub fn page(
    screen: &PhoneScreen,
    place: &PhonePlace,
    app: &FromApp,
) -> Option<(El<Do>, Vec<Written>)> {
    if !draws(screen, place) {
        return None;
    }
    match place {
        PhonePlace::Tab(Tab::Agents) => {
            Some((agents::agents(screen, app), agents::written(screen, app)))
        }
        PhonePlace::Tab(Tab::Devices) => None,
        PhonePlace::Page(page) => on_stack(screen, page, app),
        PhonePlace::Sheet => Some(match in_sheet(screen)? {
            InSheet::NewAgent => (
                new_agent::new_agent(screen, app),
                new_agent::written(screen),
            ),
            InSheet::Settings(chat, card) => (overview::settings(chat, card, app), Vec::new()),
        }),
    }
}

/// Whether [`page`] has this place now. Where it has not, the app shows a
/// page of its own, or leaves as it was one that is on its way out.
pub fn draws(screen: &PhoneScreen, place: &PhonePlace) -> bool {
    match place {
        PhonePlace::Tab(tab) => *tab == Tab::Agents && screen.frame.tab == *tab,
        PhonePlace::Page(page) => {
            let drawn = matches!(
                page,
                PhonePage::Chat(_)
                    | PhonePage::Message(_)
                    | PhonePage::NewAgent
                    | PhonePage::Tool(_, Tool::Review | Tool::Folder(_) | Tool::File(_))
                    | PhonePage::DeviceFiles(..)
                    | PhonePage::Settled
            );
            drawn && screen.frame.stack.iter().any(|it| it.page == *page)
        }
        PhonePlace::Sheet => in_sheet(screen).is_some(),
    }
}

fn on_stack(
    screen: &PhoneScreen,
    page: &PhonePage,
    app: &FromApp,
) -> Option<(El<Do>, Vec<Written>)> {
    match page {
        PhonePage::Chat(id) | PhonePage::Message(id) => {
            let page = overview::over(chat(screen, id, app), screen, id, app);
            Some((page, written(screen, id, app.now)))
        }
        PhonePage::NewAgent => Some((
            new_agent::new_agent(screen, app),
            new_agent::written(screen),
        )),
        PhonePage::Tool(id, tool @ (Tool::Folder(_) | Tool::File(_))) => {
            of_files(screen, &FilesOf::Agent(id.clone()), tool, app)
        }
        PhonePage::DeviceFiles(of, tool) => of_files(screen, of, tool, app),
        PhonePage::Tool(id, Tool::Review) => {
            Some((review::review(screen, id, app), review::written(screen, id)))
        }
        PhonePage::Settled => Some((agents::settled(screen, app), Vec::new())),
        _ => None,
    }
}

fn of_files(
    screen: &PhoneScreen,
    of: &FilesOf,
    tool: &Tool,
    app: &FromApp,
) -> Option<(El<Do>, Vec<Written>)> {
    match tool {
        Tool::Folder(path) => {
            let written = files::written(screen, of, path);
            Some((files::folder(screen, of, path, app), written))
        }
        Tool::File(id) => {
            let written = files::file_written(screen, of, *id);
            Some((files::file(screen, of, *id, app), written))
        }
        _ => None,
    }
}

/// What a sheet can hold.
enum InSheet<'a> {
    NewAgent,
    /// What an agent runs on, from its chat.
    Settings(&'a ChatPane, &'a CardView),
}

fn in_sheet(screen: &PhoneScreen) -> Option<InSheet<'_>> {
    if let Some(sheet) = &screen.frame.sheet {
        return match sheet.kind {
            SheetKind::NewAgent => Some(InSheet::NewAgent),
            SheetKind::Settings | SheetKind::Accounts => None,
        };
    }
    let page = screen.frame.stack.last()?;
    let (PhonePage::Chat(id) | PhonePage::Message(id)) = &page.page else {
        return None;
    };
    let chat = screen.chats.get(id)?;
    let card = chat.card.as_ref().filter(|it| it.picking.is_some())?;
    Some(InSheet::Settings(chat, card))
}

/// What the phone shows now, beneath any sheet.
pub fn on_top(screen: &PhoneScreen) -> PhonePlace {
    match screen.frame.stack.last() {
        Some(top) => PhonePlace::Page(top.page.clone()),
        None => PhonePlace::Tab(screen.frame.tab),
    }
}

/// How long a place stands as it is though nothing happens: a clock on it
/// says something else then. Nothing where it has none.
pub fn stands_for(screen: &PhoneScreen, place: &PhonePlace, now_ms: i64) -> Option<Duration> {
    match place {
        PhonePlace::Page(PhonePage::Chat(id) | PhonePage::Message(id)) => {
            chat::stands_for(screen, id, now_ms)
        }
        _ => None,
    }
}

/// What the device the person holds is called.
const HERE: &str = "this phone";
