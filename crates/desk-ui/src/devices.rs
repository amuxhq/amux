//! The list of devices beside the one looked at: those asking to pair, this
//! one, the paired, those ready to pair, and the ignored behind a press.

use app_core::DevicePlace;
use app_core::devices::{AskFailed, AskView, DeviceRow, DevicesView};
use app_desk::DeskScreen;
use gui::el::{Align, El, Item, Offer, column, mark, maybe, nothing, row, scroll, space, words};
use gui::text::span;
use gui::window::accesskit::Role;

use crate::controls::{
    Controls, SLIDE, Tone, cross_button, foot_row, icon_button, line_across, listed, small_button,
    waiting,
};
use crate::device_page::device_page;
use crate::drawing::{Scene, still_drawing};
use crate::forms::link;
use crate::pairing::{asked_others, number, pairing_page, waits_for};
use crate::theme::*;
use crate::tile::device_tile;
use crate::words::{Now, device, devices as said, here, notices, offer};
use crate::{Do, icons, middle};

/// Where shortcuts are made with Command the device is a Mac.
pub fn devices(desk: &DeskScreen, mac: bool, nearby: Nearby, now: &Now) -> El<Do> {
    let Some(list) = &desk.pages.devices else {
        return waiting("Loading devices");
    };
    let around = &desk.pages.devices_around;
    let of = |place: DevicePlace| list.rows.iter().filter(move |row| row.place == place);
    let some = |place| of(place).next().is_some();
    let rows = |place| of(place).map(|row| device_row(row, list, mac, now));
    let titled = |title: &'static str, place| {
        let title = words(span(title, CAPTION.weight(SEMIBOLD), TERTIARY)).lines(1);
        let title = column([title]).pads([16.0, 6.0, 6.0, 6.0]);
        let shown: Vec<_> = rows(place).collect();
        match shown.is_empty() {
            true => nothing(),
            false => column([title, column(shown).gap(2.0)]),
        }
    };
    let asks = around.asks.iter().map(|ask| below(ask_card(ask)));
    let failed = around.failed.iter().map(ask_failed);
    let here = some(DevicePlace::ThisDevice);
    let alone = here && !list.loading && !some(DevicePlace::Paired) && !some(DevicePlace::Ready);
    let ignored = maybe(Some(()).filter(|()| list.ignored_shown), |()| {
        titled("Ignored", DevicePlace::Ignored)
    });
    let shown = asks
        .chain(failed)
        .chain([
            below(column(rows(DevicePlace::ThisDevice))),
            match let_nearby_in(nearby) {
                offer if offer.is_nothing() => offer,
                offer => offer.pads([2.0, 10.0, 6.0, 10.0]),
            },
            maybe(list.loading.then_some("Loading devices"), |name| {
                waiting(name).height(80.0)
            }),
            titled("Paired", DevicePlace::Paired),
            titled("Ready to pair", DevicePlace::Ready),
            maybe(alone.then_some(()), |()| nobody()),
            ignored,
        ])
        .filter(|part| !part.is_nothing());
    let top = row([
        words(span("Devices", ROW.weight(MEDIUM), SECONDARY)).lines(1),
        space(),
        icon_button(icons::PLUS, "Add a device", "", offer(&list.add_device)),
    ])
    .height(BAR)
    .pads([0.0, 8.0, 0.0, 14.0]);
    column([
        top,
        scroll("devices", column(shown).gap(2.0).pads([0.0, 8.0, 8.0, 8.0])),
        foot(list),
    ])
    .grow_down()
    .name("Devices")
}

/// What this device's firewall does with nearby ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Nearby {
    #[default]
    LetIn,
    KeptOut,
    /// The person was asked to let them in, and they are kept out still.
    Refused,
}

/// Offers to let nearby devices in where they are kept out.
pub fn let_nearby_in(nearby: Nearby) -> El<Do> {
    if nearby == Nearby::LetIn {
        return nothing();
    }
    let line = |said| words(span(said, SMALL, SECONDARY)).lines(2);
    let refused = (nearby == Nearby::Refused).then_some("Nothing changed, so they still can’t.");
    column([
        row([
            line("Let nearby devices reach this PC").grow(),
            small_button("Allow…", Tone::Quiet, Offer::Ready(Do::LetNearbyIn)),
        ])
        .gap(10.0),
        maybe(refused, line),
    ])
    .gap(4.0)
}

/// A little apart from what is above it.
fn below(what: El<Do>) -> El<Do> {
    column([what]).pads([6.0, 0.0, 0.0, 0.0])
}

/// What is in the middle beside the list: the most pressing of what is
/// under way, else the device picked, else the ways to add one.
pub fn device_middle(desk: &DeskScreen, mac: bool, now: &Now) -> El<Do> {
    let Some(list) = &desk.pages.devices else {
        return nothing();
    };
    let open = list.open.as_ref();
    let open = open.and_then(|open| list.rows.iter().find(|row| row.host == *open));
    let shown = if let Some(pairing) = &list.pairing {
        pairing_page(pairing)
    } else if let Some(adding) = &list.adding {
        crate::add_device::adding_page(desk, adding, &list.profile)
    } else if let Some(row) = open {
        device_page(row, mac, now)
    } else if list.loading {
        nothing()
    } else {
        crate::add_device::add_page(desk, list)
    };
    column([problem(list), shown]).grow_down().grow()
}

/// What was done to the list and did not happen, until it is put away.
fn problem(list: &DevicesView) -> El<Do> {
    maybe(list.problem.as_ref(), |it| {
        let what = said::not_changed(it.change, &it.name);
        let said = format!("{what}: {}", notices::not_taken(&it.why));
        row([
            mark(icons::TRIANGLE_ALERT, 14.0, FAILURE),
            words(span(said, BODY, TEXT)).grow().selects(),
            cross_button("Dismiss", offer(&it.put_away)),
        ])
        .gap(8.0)
        .pads([6.0, 10.0, 6.0, 14.0])
        .fill(HOVER)
    })
}

fn device_row(row_of: &DeviceRow, list: &DevicesView, mac: bool, now: &Now) -> El<Do> {
    let status = said::status(row_of, here(mac), now);
    let present = said::present(row_of);
    let ink = if present { TEXT } else { TEXT.alpha(191, 191) };
    let name = device(&row_of.name).to_owned();
    let words_of = column([
        words(span(name.clone(), ROW.weight(MEDIUM), ink)).lines(1),
        words(span(status.clone(), SMALL, SECONDARY)).lines(1),
    ])
    .gap(2.0)
    .grow();
    // What there is to do about it is at hand where that is all it is for.
    let button = match row_of.place {
        DevicePlace::Ready => small_button("Pair", Tone::Quiet, offer(&row_of.pair)),
        DevicePlace::Ignored => small_button("Restore", Tone::Quiet, offer(&row_of.restore)),
        _ => nothing(),
    };
    let shown = row([
        device_tile(said::icon(row_of.platform), 28.0).fade(if present { 1.0 } else { 0.6 }),
        words_of,
        maybe(row_of.new.then_some(()), |()| {
            column([]).size(7.0, 7.0).round(3.5).fill(ACCENT).stiff()
        }),
        button,
    ])
    .gap(10.0)
    .height(54.0)
    .pad_xy(10.0, 0.0);
    let new = if row_of.new { ", New" } else { "" };
    listed(shown, list.open.as_ref() == Some(&row_of.host))
        .id(&row_of.host)
        .name(format!("{name}, {status}{new}"))
        .press(offer(&row_of.open))
        .second_menu(menu(row_of))
}

fn menu(row: &DeviceRow) -> Vec<Item<Do>> {
    let items = [
        ("Pair", &row.pair),
        ("Restore", &row.restore),
        ("Ignore", &row.ignore),
        ("Unpair…", &row.unpair),
        ("Remove", &row.remove),
    ];
    let items = items.into_iter().map(|(name, does)| (name, offer(does)));
    items
        .filter(|(_, does)| !matches!(does, Offer::Hidden))
        .map(|(name, offer)| Item::Do {
            name: name.to_owned(),
            offer,
            ticked: false,
            shortcut: None,
        })
        .collect()
}

/// Whatever else is open, a device that asks is answered here.
fn ask_card(ask: &AskView) -> El<Do> {
    let name = device(&ask.name);
    let title = format!("{name} wants to pair");
    let profile = maybe(ask.other_profile.as_ref(), |profile| {
        let said = format!("It asks your {profile} profile.");
        words(span(said, SMALL.weight(MEDIUM), TEXT))
    });
    let caution = format!(
        "Pair only if you just started this on {name} and it shows this number. It can then run \
         agents here as you."
    );
    let answers = match ask.waiting {
        true => waits_for(name),
        false => column([
            asked_others(&ask.others),
            row([
                small_button("They Match", Tone::Primary, offer(&ask.yes)),
                small_button("Not Now", Tone::Quiet, offer(&ask.no)),
                space(),
                link("Ignore", SMALL, offer(&ask.ignore)),
            ])
            .gap(6.0),
        ])
        .gap(10.0),
    };
    column([
        row([
            mark(said::icon(ask.platform), 16.0, TEXT),
            words(span(title.clone(), ROW.weight(SEMIBOLD), TEXT)).lines(2),
        ])
        .gap(8.0),
        number(&ask.number, NUMBER.sized(22.0)),
        column([profile, words(span(caution, SMALL, SECONDARY))]).gap(4.0),
        answers,
    ])
    .gap(10.0)
    .pad(12.0)
    .fill(RAISED)
    .border(1.0, EDGE)
    .round(CARD_CORNER)
    .id(&ask.token)
    .name(title)
    .role(Role::Group)
}

fn ask_failed(failed: &AskFailed) -> El<Do> {
    let said = said::ended(&failed.why, &failed.name);
    let away = middle(mark(icons::X, 12.0, SECONDARY))
        .size(18.0, 18.0)
        .round(TAG)
        .stiff()
        .name("Dismiss")
        .help("Dismiss")
        .pressable(offer(&failed.put_away));
    row([
        column([mark(icons::TRIANGLE_ALERT, 12.0, FAILURE)]).pads([2.0, 0.0, 0.0, 0.0]),
        words(span(said, SMALL, SECONDARY)).grow().selects(),
        away,
    ])
    .gap(8.0)
    .cross(Align::Start)
    .pad_xy(10.0, 6.0)
}

fn nobody() -> El<Do> {
    let said = words(span("Devices you pair show up here.", SMALL, TERTIARY));
    column([
        still_drawing(Scene::Welcome).side(Align::Middle),
        said.lines_stand(Align::Middle).side(Align::Middle),
    ])
    .gap(10.0)
    .pads([22.0, 9.0, 0.0, 9.0])
}

/// The ignored are out of the way until they are asked for.
fn foot(list: &DevicesView) -> El<Do> {
    let ignored = |row: &&DeviceRow| row.place == DevicePlace::Ignored;
    let count = list.rows.iter().filter(ignored).count();
    let does = offer(&list.show_ignored);
    if matches!(does, Offer::Hidden) {
        return nothing();
    }
    let stands = match list.ignored_shown {
        true => "Shown",
        false => "Hidden",
    };
    let shown = foot_row([
        mark(icons::BAN, 14.0, TERTIARY),
        words(span("Ignored", SMALL.weight(MEDIUM), SECONDARY)).lines(1),
        space(),
        words(span(count.to_string(), SMALL.even_digits(), TERTIARY)).lines(1),
    ])
    .name(format!("{count} ignored, {stands}"))
    .press(does);
    column([line_across(), column([shown]).pads([4.0, 8.0, 4.0, 8.0])]).comes_and_goes(SLIDE)
}
