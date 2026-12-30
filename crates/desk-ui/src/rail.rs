//! The frame's left column: the parts of the window, and at its foot secrets,
//! usage, the settings and the profile in front.

use std::time::Duration;

use app_core::accounts::ProfileLine;
use app_desk::{DeskScreen, Rail};
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{Align, El, Item, Offer, Opens, column, layers, mark, nothing, space};
use gui::window::accesskit::Role;

use crate::controls::Controls;
use crate::faces::Faces;
use crate::menus::{report_item, shortcuts_item};
use crate::theme::*;
use crate::tile::face;
use crate::words::{Now, keys_said, offer, usage as usage_words};
use crate::{Do, icons, middle};

const SIDE: f32 = 36.0;
const RESTS: Duration = Duration::from_millis(250);

/// `mac` where shortcuts are made with Command.
pub fn rail(desk: &DeskScreen, faces: &Faces, mac: bool, tall: f32, now: &Now) -> El<Do> {
    let (frame, pages) = (&desk.frame, &desk.pages);
    let menu = &frame.menu;
    let around = &pages.devices_around;
    let asks = pages.agents.as_ref().is_some_and(|it| it.need_you > 0);
    let devices = !around.asks.is_empty() || around.new;
    let keyed = |name: &str, keys| format!("{name} ({})", keys_said(keys, mac));
    let part = |it: Rail, icons: [Drawing; 2], name: &str, keys, waits, ink, does| {
        let front = Some(frame.rail == it);
        tile(icons, name, keyed(name, keys), front, waits, ink).press(offer(does))
    };
    let home = [icons::HOME, icons::HOME_SOLID];
    let machines = [icons::DEVICES, icons::DEVICES_SOLID];
    let boxes = [icons::SANDBOX, icons::SANDBOX_SOLID];
    let kept = [icons::SECRETS, icons::SECRETS_SOLID];
    let used = [icons::USAGE, icons::USAGE_SOLID];
    let cog = [icons::SETTINGS, icons::SETTINGS_SOLID];
    column([
        part(
            Rail::Agents,
            home,
            "Agents",
            "⌘1",
            asks,
            SECONDARY,
            &menu.agents,
        ),
        part(
            Rail::Devices,
            machines,
            "Devices",
            "⌘2",
            devices,
            SECONDARY,
            &menu.devices,
        ),
        part(
            Rail::Sandboxes,
            boxes,
            "Sandboxes",
            "⌘4",
            false,
            SECONDARY,
            &menu.sandboxes,
        ),
        space().grow_down(),
        part(
            Rail::Secrets,
            kept,
            "Secrets",
            "⌘5",
            false,
            SECONDARY,
            &menu.secrets,
        ),
        usage(desk, mac, tall, now, used),
        tile(
            cog,
            "Settings",
            keyed("Settings", "⌘,"),
            None,
            false,
            SECONDARY,
        )
        .press(offer(&menu.settings)),
        profile(desk, faces, mac),
    ])
    .gap(8.0)
    .cross(Align::Middle)
    .width(RAIL_WIDTH)
    // The first stands level with the search beside it.
    .pads([(BAR - SIDE) / 2.0, 0.0, GAP, 0.0])
    .moves_window()
}

/// The way to Usage, and while the pointer rests on it, what every account
/// has left, unless that is the page in front.
fn usage(desk: &DeskScreen, mac: bool, tall: f32, now: &Now, used: [Drawing; 2]) -> El<Do> {
    let frame = &desk.frame;
    let front = frame.rail == Rail::Usage;
    let named = usage_words::glyph(frame.usage.as_deref());
    let card = crate::usage::glance(desk, mac, tall, now).filter(|_| !front);
    let help = match card {
        Some(_) => String::new(),
        None => format!("Usage ({})", keys_said("⌘3", mac)),
    };
    let tile =
        tile(used, &named, help, Some(front), false, SECONDARY).press(offer(&frame.menu.usage));
    match card {
        Some(card) => tile.glances(Opens::After(Align::End), RESTS, card),
        None => tile,
    }
}

/// `front` for a part of the window: whether it is the one in front.
fn tile(
    [icon, solid]: [Drawing; 2],
    name: &str,
    help: String,
    front: Option<bool>,
    waits: bool,
    ink: Shade,
) -> El<Do> {
    let lit = front == Some(true);
    let ink = if lit { TEXT } else { ink };
    let icon = mark(if lit { solid } else { icon }, 18.0, ink);
    // A dot and nothing to read: the list says how many. The ring lifts it
    // off the icon.
    let dot = match waits {
        true => layers([column([]).round(3.25).fill(ACCENT)])
            .pad(1.5)
            .size(9.5, 9.5)
            .round(4.75)
            .fill(FRAME)
            .side(Align::End)
            .level(Align::Start),
        false => nothing(),
    };
    let named = match waits {
        true => format!("{name}, waiting for you"),
        false => name.to_owned(),
    };
    let tile = layers([middle(icon), layers([dot]).pads([4.25, 4.25, 0.0, 0.0])])
        .size(SIDE, SIDE)
        .round(RAIL)
        .lights()
        .name(named)
        .help(help);
    let tile = match front {
        Some(front) => tile.role(Role::Tab).on(front),
        None => tile,
    };
    if lit { tile.fill(CHIP) } else { tile }
}

pub fn called(line: &ProfileLine) -> &str {
    match &*line.name {
        "" => &line.label,
        name => name,
    }
}

/// Whose the window is: switches profiles, and signs in or out.
fn profile(desk: &DeskScreen, faces: &Faces, mac: bool) -> El<Do> {
    let pages = &desk.pages;
    let around = pages.account.as_ref();
    let lines: Vec<&ProfileLine> = match &pages.accounts {
        Some(accounts) => accounts.accounts.iter().collect(),
        None => around.iter().map(|around| &around.account).collect(),
    };
    let front = lines.iter().copied().find(|line| line.in_front);
    let front = front.or(around.map(|around| &around.account));
    let mut items = Vec::new();
    if let Some(front) = front {
        items.push(Item::Title(match &*front.email {
            "" => called(front).to_owned(),
            email => email.to_owned(),
        }));
        if let Some(signing) = around.and_then(|around| around.signing_in.as_ref()) {
            items.push(Item::Title(match &signing.code {
                Some(code) => format!("Signing in ({})…", code.code),
                None => "Signing in…".to_owned(),
            }));
            items.push(Item::new("Cancel Sign In", offer(&signing.cancel)));
        }
        items.push(Item::new("Sign In…", offer(&front.sign_in)));
        items.push(Item::new("Sign Out", offer(&front.sign_out)));
    }
    if lines.len() > 1 {
        items.extend([Item::Line, Item::Title("Profiles".to_owned())]);
        items.extend(lines.iter().map(|line| {
            Item::new(called(line).to_owned(), offer(&line.switch)).ticked(line.in_front)
        }));
    }
    // Where there is no menu bar, this is the way to them.
    items.extend([Item::Line, shortcuts_item(mac), report_item()]);
    items.retain(|item| !matches!(item, Item::Do(it) if it.offer == Offer::Hidden));
    let name = front.map_or("?", called);
    let picture = front.and_then(|line| faces.of(line));
    middle(face(name, picture, 24.0))
        .size(SIDE, SIDE)
        .round(RAIL)
        .lights()
        .name(format!("Profile: {name}"))
        .help(name)
        .menu(items)
}
