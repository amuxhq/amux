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
//! arm in [`on_show`], which puts it in `just look` and in the check over every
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
//! `radio`, `segmented`, `pills`, `round`, `icon_button`, `cross`, `panel`. **Rows**,
//! the groups they stand in and a sheet's inside are in `rows.rs`. Where the two
//! systems differ the control does, and asks `look.system` itself; a page
//! never asks which phone it is on. What a finger rests on has `.held(HELD)`.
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

mod accounts;
mod asks;
mod chat;
mod composer;
pub mod controls;
mod devices;
mod does;
mod drawn;
mod feed;
mod fields;
mod first_run;
pub mod look;
mod network;
mod pairing;
mod paywall;
mod report;
pub mod rows;
mod settings;
mod step;
#[cfg(test)]
mod stories;
mod usage;

use std::rc::Rc;

use app_core::fleet::NoAgents;
use app_core::reports::ReportView;
use app_phone::{PhonePage, PhoneScreen, SheetKind, Tab};
pub use chat::chat;
pub use does::Do;
pub use drawn::{Drawn, Film, Made, Work};
pub use fields::{Written, number, written};
use gui::el::{El, layers};
use gui::window::Around;
pub use look::{Look, System, theme};
pub use ui_parts::said::Now;

/// What the app gives a page beside the core's value.
pub struct FromApp<'a> {
    pub around: &'a Around,
    pub look: &'a Rc<Look>,
    pub now: &'a Now,
    pub drawn: &'a Drawn,
}

/// The page the phone shows now, and its fields; nothing where that page is
/// not drawn here. What a sheet holds is shown as the page.
pub fn on_show(screen: &PhoneScreen, app: &FromApp) -> Option<(El<Do>, Vec<Written>)> {
    let (page, fields) = over(screen, app).or_else(|| under(screen, app))?;
    let page = match &screen.pages.report {
        Some(ReportView::Offered { take, no }) => {
            layers([page, report::offered(take, no, app)])
        }
        _ => page,
    };
    Some((page, fields))
}

/// What stands over the tabs and their pages: a report, a question, or what a
/// sheet holds.
fn over(screen: &PhoneScreen, app: &FromApp) -> Option<(El<Do>, Vec<Written>)> {
    let pages = &screen.pages;
    let bare = |page| Some((page, Vec::new()));
    if let Some(view @ ReportView::Open(open)) = &pages.report {
        return Some((report::report(open, app), report::written(view)));
    }
    let account = pages.account.as_ref();
    let offered = account.and_then(|account| account.offer.as_ref());
    if let Some(offered) = offered.filter(|_| screen.frame.offer) {
        return bare(accounts::offered(offered, app));
    }
    if let Some(ask) = pages.devices_around.asks.first() {
        return bare(pairing::ask(ask, app));
    }
    let devices = pages.devices.as_ref();
    if let Some(pairing) = devices.and_then(|devices| devices.pairing.as_ref()) {
        return bare(pairing::pairing(pairing, app));
    }
    if let Some(question) = devices.and_then(|devices| devices.unpair.as_ref()) {
        return bare(devices::unpairing(question, app));
    }
    let accounts = pages.accounts.as_ref();
    if let Some(question) = accounts.and_then(|accounts| accounts.question.as_ref()) {
        return Some((
            accounts::leaving(question, app),
            accounts::written(question),
        ));
    }
    if let Some(question) = pages.usage.as_ref().and_then(|usage| usage.question.as_ref()) {
        return bare(usage::redeem(question, app));
    }
    match screen.frame.sheet.as_ref()?.kind {
        SheetKind::Accounts => {
            bare(accounts::switcher(accounts?, &screen.frame.offers, app))
        }
        SheetKind::Settings => bare(settings_of(screen, app)),
        SheetKind::NewAgent => None,
    }
}

fn settings_of(screen: &PhoneScreen, app: &FromApp) -> El<Do> {
    let pages = &screen.pages;
    let made_of = settings::Settings {
        page: pages.settings.as_ref(),
        accounts: pages.accounts.as_ref(),
        account: pages.account.as_ref(),
        appearance: pages.appearance.as_ref(),
        notifications: pages.notifications.as_ref(),
        export: pages.export.as_ref(),
    };
    settings::settings(made_of, app)
}

/// The page on top of the tab on show, or the tab itself.
fn under(screen: &PhoneScreen, app: &FromApp) -> Option<(El<Do>, Vec<Written>)> {
    let pages = &screen.pages;
    let bare = |page| Some((page, Vec::new()));
    let Some(page) = screen.frame.stack.last() else {
        return foot(screen, app);
    };
    match &page.page {
        PhonePage::Chat(id) | PhonePage::Message(id) => {
            Some((chat(screen, id, app), written(screen, id, app.now)))
        }
        PhonePage::Settings => bare(settings_of(screen, app)),
        PhonePage::Usage => bare(usage::usage(pages.usage.as_ref()?, app)),
        PhonePage::UsageAccount => {
            let usage = pages.usage.as_ref()?;
            bare(usage::account(usage, usage.open.as_ref()?, app))
        }
        PhonePage::Pro => bare(paywall::paywall(pages.pro.as_ref()?, app)),
        _ => None,
    }
}

/// A tab with nothing over it.
fn foot(screen: &PhoneScreen, app: &FromApp) -> Option<(El<Do>, Vec<Written>)> {
    let pages = &screen.pages;
    let network = pages.network.as_ref();
    let bare = |page| Some((page, Vec::new()));
    match screen.frame.tab {
        Tab::Devices => bare(devices::devices(pages.devices.as_ref()?, network, app)),
        Tab::Agents => {
            let nothing = pages.fleet.as_ref()?.nothing;
            if nothing != Some(NoAgents::None { paired: false }) {
                return None;
            }
            let devices = pages.devices.as_ref();
            let account = pages.account.as_ref();
            bare(first_run::first_run(devices, network, account, app))
        }
    }
}

/// What the device the person holds is called.
const HERE: &str = "this phone";
