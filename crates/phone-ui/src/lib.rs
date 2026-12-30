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
//! arm in `on_stack` and in [`draws`], or in `in_sheet` for what a sheet holds
//! (and in [`stands_for`], if it has a clock), which puts it in `just look` and
//! in the check over every story (`stories.rs`).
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
//! asks which phone it is on only for the order its parts stand in. What a
//! finger rests on has `.held(HELD)`. Nothing is there for a pointer: no hover,
//! no help.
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
mod agents;
mod asks;
pub mod bar;
mod chat;
mod composer;
pub mod controls;
mod devices;
mod does;
mod drawn;
mod feed;
mod fields;
mod files;
mod first_run;
mod foot;
pub mod look;
mod network;
mod new_agent;
mod overview;
mod pairing;
mod paywall;
mod personal;
mod report;
mod review;
pub mod rows;
mod sandboxes;
mod secrets;
mod settings;
mod step;
#[cfg(test)]
mod stories;
mod terminal;
mod usage;
mod web;

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;

pub use agents::agent_menu;
use app_core::accounts::{AccountsView, LeavingQuestion, SignInOfferView};
use app_core::approvals::Typed;
use app_core::card::CardView;
use app_core::devices::{AskView, PairingView, ReplaceView, UnpairQuestion};
use app_core::files::FilesOf;
use app_core::fleet::NoAgents;
use app_core::kit::ChatId;
use app_core::reports::{OpenReport, ReportView};
use app_core::review::{ReviewAct, ReviewPageView};
use app_core::sandboxes::SandboxSheet;
use app_core::secrets::{SecretSheet, SecretsPage};
use app_core::usage::RedeemQuestion;
use app_core::{Act, ByteKey, ChatPane, FieldId, Tool};
use app_phone::{PhonePage, PhonePlace, PhoneScreen, SheetKind, Tab};
pub use chat::chat;
pub use composer::message_box;
pub use does::Do;
pub use drawn::{Drawn, Film, Kept, Made, Still, Work, read_picture};
pub use fields::{Hosts, OVERVIEW_TAB, Written, number, written};
use gui::color::Shade;
use gui::el::{El, Offer, column, layers};
use gui::window::Around;
pub use look::{Look, System, code_at, theme};
use ui_parts::feed::leads;
pub use ui_parts::said::Now;
use ui_parts::said::offer;
pub use web::WebNow;

/// What the app gives a page beside the core's value.
pub struct FromApp<'a> {
    pub around: &'a Around,
    /// What the place stands on ([`ground`]).
    pub ground: Shade,
    pub look: &'a Rc<Look>,
    pub now: &'a Now,
    pub drawn: &'a Drawn,
    pub kept: &'a Kept,
    /// The person asked for the search of the list of agents, from the
    /// system's bar, and has not ended it ([`Do::EndSearch`]).
    pub searching: bool,
    /// What goes with the message is being picked ([`Do::Attach`]).
    pub attaching: bool,
    /// What the person has unfolded there, by its name ([`Do::Fold`]). It is
    /// forgotten with the view.
    pub unfolded: &'a BTreeSet<String>,
    /// A keyboard of keys is connected, which types where the phone's own
    /// would.
    pub attached: bool,
    /// Two fingers are setting how large code is ([`takes_pinch`]).
    pub pinching: bool,
    /// The web page in this place, where it is one ([`Hosts::Web`]).
    pub web: WebNow,
}

/// What a place stands on. A sheet is raised: in the dark nothing else tells
/// it from the page under it.
pub fn ground(place: &PhonePlace) -> Shade {
    match place {
        PhonePlace::Sheet(_) => look::RAISED,
        _ => look::GROUND,
    }
}

/// What stands in a place and its fields, where that is drawn here and is on
/// the phone now. The `around` of a sheet is its own.
pub fn page(
    screen: &PhoneScreen,
    place: &PhonePlace,
    app: &FromApp,
) -> Option<(El<Do>, Vec<Written>)> {
    if !has(screen, place) {
        return None;
    }
    let (page, fields) = match place {
        PhonePlace::Tab(tab) => on_tab(screen, *tab, app),
        PhonePlace::Device(host) => {
            let page = devices::device_page(screen.pages.devices.as_ref()?, host, app)?;
            Some((page, Vec::new()))
        }
        PhonePlace::Card(id) => overview::card(screen, id, app).map(|card| (card, Vec::new())),
        PhonePlace::Page(page) => on_stack(screen, page, app),
        PhonePlace::Sheet(_) => in_sheet(screen).map(|what| {
            let (what, fields) = sheet(screen, what, app);
            (column([what.grow_down()]).fill(app.ground), fields)
        }),
    }?;
    // Over all there is, and so in the one view that nothing covers.
    let is_sheet = matches!(place, PhonePlace::Sheet(_));
    let covered = !is_sheet && in_sheet(screen).is_some();
    let on_top = is_sheet || *place == on_top(screen);
    let page = match &screen.pages.report {
        Some(ReportView::Offered { take, no }) if on_top && !covered => {
            layers([page, report::offered(take, no, app)])
        }
        _ => page,
    };
    Some((page, fields))
}

/// Whether the screen has what stands in a place now. Where it has not, the
/// place is out of sight or on its way out, and is left as it last was.
pub fn has(screen: &PhoneScreen, place: &PhonePlace) -> bool {
    match place {
        PhonePlace::Tab(Tab::Agents) => screen.pages.fleet.is_some(),
        PhonePlace::Tab(Tab::Devices) => screen.pages.devices.is_some(),
        _ => draws(screen, place),
    }
}

/// Whether the screen has such a place at all.
pub fn draws(screen: &PhoneScreen, place: &PhonePlace) -> bool {
    match place {
        PhonePlace::Tab(_) => true,
        PhonePlace::Device(host) => {
            let devices = screen.pages.devices.as_ref();
            devices.is_some_and(|devices| devices.open.as_ref() == Some(host))
        }
        PhonePlace::Card(id) => {
            let chat = screen.chats.get(id);
            chat.is_some_and(|chat| chat.card.is_some())
        }
        PhonePlace::Page(page) => {
            let pages = &screen.pages;
            let drawn = match page {
                PhonePage::Chat(_)
                | PhonePage::Message(_)
                | PhonePage::NewAgent
                | PhonePage::DeviceFiles(..)
                | PhonePage::Settled
                | PhonePage::Settings => true,
                PhonePage::Tool(_, tool) => !matches!(tool, Tool::Card | Tool::Files),
                PhonePage::Sandboxes => pages.sandboxes.is_some(),
                PhonePage::OverSandboxes => (pages.sandboxes.as_ref()).is_some_and(|page| {
                    page.personal_page.is_some() || page.repository_page.is_some()
                }),
                PhonePage::Secrets => pages.secrets.is_some(),
                PhonePage::Usage => pages.usage.is_some(),
                PhonePage::UsageAccount => pages
                    .usage
                    .as_ref()
                    .is_some_and(|usage| usage.open.is_some()),
                PhonePage::Pro => pages.pro.is_some(),
            };
            drawn && screen.frame.stack.iter().any(|it| it.page == *page)
        }
        PhonePlace::Sheet(id) => sheet_now(screen).is_some_and(|sheet| sheet.id == *id),
    }
}

fn on_tab(screen: &PhoneScreen, tab: Tab, app: &FromApp) -> Option<(El<Do>, Vec<Written>)> {
    let pages = &screen.pages;
    let (devices, network) = (pages.devices.as_ref(), pages.network.as_ref());
    let nothing = pages.fleet.as_ref().and_then(|fleet| fleet.nothing);
    match tab {
        Tab::Devices => Some((devices::devices(devices?, network, app), Vec::new())),
        Tab::Agents if nothing == Some(NoAgents::None { paired: false }) => {
            Some((first_run::first_run(screen, app), Vec::new()))
        }
        Tab::Agents => Some((agents::agents(screen, app), agents::written(screen, app))),
    }
}

fn on_stack(
    screen: &PhoneScreen,
    page: &PhonePage,
    app: &FromApp,
) -> Option<(El<Do>, Vec<Written>)> {
    if let PhonePage::Tool(id, tool) = page
        && let Some(chat) = screen.chats.get(id)
        && let files = screen.files.get(&FilesOf::Agent(id.clone()))
        && let Some(wait) = chat.instead_of(tool, files)
    {
        return Some((sandboxes::sandbox_wait(wait, app), Vec::new()));
    }
    match page {
        PhonePage::Chat(id) | PhonePage::Message(id) => {
            let keys = screen.frame.keys.as_ref().filter(|keys| {
                let top = screen.frame.stack.last();
                let here = top.is_some_and(|top| top.id == keys.page && top.page == *page);
                here && keys.field == FieldId::Message(id.clone())
            });
            let keys = keys.map(|keys| keys.ask);
            let page = chat(screen, id, keys, app);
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
        PhonePage::Tool(id, Tool::Terminal(view)) => {
            Some((terminal::terminal(screen, id, *view, app), Vec::new()))
        }
        PhonePage::Tool(id, Tool::Page(page)) => Some((
            web::web(screen, id, *page, app),
            web::written(screen, id, *page),
        )),
        PhonePage::Tool(_, Tool::Card | Tool::Files) => None,
        PhonePage::Settled => Some((agents::settled(screen, app), Vec::new())),
        PhonePage::Settings => Some((settings_of(screen, app), Vec::new())),
        PhonePage::Sandboxes => {
            let page = screen.pages.sandboxes.as_ref()?;
            Some((sandboxes::sandboxes(page, app), Vec::new()))
        }
        PhonePage::OverSandboxes => {
            let page = screen.pages.sandboxes.as_ref()?;
            let over = match (&page.personal_page, &page.repository_page) {
                (Some(page), _) => personal::personal(page, app),
                (None, page) => sandboxes::of_repository(page.as_ref()?, app),
            };
            Some((over, Vec::new()))
        }
        PhonePage::Secrets => {
            let page = screen.pages.secrets.as_ref()?;
            Some((secrets::secrets(page, app), Vec::new()))
        }
        PhonePage::Usage => Some((usage::usage(screen.pages.usage.as_ref()?, app), Vec::new())),
        PhonePage::UsageAccount => {
            let usage = screen.pages.usage.as_ref()?;
            Some((usage::account(usage, usage.open.as_ref()?, app), Vec::new()))
        }
        PhonePage::Pro => Some((
            paywall::paywall(screen.pages.pro.as_ref()?, app),
            Vec::new(),
        )),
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

/// What a page has beside its fields that is the app's to put there, by the
/// place it is in.
pub fn hosts(place: &PhonePlace) -> Option<Hosts> {
    match place {
        PhonePlace::Page(PhonePage::Tool(id, Tool::Terminal(view))) => {
            Some(Hosts::Keys(id.clone(), *view))
        }
        PhonePlace::Page(PhonePage::Tool(id, Tool::Page(page))) => {
            Some(Hosts::Web(id.clone(), *page))
        }
        _ => None,
    }
}

/// Whether two fingers set how large the code on it is.
pub fn takes_pinch(place: &PhonePlace) -> bool {
    matches!(
        place,
        PhonePlace::Page(
            PhonePage::Tool(_, Tool::Terminal(_) | Tool::File(_) | Tool::Review)
                | PhonePage::DeviceFiles(_, Tool::File(_))
        )
    )
}

/// What a sheet can hold.
enum InSheet<'a> {
    Report(&'a ReportView, &'a OpenReport),
    /// An account another device offers this one.
    Offer(&'a SignInOfferView),
    /// Another device asks to pair.
    Ask(&'a AskView),
    /// A command in a terminal waits to be given a key.
    Typed(&'a Typed),
    Pairing(&'a PairingView),
    Unpair(&'a UnpairQuestion),
    /// What a lost device had, to be replaced.
    Replace(&'a ReplaceView),
    /// Something about sandboxes, for the account of this profile.
    Sandbox(&'a ByteKey, &'a SandboxSheet),
    Secret(&'a SecretsPage, &'a SecretSheet),
    Leaving(&'a LeavingQuestion),
    Redeem(&'a RedeemQuestion),
    NewAgent,
    Settings,
    Accounts(&'a AccountsView),
    /// What an agent runs on, from its chat.
    RunsOn(&'a ChatPane, &'a CardView),
    /// What a review is of, to go to any of it.
    Map(&'a ChatId, &'a ReviewPageView),
}

/// What there is to answer first, and else what was opened. There is one at
/// a time.
fn in_sheet(screen: &PhoneScreen) -> Option<InSheet<'_>> {
    let pages = &screen.pages;
    if let Some(view @ ReportView::Open(open)) = &pages.report {
        return Some(InSheet::Report(view, open));
    }
    let offer = pages.account.as_ref().and_then(|it| it.offer.as_ref());
    let devices = pages.devices.as_ref();
    let (accounts, usage) = (pages.accounts.as_ref(), pages.usage.as_ref());
    let asked = (pages.devices_around.asks.first().map(InSheet::Ask))
        .or_else(|| pages.typed.as_ref().map(InSheet::Typed))
        .or_else(|| Some(InSheet::Pairing(devices?.pairing.as_ref()?)))
        .or_else(|| Some(InSheet::Unpair(devices?.unpair.as_ref()?)))
        .or_else(|| Some(InSheet::Replace(devices?.replace.as_ref()?)))
        .or_else(|| {
            let sheet = pages.sandboxes_around.sheet.as_ref()?;
            Some(InSheet::Sandbox(
                &pages.account.as_ref()?.account.profile,
                sheet,
            ))
        })
        .or_else(|| {
            let page = pages.secrets.as_ref()?;
            Some(InSheet::Secret(page, page.sheet.as_ref()?))
        })
        .or_else(|| Some(InSheet::Leaving(accounts?.question.as_ref()?)))
        .or_else(|| Some(InSheet::Redeem(usage?.question.as_ref()?)))
        // An offer waits for what the person is in the middle of. A device
        // just paired is taken to have no account until it says it has one,
        // so one ahead of the pairing would come and go again.
        .or_else(|| offer.filter(|_| screen.frame.offer).map(InSheet::Offer));
    if asked.is_some() {
        return asked;
    }
    if let Some(sheet) = &screen.frame.sheet {
        return match sheet.kind {
            SheetKind::NewAgent => Some(InSheet::NewAgent),
            SheetKind::Settings => Some(InSheet::Settings),
            SheetKind::Accounts => accounts.map(InSheet::Accounts),
        };
    }
    let page = screen.frame.stack.last()?;
    if let PhonePage::Tool(id, Tool::Review) = &page.page {
        return Some(InSheet::Map(id, review::mapped(screen, id)?));
    }
    let (PhonePage::Chat(id) | PhonePage::Message(id)) = &page.page else {
        return None;
    };
    let chat = screen.chats.get(id)?;
    let card = chat.card.as_ref().filter(|it| it.picking.is_some())?;
    Some(InSheet::RunsOn(chat, card))
}

/// What the app has to know of a sheet to put one up.
pub struct SheetNow {
    /// Its number in [`PhonePlace::Sheet`]. Another's is another sheet, which
    /// comes up as this one goes.
    pub id: u64,
    /// What pulling it down does, or going back; hidden where only what is on
    /// it answers it.
    pub shuts: Offer<Do>,
    /// It takes all the height there is: what it holds, or opens, is a list
    /// or a picture of the screen, which have none of their own.
    pub tall: bool,
}

/// The sheet there is to be over everything, if there is one.
pub fn sheet_now(screen: &PhoneScreen) -> Option<SheetNow> {
    let what = in_sheet(screen)?;
    let mut id = DefaultHasher::new();
    std::mem::discriminant(&what).hash(&mut id);
    match &what {
        InSheet::Ask(ask) => ask.token.hash(&mut id),
        InSheet::Typed(it) => it.place.hash(&mut id),
        InSheet::NewAgent | InSheet::Settings | InSheet::Accounts(_) => {
            screen.frame.sheet.as_ref()?.id.hash(&mut id);
        }
        _ => {}
    }
    Some(SheetNow {
        id: id.finish(),
        shuts: shuts(screen, &what),
        tall: matches!(
            what,
            InSheet::Report(..) | InSheet::Map(..) | InSheet::NewAgent
        ),
    })
}

fn sheet(screen: &PhoneScreen, what: InSheet, app: &FromApp) -> (El<Do>, Vec<Written>) {
    let page = match what {
        InSheet::Report(view, open) => return (report::report(open, app), report::written(view)),
        InSheet::Leaving(question) => {
            return (
                accounts::leaving(question, app),
                accounts::written(question),
            );
        }
        InSheet::Map(id, page) => return review::map(screen, id, page, app),
        InSheet::NewAgent => {
            return (
                new_agent::new_agent(screen, app),
                new_agent::written(screen),
            );
        }
        InSheet::Offer(offer) => accounts::offered(offer, app),
        InSheet::Ask(ask) => pairing::ask(ask, app),
        InSheet::Typed(it) => {
            let leads = leads(&it.place, &None);
            let card = asks::in_sheet(app, &it.place, &it.asks, leads);
            return (card, fields::asked(&it.place, &it.asks));
        }
        InSheet::Pairing(pairing) => pairing::pairing(pairing, app),
        InSheet::Unpair(question) => devices::unpairing(question, app),
        InSheet::Replace(it) => sandboxes::replaces(it, app),
        InSheet::Secret(page, it) => {
            return (secrets::asks(page, it, app), secrets::written(page, it));
        }
        InSheet::Sandbox(profile, it) => {
            return (
                sandboxes::asks(profile, it, app),
                sandboxes::written(profile, it),
            );
        }
        InSheet::Redeem(question) => usage::redeem(question, app),
        InSheet::Settings => settings_of(screen, app),
        InSheet::Accounts(accounts) => accounts::switcher(accounts, screen, app),
        InSheet::RunsOn(chat, card) => overview::settings(chat, card, app),
    };
    (page, Vec::new())
}

fn shuts(screen: &PhoneScreen, what: &InSheet) -> Offer<Do> {
    match what {
        InSheet::Report(_, open) => offer(&open.close),
        InSheet::Offer(_) | InSheet::Ask(_) | InSheet::Typed(_) => Offer::Hidden,
        InSheet::Pairing(pairing) => offer(&pairing.put_away),
        InSheet::Unpair(question) => offer(&question.cancel),
        InSheet::Replace(it) => offer(&it.done),
        InSheet::Sandbox(_, it) => offer(&it.put_away.act),
        InSheet::Secret(_, it) => offer(&it.put_away.act),
        InSheet::Leaving(
            LeavingQuestion::Remove { cancel, .. }
            | LeavingQuestion::Delete { cancel, .. }
            | LeavingQuestion::Renews { cancel, .. },
        ) => offer(cancel),
        InSheet::Redeem(question) => offer(&question.no),
        InSheet::NewAgent | InSheet::Settings | InSheet::Accounts(_) => {
            let sheet = screen.frame.sheet.as_ref();
            sheet.map_or(Offer::Hidden, |sheet| agents::from_frame(&sheet.put_away))
        }
        InSheet::RunsOn(_, card) => offer(&card.stop_picking),
        InSheet::Map(id, _) => {
            Offer::Ready(Act::Review((*id).clone(), ReviewAct::Map(false)).into())
        }
    }
}

/// What the phone shows now, beneath any sheet.
pub fn on_top(screen: &PhoneScreen) -> PhonePlace {
    match screen.frame.stack.last() {
        Some(top) => PhonePlace::Page(top.page.clone()),
        None => PhonePlace::Tab(screen.frame.tab),
    }
}

/// The card that belongs to what is on show, open or not.
pub fn card_on_top(screen: &PhoneScreen) -> Option<PhonePlace> {
    let (PhonePage::Chat(id) | PhonePage::Message(id)) = &screen.frame.stack.last()?.page else {
        return None;
    };
    Some(PhonePlace::Card(id.clone())).filter(|card| has(screen, card))
}

/// How long a place stands as it is though nothing happens: a clock on it
/// says something else then. Nothing where it has none.
pub fn stands_for(screen: &PhoneScreen, place: &PhonePlace, now_ms: i64) -> Option<Duration> {
    match place {
        PhonePlace::Page(PhonePage::Chat(id) | PhonePage::Message(id)) => {
            chat::stands_for(screen, id, now_ms)
        }
        PhonePlace::Page(PhonePage::Tool(id, _)) => {
            let wait = screen.chats.get(id)?.sandbox_wait.as_ref()?;
            let more = ui_parts::around::activity_stands_for(wait.starting.as_ref()?, now_ms)?;
            Some(Duration::from_millis(more.unsigned_abs()))
        }
        PhonePlace::Card(id) => overview::stands_for(screen, id, now_ms),
        _ => None,
    }
}

/// What the device the person holds is called.
const HERE: &str = "this phone";
