//! The Devices tab: what is paired, what could be, what was ignored, and a
//! device's own page.

use app_core::devices::{DeviceRow, DeviceTool, DevicesView, UnpairQuestion};
use app_core::network::{NetworkView, Sight};
use app_core::sandboxes::CanRun;
use app_core::{ByteKey, DeviceLine, DevicePlace};
use app_phone::{PhoneIntent, PhonePage};
use gui::brush::Drawing;
use gui::el::{El, Item, Offer, column, mark, maybe, nothing, row, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::marks::provider_mark;
use ui_parts::said::{Now, device, facts, offer};
use ui_parts::{devices as said, icons};
use wire::Platform;

use crate::controls::{Tone, button, tick};
use crate::does::Do;
use crate::look::*;
use crate::network::unseen;
use crate::rows::*;
use crate::sandboxes::{acts, small, with_code};
use crate::{FromApp, HERE};

pub fn devices(view: &DevicesView, network: Option<&NetworkView>, app: &FromApp) -> El<Do> {
    // Android shows a device in the list's place. An iPhone slides its page
    // over the list, which is there under it all the while.
    match &view.open {
        Some(open) if app.look.system == System::Android => {
            device_page(view, open, app).unwrap_or_else(nothing)
        }
        _ => list(view, network, app),
    }
}

pub fn device_page(view: &DevicesView, host: &ByteKey, app: &FromApp) -> Option<El<Do>> {
    let shown = view.rows.iter().find(|row| row.host == *host)?;
    Some(about(shown, app))
}

fn list(view: &DevicesView, network: Option<&NetworkView>, app: &FromApp) -> El<Do> {
    let look = app.look;
    let of = |place| view.rows.iter().filter(move |row| row.place == place);
    let paired: Vec<_> = of(DevicePlace::Paired).collect();
    let ready: Vec<_> = of(DevicePlace::Ready).collect();
    let ignored: Vec<_> = of(DevicePlace::Ignored).collect();
    if paired.is_empty() && ready.is_empty() && ignored.is_empty() {
        let none = (!view.loading).then(|| none(look, network));
        return page(app, "devices", [none.unwrap_or_else(nothing)]);
    }
    let away = paired.iter().find(|row| row.line == DeviceLine::Away);
    let listed = |row: &&DeviceRow| listed(look, row, app.now);
    let ignored_rows = (!ignored.is_empty()).then(|| {
        let head = ignored_head(look, view, ignored.len());
        let under = view.ignored_shown.then(|| ignored.iter().map(listed));
        let rows = std::iter::once(head).chain(under.into_iter().flatten());
        group(look, AFTER_LEAD, rows)
    });
    let parts = [
        maybe(unseen(look, network, false), |unseen| margin([unseen])),
        maybe(away, |row| callout(look, row)),
        group(look, AFTER_LEAD, paired.iter().map(listed)),
        maybe((!ready.is_empty()).then_some(()), |()| {
            let rows = group(look, AFTER_LEAD, ready.iter().map(listed));
            column([header(look, "Ready to pair"), rows]).gap(6.0)
        }),
        maybe(ignored_rows, |rows| rows),
    ];
    page(app, "devices", parts)
}

/// Nothing is listed at all.
fn none(look: &Look, network: Option<&NetworkView>) -> El<Do> {
    let blocked = network.is_some_and(|network| {
        matches!(
            network.sight,
            Sight::Refused { .. } | Sight::NoNetwork { .. } | Sight::Failed { .. }
        )
    });
    let how = "Open amux on a device on this network to pair it, or scan the code it shows with the \
               Camera app.";
    let found = column([
        words(span("No devices yet", look.title, INK)).role(Role::Heading),
        words(span(
            "A device running amux on this network appears here, ready to pair.",
            look.detail,
            MUTED,
        )),
    ])
    .gap(8.0);
    let parts = [
        maybe((!blocked).then_some(()), |()| found),
        maybe(unseen(look, network, blocked), |unseen| unseen),
        words(span(how, look.detail, MUTED)),
    ];
    column(parts).gap(16.0).pads([16.0, MARGIN, 0.0, MARGIN])
}

/// The picture of a device by what it runs.
pub fn glyph(platform: Platform) -> Drawing {
    match platform {
        Platform::Linux => icons::SERVER,
        Platform::Ios | Platform::Android => icons::PHONE,
        Platform::Macos | Platform::Windows | Platform::Unspecified => icons::DESKTOP,
    }
}

/// A row's second line: what it runs and how it is reached, or which device
/// brought it until somebody has looked.
fn line_of(row: &DeviceRow, now: &Now) -> String {
    let (_, reached) = said::reached(row, HERE, now);
    if let Some(added) = said::added_by(row) {
        return facts([added, reached]);
    }
    let unpaired = matches!(row.place, DevicePlace::Ready | DevicePlace::Ignored);
    match said::system(row.platform).filter(|_| !unpaired) {
        Some(system) => facts([system.to_owned(), reached]),
        None => reached,
    }
}

/// There, or near enough to be: the rest are drawn quieter.
fn present(row: &DeviceRow) -> bool {
    said::present(row) || row.line == DeviceLine::Connecting
}

const IGNORE: &str = "Ignore";

pub fn listed(look: &Look, row_of: &DeviceRow, now: &Now) -> El<Do> {
    pressed(look, row_of, line_of(row_of, now), offer(&row_of.open))
}

/// A device nobody paired, where it has no page to go to: all of its row does
/// what is at the end of it.
pub fn nearby(look: &Look, row_of: &DeviceRow, now: &Now) -> El<Do> {
    let under = match row_of.line {
        DeviceLine::Nearby => "On this Wi-Fi".to_owned(),
        _ => line_of(row_of, now),
    };
    pressed(look, row_of, under, at_hand(row_of).1)
}

fn pressed(look: &Look, row_of: &DeviceRow, under: String, does: Offer<Do>) -> El<Do> {
    let here = present(row_of);
    let name = device(&row_of.name);
    let ink = if here { MUTED } else { FAINT };
    let lead = mark(glyph(row_of.platform), look.grown(LEAD), ink);
    let title = look.body.weight(ui_parts::look::SEMIBOLD);
    let what = said(
        look,
        name,
        title,
        if here { INK } else { MUTED },
        Some(&under),
    );
    let called = format!("{name}, {under}");
    let trail = match row_of.place {
        DevicePlace::Ready | DevicePlace::Ignored => {
            let (said, does) = at_hand(row_of);
            named(look, said, name, does)
        }
        DevicePlace::Paired | DevicePlace::ThisDevice => {
            let new = row_of.new.then(|| dot(ACCENT));
            row([new.unwrap_or_else(nothing), chevron(look)]).gap(10.0)
        }
    };
    let whole = line(look, lead, what, trail)
        .held(HELD)
        .name(called)
        .by_reader(match row_of.place {
            DevicePlace::Ready | DevicePlace::Ignored => {
                let (said, does) = at_hand(row_of);
                vec![Item::new(said, does)]
            }
            DevicePlace::Paired | DevicePlace::ThisDevice => Vec::new(),
        })
        .press(does);
    // By its device: the row under one that goes takes its place.
    let ignore = offer(&row_of.ignore);
    match ignore {
        Offer::Hidden => whole.id(&row_of.host),
        ignore => {
            let after = Beside {
                name: IGNORE,
                icon: icons::BAN,
                fill: SWIPED,
                does: ignore.clone(),
            };
            let whole = whole.second_menu(vec![Item::new(IGNORE, ignore)]);
            swipes(whole, Vec::new(), vec![after]).id(&row_of.host)
        }
    }
}

/// A pill with a word on it, told apart from the next row's by the device's
/// name.
fn named(look: &Look, said: &str, name: &str, does: Offer<Do>) -> El<Do> {
    match does {
        Offer::Hidden => nothing(),
        does => pill(look, said).name(format!("{said} {name}")).press(does),
    }
}

/// What can be done at once with a device nobody paired: pair it, or, when
/// only the relay reaches it and the plan does not carry that, get Pro. One
/// that is ignored is brought back first. A reader is offered it with the row,
/// which on an iPhone is all it finds there.
fn at_hand(row_of: &DeviceRow) -> (&'static str, Offer<Do>) {
    match row_of.place {
        DevicePlace::Ignored => ("Restore", offer(&row_of.restore)),
        _ if row_of.line == DeviceLine::NeedsPro => ("Get Pro", get_pro(row_of)),
        _ => ("Pair", offer(&row_of.pair)),
    }
}

/// The row's own way to Pro, or else the page that sells it.
fn get_pro(row_of: &DeviceRow) -> Offer<Do> {
    match offer(&row_of.get_pro) {
        Offer::Hidden => Offer::Ready(Do::Core(PhoneIntent::Open(PhonePage::Pro))),
        own => own,
    }
}

fn ignored_head(look: &Look, view: &DevicesView, count: usize) -> El<Do> {
    let lead = mark(icons::BAN, look.grown(LEAD), MUTED);
    let turned = match view.ignored_shown {
        true => mark(icons::CHEVRON_DOWN, look.grown(16.0), FAINT),
        false => chevron(look),
    };
    let shown = words(span(count.to_string(), look.body, MUTED)).lines(1);
    let trail = row([shown, turned]).gap(8.0);
    let what = words(span("Ignored", look.body, MUTED));
    line(look, lead, what, trail)
        .held(HELD)
        .name(format!("Ignored, {count}"))
        .folds(view.ignored_shown)
        .press(offer(&view.show_ignored))
}

/// A paired device only a paid plan reaches, with the way to the plan.
fn callout(look: &Look, row_of: &DeviceRow) -> El<Do> {
    let title = format!("{} is away", device(&row_of.name));
    let lead = mark(icons::USER_X, look.grown(LEAD), MUTED);
    let what = said(
        look,
        &title,
        look.detail.weight(ui_parts::look::SEMIBOLD),
        INK,
        Some("Relayed connections need Pro"),
    );
    let trail = named(look, "Subscribe", device(&row_of.name), get_pro(row_of));
    let card = column([line(look, lead, what, trail)])
        .fill(SUNKEN)
        .round(CARD);
    column([card]).pad_xy(MARGIN, 0.0)
}

/// A device's own page.
fn about(row_of: &DeviceRow, app: &FromApp) -> El<Do> {
    if matches!(row_of.place, DevicePlace::Ready | DevicePlace::Ignored) {
        return offered_page(row_of, app);
    }
    let look = app.look;
    let name = device(&row_of.name);
    let status = said::status(row_of, HERE, app.now);
    let meaning = said::meaning(row_of, HERE);
    let unpaired = row_of.line == DeviceLine::Unpaired;
    let pair_again = unpaired.then(|| offer(&row_of.pair));
    let subscribe = (row_of.line == DeviceLine::Away).then(|| get_pro(row_of));
    // A button is one only where it offers something.
    let wide = |said, does: Option<Offer<Do>>| {
        let does = does.filter(|does| !matches!(does, Offer::Hidden));
        maybe(does, |does| {
            column([button(look, said, Tone::First, does)]).pad_xy(MARGIN, 0.0)
        })
    };
    let go = |icon, said, does: Offer<Do>| match does {
        Offer::Hidden => nothing(),
        does => line(
            look,
            mark(icon, look.grown(LEAD), MUTED),
            words(span(said, look.body, INK)),
            chevron(look),
        )
        .held(HELD)
        .name(said)
        .press(does),
    };
    let doing = [
        go(icons::FOLDER, "Browse Files", offer(&row_of.files)),
        go(icons::PLUS, "New Agent Here", offer(&row_of.new_agent)),
    ];
    let remove = offer(&row_of.remove);
    let unpair = offer(&row_of.unpair);
    let last = match unpair {
        Offer::Hidden => (remove, "Remove From List", format!("Remove {name}")),
        unpair => (unpair, "Unpair This Device", format!("Unpair {name}")),
    };
    let (does, said_of_it, called) = last;
    let last = match does {
        Offer::Hidden => nothing(),
        does => action(look, None, said_of_it, REMOVED)
            .held(HELD)
            .name(called)
            .press(does),
    };
    let parts = [
        heading(look, name, Some(&status)),
        maybe(meaning, |meaning| {
            margin([words(span(meaning, look.detail, MUTED))])
        }),
        wide("Pair Again", pair_again),
        wide("Subscribe", subscribe),
        group(look, AFTER_LEAD, doing),
        tools(look, &row_of.tools),
        maybe(row_of.sandboxes.as_ref(), |it| can_run(look, it)),
        group(look, PLAIN, known(look, row_of, app.now)),
        group(look, PLAIN, [last]),
    ];
    page(app, "device", parts)
}

/// The programs there, each with how it stands and what there is to do about
/// that.
fn tools(look: &Look, tools: &[DeviceTool]) -> El<Do> {
    if tools.is_empty() {
        return nothing();
    }
    let title = words(span("Coding tools", look.detail, MUTED));
    let rows = group(look, AFTER_LEAD, tools.iter().map(|it| tool(look, it)));
    column([margin([title]), rows]).gap(8.0)
}

/// That it can run sandboxes, and doesn't.
fn can_run(look: &Look, it: &CanRun) -> El<Do> {
    let title = words(span("Sandboxes", look.detail, MUTED));
    let icon = mark(icons::SANDBOX, look.grown(20.0), MUTED);
    let said = [
        words(span(it.title.clone(), look.body, INK)),
        with_code(look, &it.detail).selects(),
    ];
    let does = vec![small(look, &it.set_up, &it.title, INK)];
    let row = acts(look, icon, said, does).name(&*it.title);
    column([margin([title]), group(look, AFTER_LEAD, [row])]).gap(8.0)
}

fn tool(look: &Look, it: &DeviceTool) -> El<Do> {
    let icon = provider_mark(&it.program, look.grown(20.0), INK);
    // GitHub's `gh` is the only one here with no agent.
    let icon = icon.unwrap_or_else(|| mark(icons::GIT_BRANCH, look.grown(20.0), MUTED));
    let said = [
        words(span(it.name.clone(), look.body, INK)),
        with_code(look, &it.line).selects(),
    ];
    let does = it
        .buttons
        .iter()
        .map(|does| small(look, does, &it.name, INK));
    let shown = acts(look, icon, said, does.collect()).name(&*it.name);
    match it.menu.is_empty() {
        true => shown,
        false => {
            let menu = it.menu.iter();
            let menu = menu.map(|it| Item::new(it.label.clone(), offer(&it.act)));
            shown.held(HELD).menu(menu.collect())
        }
    }
}

/// What is known of a paired device.
fn known(look: &Look, row_of: &DeviceRow, now: &Now) -> Vec<El<Do>> {
    let mut all: Vec<(String, String, bool)> = Vec::new();
    let mut add = |name: &str, value: Option<String>| {
        if let Some(value) = value {
            all.push((name.to_owned(), value, name == "Version"));
        }
    };
    add("Paired", said::paired_on(row_of, now));
    add("Last seen", said::last_seen(row_of, now));
    add("Platform", said::system(row_of.platform).map(str::to_owned));
    add("Version", row_of.version.clone());
    let signed = |signed| if signed { "Signed in" } else { "Not signed in" };
    add(
        "amux account",
        row_of.signed_in.map(|it| signed(it).to_owned()),
    );
    add(
        "Last try",
        row_of
            .last_error
            .is_some()
            .then(|| "Could not connect".to_owned()),
    );
    let mut rows: Vec<_> = all
        .into_iter()
        .map(|(name, value, mono)| {
            let set = if mono { look.small_mono } else { look.body };
            fact(look, &name, &value, set)
        })
        .collect();
    if !row_of.addresses.is_empty() {
        let at = column([
            words(span("Addresses", look.body, INK)),
            words(span(row_of.addresses.join("\n"), look.small_mono, MUTED)).selects(),
        ])
        .gap(4.0);
        rows.push(line(look, nothing(), at, nothing()));
    }
    rows
}

/// A device nobody paired: what it is, what pairing gives, and the two
/// things to do with it.
fn offered_page(row_of: &DeviceRow, app: &FromApp) -> El<Do> {
    let look = app.look;
    let name = device(&row_of.name);
    let status = said::status(row_of, HERE, app.now);
    let reach = match said::system(row_of.platform) {
        Some(system) => facts([system.to_owned(), status]),
        None => status,
    };
    let needs_pro = row_of.line == DeviceLine::NeedsPro;
    let meaning = match needs_pro {
        true => "Only a relayed connection reaches it, and relayed connections need Pro.",
        false => "Pair to see its agents here and start new ones on it.",
    };
    let content = vec![
        tile(look, glyph(row_of.platform), INK),
        centred(name, look.title, INK).role(Role::Heading),
        centred(&reach, look.detail, MUTED),
        centred(meaning, look.body, MUTED),
    ];
    let foot = match offer(&row_of.restore) {
        Offer::Hidden => {
            let first = match needs_pro {
                true => button(look, "Get Pro", Tone::First, get_pro(row_of)),
                false => button(look, "Pair", Tone::First, offer(&row_of.pair)),
            };
            vec![
                first,
                button(look, IGNORE, Tone::Beside, offer(&row_of.ignore)),
            ]
        }
        restore => vec![button(look, "Restore", Tone::First, restore)],
    };
    asking(app, "device", content, foot)
}

/// Asked before a device is unpaired, on a sheet.
pub fn unpairing(question: &UnpairQuestion, app: &FromApp) -> El<Do> {
    let look = app.look;
    let name = device(&question.name);
    let lost = said::unpairing(&question.name, question.platform, HERE);
    let others = (!question.others.is_empty()).then(|| {
        let (does, when) = said::others(true, &question.others);
        let turn = match question.others_too {
            true => &question.turn_off,
            false => &question.turn_on,
        };
        tick(look, &does, &when, question.others_too, offer(turn))
    });
    let content = vec![
        words(span(format!("Unpair {name}?"), look.title, INK)).role(Role::Heading),
        words(span(lost, look.body, MUTED)),
        maybe(question.sandboxes.as_ref(), |stay| {
            words(span(stay.clone(), look.body, MUTED))
        }),
        maybe(question.secrets.as_ref(), |only| {
            words(span(only.clone(), look.body, MUTED))
        }),
        maybe(question.failed.as_ref(), |why| {
            words(span(said::still_paired(why), look.detail, REMOVED))
        }),
    ];
    let foot = vec![
        maybe(others, |others| others),
        button(look, "Unpair", Tone::Undoes, offer(&question.unpair)),
        button(look, "Cancel", Tone::Beside, offer(&question.cancel)),
    ];
    asking(app, "unpair", content, foot)
}
