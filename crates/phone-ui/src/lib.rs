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
pub mod look;
mod new_agent;
mod overview;
pub mod rows;
mod step;
#[cfg(test)]
mod stories;

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

pub use agents::agent_menu;
use app_core::kit::ChatId;
use app_phone::{PhonePage, PhoneScreen, SheetKind, Tab};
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
    /// What the person has unfolded in this place, by its name there
    /// ([`Do::Fold`]). It is forgotten with the place.
    pub unfolded: &'a BTreeSet<String>,
}

/// Something drawn here in a view of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// What a tab shows with no page over it.
    Foot(Tab),
    Page(PhonePage),
    /// The inside of a sheet over the tabs. Its `around` is the sheet's.
    Sheet(SheetKind),
    /// The inside of the sheet a chat's agent has its settings in.
    AgentSettings(ChatId),
}

impl Place {
    /// What the phone shows now, under any sheet.
    pub fn on_show(screen: &PhoneScreen) -> Self {
        let top = screen.frame.stack.last();
        top.map_or(Self::Foot(screen.frame.tab), |top| {
            Self::Page(top.page.clone())
        })
    }

    /// The sheet over that, if there is one.
    pub fn over(screen: &PhoneScreen) -> Option<Self> {
        if let Some(sheet) = &screen.frame.sheet {
            return Some(Self::Sheet(sheet.kind.clone()));
        }
        let top = &screen.frame.stack.last()?.page;
        let (PhonePage::Chat(id) | PhonePage::Message(id)) = top else {
            return None;
        };
        let picks = screen.chats.get(id)?.card.as_ref()?.picking.is_some();
        picks.then(|| Self::AgentSettings(id.clone()))
    }
}

/// What is drawn in a place, and its fields; nothing where it is not drawn
/// here. Two pages are on screen while a finger takes the upper one away.
pub fn page(screen: &PhoneScreen, place: &Place, app: &FromApp) -> Option<(El<Do>, Vec<Written>)> {
    let plain = |page| Some((page, Vec::new()));
    match place {
        Place::Foot(Tab::Agents) => {
            Some((agents::agents(screen, app), agents::written(screen, app)))
        }
        Place::Page(PhonePage::Chat(id) | PhonePage::Message(id)) => {
            let page = overview::over(chat(screen, id, app), screen, id, app);
            Some((page, written(screen, id, app.now)))
        }
        Place::Page(PhonePage::Settled) => plain(agents::settled(screen, app)),
        Place::Page(PhonePage::NewAgent) | Place::Sheet(SheetKind::NewAgent) => {
            let page = new_agent::new_agent(screen, app);
            Some((page, new_agent::written(screen)))
        }
        Place::AgentSettings(id) => plain(overview::settings(screen, id, app)),
        _ => None,
    }
}

/// Whether [`page`] draws this place: the app has one of its own where not.
pub fn draws(place: &Place) -> bool {
    match place {
        Place::Foot(tab) => *tab == Tab::Agents,
        Place::Page(page) => matches!(
            page,
            PhonePage::Chat(_) | PhonePage::Message(_) | PhonePage::Settled | PhonePage::NewAgent
        ),
        Place::Sheet(kind) => *kind == SheetKind::NewAgent,
        Place::AgentSettings(_) => true,
    }
}

/// How long a place stands as it is though nothing happens: a clock on it says
/// something else then. Nothing where it has none.
pub fn stands_for(screen: &PhoneScreen, place: &Place, now_ms: i64) -> Option<Duration> {
    match place {
        Place::Page(PhonePage::Chat(id) | PhonePage::Message(id)) => {
            let chat = chat::stands_for(screen, id, now_ms);
            let card = overview::stands_for(screen, id, now_ms);
            chat.into_iter().chain(card).min()
        }
        _ => None,
    }
}

/// What the device the person holds is called.
const HERE: &str = "this phone";
