//! What stands round a web page beside its chat, one its agent's device
//! serves or an `.html` file there: where it is, what is to be said of it,
//! and in its place why it did not load. The page is the system's.

use app_core::kit::{ChatId, KeysTarget};
use app_core::previews::{PageKind, PageProblem, PageView};
use app_core::{FieldId, Offer as Offered};
use app_phone::PhoneScreen;
use gui::brush::Drawing;
use gui::el::{
    Align, El, Link, Offer, column, hosted, layers, mark, maybe, nothing, rich, row, words,
};
use gui::text::span;
use ui_parts::look::SEMIBOLD;
use ui_parts::said::offer;
use ui_parts::{icons, middle, page as say};

use crate::composer::device;
use crate::controls::{Tone, button, cross};
use crate::does::Do;
use crate::fields::{Hosts, Written, number};
use crate::look::*;
use crate::rows::centred;
use crate::{FromApp, HERE};

/// How the web page on show stands, as only the app's web view knows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WebNow {
    /// What the page calls itself, where the app says it.
    pub title: Option<String>,
    pub back: bool,
    pub forward: bool,
    /// How much of a load under way is done, to 1.
    pub loading: Option<f32>,
}

/// The least that is seen of a load.
const BEGUN: f32 = 0.08;

fn view<'a>(screen: &'a PhoneScreen, id: &ChatId, page: u64) -> Option<(&'a PageView, &'a str)> {
    let chat = screen.chats.get(id)?;
    let previews = chat.previews.as_ref()?;
    let page = previews.pages.iter().find(|it| it.id == page)?;
    let device = match &page.kind {
        PageKind::Preview { device, .. } => device,
        PageKind::File { .. } => previews.device.as_deref().unwrap_or(device(chat)),
    };
    Some((page, device))
}

pub fn web(screen: &PhoneScreen, id: &ChatId, page: u64, app: &FromApp) -> El<Do> {
    let look = app.look;
    let Some((view, device)) = view(screen, id, page) else {
        return nothing();
    };
    let mut loads = false;
    let shown = match &view.failure {
        Some(why) => {
            let (title, detail) = say::problem(why, device, HERE);
            let again = button(look, "Try Again", Tone::Beside, offer(&view.reload));
            instead(look, icon(why), &title, &detail, again)
        }
        None if view.go.is_none() && matches!(view.kind, PageKind::Preview { .. }) => {
            let (title, detail) = say::blank(device);
            instead(look, icons::GLOBE, &title, &detail, served(look, view))
        }
        None => {
            loads = true;
            hosted(Hosts::Web(id.clone(), page).number()).name("Page")
        }
    };
    let [top, right, bottom, left] = app.around.clear();
    let up = app.around.phone.keyboard > 0.0;
    let foot = match look.system {
        System::Android if !up => turns(look, view, &app.web, bottom),
        _ => nothing(),
    };
    // An iPhone's web view keeps its words clear of the foot of the screen
    // and of the keyboard itself, and is seen behind both.
    let under_all = loads && look.system == System::Iphone;
    let bottom = if foot.is_nothing() && !under_all {
        bottom
    } else {
        0.0
    };
    column([
        address(look, id, view),
        under_way(look, app.web.loading),
        notice(look, view, device),
        shown.grow_down(),
        foot,
    ])
    .pads([top, right, bottom, left])
    .grow_down()
}

/// The field it is told in where to go.
pub fn written(screen: &PhoneScreen, id: &ChatId, page: u64) -> Vec<Written> {
    let written = view(screen, id, page).map(|(view, _)| {
        let field = FieldId::Address(id.clone(), page);
        Written::new(field, view.typed.clone(), say::ADDRESS)
    });
    written.into_iter().collect()
}

fn address(look: &Look, id: &ChatId, view: &PageView) -> El<Do> {
    let field = hosted(number(&FieldId::Address(id.clone(), view.id)));
    let field = field.least(0.0, look.grown(22.0)).name("Address").grow();
    let bar = row([mark(icons::GLOBE, look.grown(15.0), FAINT).stiff(), field]);
    let bar = bar
        .gap(8.0)
        .least(0.0, look.grown(40.0))
        .pad_xy(12.0, 6.0)
        .fill(SUNKEN)
        .round(CONTROL)
        .leads_to_field();
    let keys = KeysTarget::Address(id.clone(), view.id);
    // While it is written in, the core does not put back where the page is.
    column([bar])
        .has_keys(Do::KeysAt(Some(keys)))
        .pad_xy(MARGIN, 8.0)
}

/// How far a load is, over the line under where it is. It takes the same
/// room with none.
fn under_way(look: &Look, loading: Option<f32>) -> El<Do> {
    let line = column([]).height(look.hair).fill(LINE).level(Align::Start);
    let done = maybe(loading.filter(|done| *done < 1.0), |done| {
        let done = done.max(BEGUN);
        gui::el::by_hand([column([]).fill(ACCENT)], move |room| {
            room.put(0, gui::geom::rect(0.0, 0.0, room.width * done, 2.0));
            2.0
        })
        .name("Loading")
        .grow()
    });
    layers([line, done]).height(2.0)
}

/// That the page called this phone, or that it was loaded again.
fn notice(look: &Look, view: &PageView, device: &str) -> El<Do> {
    let plain = |said: String| words(span(said, look.detail, INK));
    let said = match (&view.mistyped, &view.notice) {
        (Some(typed), _) => plain(say::mistyped(typed)),
        (None, Some(address)) => {
            let said = say::called(address, device, view.here, HERE);
            let more = span(say::LEARN_MORE, look.detail, ACCENT).link(0);
            rich([span(format!("{said} "), look.detail, INK), more]).links([Link {
                press: Offer::Ready(Do::Open(say::GUIDE.to_owned())),
                help: String::new(),
                menu: Vec::new(),
            }])
        }
        (None, None) if view.reloaded => plain(say::reloaded(device)),
        (None, None) => return nothing(),
    };
    row([
        said.pad_xy(0.0, 8.0).grow(),
        cross(look, "Dismiss", offer(&view.dismiss)).level(Align::Start),
    ])
    .gap(8.0)
    .pads([0.0, 8.0, 0.0, MARGIN])
    .fill(SUNKEN)
}

/// What a program in a terminal of the chat says it serves.
fn served(look: &Look, view: &PageView) -> El<Do> {
    let rows = view.served.iter().map(|it| {
        let said = words(span(it.address.clone(), look.body, INK)).cut_middle();
        row([mark(icons::GLOBE, look.grown(16.0), MUTED).stiff(), said])
            .gap(8.0)
            .least(0.0, look.grown(44.0))
            .pad_xy(16.0, 0.0)
            .border(look.hair, LINE)
            .round(CONTROL)
            .held(HELD)
            .id(&it.address)
            .name(format!("Open {}", it.address))
            .press(offer(&it.open))
    });
    column(rows.collect::<Vec<_>>()).gap(8.0)
}

fn icon(why: &PageProblem) -> Drawing {
    match why {
        PageProblem::NothingListening { .. } => icons::SERVER,
        PageProblem::Unreachable => icons::OFFLINE,
        PageProblem::PlanLapsed => icons::CLOUD,
        PageProblem::NotTheDevice { .. } => icons::SHIELD_ALERT,
        PageProblem::Refused { .. }
        | PageProblem::NotLoaded { .. }
        | PageProblem::Stopped
        | PageProblem::NoProxy { .. } => icons::TRIANGLE_ALERT,
    }
}

/// In the middle of where the page would be, and scrolled where there is no
/// room for it.
fn instead(look: &Look, icon: Drawing, title: &str, detail: &str, does: El<Do>) -> El<Do> {
    let all = column([
        mark(icon, look.grown(30.0), FAINT).side(Align::Middle),
        centred(title, look.body.weight(SEMIBOLD), INK),
        centred(detail, look.detail, MUTED),
        column([does])
            .pads([4.0, 0.0, 0.0, 0.0])
            .side(Align::Middle),
    ]);
    let all = all.gap(8.0).pad_xy(2.0 * MARGIN, 24.0);
    match look.stacks() {
        true => gui::el::scroll("instead", all),
        false => middle(all),
    }
}

/// To the page it was on before, or forward again.
pub fn turn(now: &WebNow, forward: bool) -> Offer<Do> {
    let (ready, why) = match forward {
        false => (now.back, say::NO_BACK),
        true => (now.forward, say::NO_FORWARD),
    };
    match ready {
        true => Offer::Ready(Do::Web { forward }),
        false => Offer::Off(why.to_owned()),
    }
}

/// Back and forward among the pages it was on, and once more, where the thumb
/// is.
fn turns(look: &Look, view: &PageView, now: &WebNow, bottom: f32) -> El<Do> {
    let reload = match &view.reload {
        Offered::Hidden => Offer::Off(say::NOTHING_TO_RELOAD.to_owned()),
        reload => offer(reload),
    };
    let one = |icon, name: &str, does: Offer<Do>| {
        let ink = if does.ready().is_some() { INK } else { FAINT };
        let button = middle(mark(icon, 24.0, ink)).size(48.0, 48.0).round(24.0);
        middle(button.held(HELD).name(name).press(does)).grow()
    };
    let bar = row([
        one(icons::ARROW_LEFT, "Back", turn(now, false)),
        one(icons::ARROW_RIGHT, "Forward", turn(now, true)),
        one(icons::REFRESH_CW, "Reload", reload),
    ]);
    let line = column([]).height(look.hair).fill(LINE);
    column([line, bar.pad_xy(8.0, 4.0)])
        .pads([0.0, 0.0, bottom, 0.0])
        .fill(RAISED)
}
