//! A page beside a chat: one the agent's device serves, where `localhost`
//! means that device, or an `.html` file it wrote. Around the page's own
//! place are where it is, what is to be said of it, and in its stead why it
//! did not load.

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use app_core::kit::{ChatId, KeysTarget, KeysWanted};
use app_core::previews::{PageKind, PageProblem, PageView, PreviewsAct};
use app_core::{Act, Offer as Offered};
use gui::brush::Drawing;
use gui::el::{
    Align, El, Item, Link, Offer, column, layers, mark, maybe, nothing, rich, row, words,
};
use gui::text::span;
use gui::window::Key;

use super::{Of, menu_button};
use crate::controls::{Controls, Tone, button, icon_button, line_across, refresh_button, typed_in};
use crate::fields::line_field;
use crate::theme::*;
use crate::words::devices::here;
use crate::words::{offer, page as say};
use crate::{Do, icons, middle};

/// The web pages open in the app, by whose they are and their numbers there.
pub type Pages = HashMap<(ChatId, u64), PageNow>;

/// How a page stands, as only what draws it knows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageNow {
    /// The window's number for it.
    pub number: u64,
    pub back: bool,
    pub forward: bool,
    /// How much of a load under way is done, to 1.
    pub loading: Option<f32>,
    /// What the page calls itself, if anything.
    pub title: String,
}

/// The least that is seen of a load.
const BEGUN: f32 = 0.08;

/// What a page is drawn from.
struct Look<'a> {
    chat: &'a ChatId,
    page: &'a PageView,
    /// None until there is something to draw.
    now: Option<&'a PageNow>,
    /// Whose pages the chat's are.
    device: Option<&'a str>,
    keys: Option<&'a KeysWanted>,
    width: f32,
    mac: bool,
}

impl Look<'_> {
    fn device(&self) -> &str {
        match &self.page.kind {
            PageKind::Preview { device, .. } => device,
            PageKind::File { .. } => self.device.unwrap_or("its device"),
        }
    }
}

pub(super) fn page(of: &Of<'_>, id: u64) -> El<Do> {
    maybe(of.chat.previews.as_ref(), |previews| {
        maybe(previews.pages.iter().find(|page| page.id == id), |page| {
            pane(&Look {
                chat: of.id,
                page,
                now: of.pages.get(&(of.id.clone(), id)),
                device: previews.device.as_deref(),
                keys: of.desk.pages.keys.as_ref(),
                width: of.width,
                mac: of.mac,
            })
        })
    })
}

fn pane(look: &Look<'_>) -> El<Do> {
    let page = look.page;
    let shown = match &page.failure {
        Some(why) => {
            let (title, detail) = say::problem(why, look.device(), here(look.mac));
            let again = match page.reload {
                Offered::Hidden => nothing(),
                _ => column([button("Try Again", Tone::Primary, offer(&page.reload))])
                    .pads([6.0, 0.0, 0.0, 0.0])
                    .side(Align::Middle),
            };
            instead(icon(why), title, detail, again)
        }
        None if page.go.is_none() && matches!(page.kind, PageKind::Preview { .. }) => {
            let (title, detail) = say::blank(look.device());
            instead(icons::GLOBE, title, detail, served(page))
        }
        None => maybe(look.now, |now| {
            let at = KeysTarget::Page(look.chat.clone(), page.id);
            typed_in(gui::el::page(now.number), at, look.keys).name("Page")
        }),
    };
    column([bar(look), under_way(look), notice(look), shown.grow_down()]).grow_down()
}

fn bar(look: &Look<'_>) -> El<Do> {
    let page = look.page;
    let turn = |ready: Option<u64>, does: fn(u64) -> Do, why: &str| match ready {
        Some(number) => Offer::Ready(does(number)),
        None => Offer::Off(why.to_owned()),
    };
    let back = look.now.filter(|now| now.back).map(|now| now.number);
    let forward = look.now.filter(|now| now.forward).map(|now| now.number);
    let reload = match offer(&page.reload) {
        Offer::Hidden => Offer::Off(say::NOTHING_TO_RELOAD.to_owned()),
        reload => reload,
    };
    let copy = Item::Do {
        name: "Copy Address".to_owned(),
        offer: offer(&page.copy_address),
        ticked: false,
        shortcut: None,
    };
    let again = Item::Do {
        name: "Reload".to_owned(),
        offer: offer(&page.reload),
        ticked: false,
        shortcut: None,
    };
    row([
        icon_button(
            icons::CHEVRON_LEFT,
            "Back",
            "",
            turn(back, Do::Back, say::NO_BACK),
        ),
        icon_button(
            icons::CHEVRON_RIGHT,
            "Forward",
            "",
            turn(forward, Do::Forward, say::NO_FORWARD),
        ),
        refresh_button("Reload", reload),
        layers([address(look)]).grow().pad_xy(6.0, 0.0),
        menu_button(icons::ELLIPSIS, "More", vec![copy, again]),
    ])
    .gap(2.0)
    .height(38.0)
    .pad_xy(6.0, 0.0)
}

fn address(look: &Look<'_>) -> El<Do> {
    let page = look.page;
    let (chat, id) = (look.chat.clone(), page.id);
    let typed = {
        let chat = chat.clone();
        move |edit| Act::Previews(chat.clone(), PreviewsAct::Type { page: id, edit })
    };
    let field = line_field(("address", &chat, id), &page.typed, BODY, typed)
        .placeholder(say::ADDRESS)
        .on(Key::Enter, offer(&page.visit).ready().cloned())
        .el([]);
    let at = KeysTarget::Address(chat, id);
    let field = typed_in(field, at, look.keys).name("Address").grow();
    let of = match &page.kind {
        PageKind::Preview { label, .. } if !label.is_empty() && *label != page.address => {
            words(span(label.clone(), SMALL, TERTIARY))
                .lines(1)
                .help(say::pages_of(label, look.device()))
        }
        _ => nothing(),
    };
    row([mark(icons::GLOBE, 13.0, TERTIARY).stiff(), field, of])
        .gap(6.0)
        .height(26.0)
        .pad_xy(8.0, 0.0)
        .fill(HOVER)
        .round(CONTROL)
}

/// How far a load is, over the line under the bar. It takes the same room
/// with none.
fn under_way(look: &Look<'_>) -> El<Do> {
    let loading = look.now.and_then(|now| now.loading);
    let done = maybe(loading, |done| {
        let wide = look.width * done.clamp(BEGUN, 1.0);
        row([column([]).size(wide, 2.0).fill(ACCENT)])
            .name("Loading")
            .grow()
    });
    layers([line_across(), done]).height(2.0)
}

/// That the page called this device, or that it was loaded again.
fn notice(look: &Look<'_>) -> El<Do> {
    let page = look.page;
    let said = match (&page.mistyped, &page.notice) {
        (Some(typed), _) => words(span(say::mistyped(typed), SMALL, TEXT)),
        (None, Some(address)) => {
            let said = say::called(address, look.device(), page.here, here(look.mac));
            let more = span(say::LEARN_MORE.to_owned(), SMALL, ACCENT).link(0);
            rich([span(format!("{said} "), SMALL, TEXT), more]).links([Link {
                press: Offer::Ready(Do::Open(say::GUIDE.to_owned())),
                help: String::new(),
                menu: Vec::new(),
            }])
        }
        (None, None) if page.reloaded => words(span(say::reloaded(look.device()), SMALL, TEXT)),
        (None, None) => return nothing(),
    };
    let away = middle(mark(icons::X, 12.0, SECONDARY))
        .size(18.0, 18.0)
        .stiff()
        .round(TAG)
        .name("Dismiss")
        .help("Dismiss")
        .pressable(offer(&page.dismiss));
    column([
        row([
            middle(mark(icons::TRIANGLE_ALERT, 13.0, CAUTION))
                .height(17.0)
                .stiff(),
            said.grow(),
            away,
        ])
        .cross(Align::Start)
        .gap(8.0)
        .pad_xy(12.0, 8.0),
        line_across(),
    ])
    .fill(CAUTION.alpha(26, 26))
}

/// What a program in a terminal of the chat says it serves.
fn served(page: &PageView) -> El<Do> {
    if page.served.is_empty() {
        return nothing();
    }
    let rows = page.served.iter().map(|it| {
        let name = format!("Open {}", it.address);
        let said = words(span(it.address.clone(), BODY, TEXT)).cut_middle();
        row([mark(icons::GLOBE, 14.0, SECONDARY).stiff(), said])
            .gap(8.0)
            .height(BUTTON)
            .pad_xy(12.0, 0.0)
            .most_width(300.0)
            .fill(CARD)
            .border(1.0, EDGE)
            .round(CONTROL)
            .hover(HOVER)
            .held(PRESSED)
            .id(&it.address)
            .name(name)
            .side(Align::Middle)
            .press(offer(&it.open))
    });
    column(rows).gap(6.0).pads([8.0, 0.0, 0.0, 0.0])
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

/// In the middle of where the page would be.
fn instead(icon: Drawing, title: String, detail: String, does: El<Do>) -> El<Do> {
    let said = |words: El<Do>| words.lines_stand(Align::Middle).side(Align::Middle);
    let all = column([
        mark(icon, 28.0, TERTIARY).side(Align::Middle),
        said(words(span(title, READING.weight(SEMIBOLD), TEXT))),
        said(words(span(detail, BODY, SECONDARY)).most_width(356.0)),
        does,
    ]);
    middle(all.gap(10.0).pad_xy(32.0, 0.0))
}
