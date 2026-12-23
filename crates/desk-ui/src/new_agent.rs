//! An agent not started yet, as the chat it is about to be: the composer
//! stands where every chat has it, and on a shelf tucked behind it where the
//! agent is to run. Sending starts it, and the page becomes its chat.

use app_core::kit::{KeysTarget, Offer as Offered};
use app_core::new_agent::{AgentChoice, NewAgentAct, NewAgentPick, NewAgentView, Offered as Told};
use app_core::{Act, SettingsView, Why};
use app_desk::{DeskScreen, PickerView};
use gui::el::{
    self, Align, El, Item, Offer, Opens, by_hand, column, layers, mark, maybe, nothing, rich, row,
    space, words,
};
use gui::geom::rect;
use gui::text::span;
use gui::window::accesskit::Role;
use gui::window::{Clip, Key};

use crate::chat::{FOOT, column_in};
use crate::composer::{attach, chips, frame, message_field, round, with_code};
use crate::controls::{Controls, dismiss, help, small_switch, typed_in};
use crate::marks::provider_mark;
use crate::picker::{chip, close, face, panel};
use crate::pictures::{Pictures, pictured};
use crate::places::places;
use crate::theme::*;
use crate::tile::tile;
use crate::words::{composer as says, facts, fleet, keys_said, new_agent as said, notices, offer};
use crate::{Do, Message, icons, middle};

/// How far in from the composer's sides its shelf stands, how much of it
/// shows, and how much of it is behind the composer.
const SHELF_IN: f32 = 14.0;
const SHELF: f32 = 36.0;
const TUCKED: f32 = 16.0;
/// A folder's name is cut past this: the switch beside it keeps its place.
const NAME_MOST: f32 = 240.0;

pub fn new_agent(desk: &DeskScreen, pictures: &Pictures, mac: bool) -> El<Do> {
    let Some(page) = &desk.pages.new_agent else {
        return nothing();
    };
    let picker = desk.frame.picker.as_ref();
    let to = Message::NewAgent(page.profile.clone());
    let device = said::device(page, mac);
    let kids = [
        heading(page),
        notes(page, device.as_deref()),
        shelf(desk, page),
        composer(desk, page, &to, picker, pictures, mac),
    ];
    let page = by_hand(kids, |room| {
        let Some(height) = room.height else {
            return 0.0;
        };
        let (x, width, _) = column_in(room.width, false);
        let foot = room.height_at(3, width);
        let top = height - FOOT - foot;
        room.put(3, rect(x, top, width, foot));
        let shelf = rect(
            x + SHELF_IN,
            top - SHELF,
            width - 2.0 * SHELF_IN,
            SHELF + TUCKED,
        );
        room.put(2, shelf);
        let beside = SHELF_IN + 8.0;
        let noted = room.height_at(1, width - 2.0 * beside);
        let over = top - SHELF - 10.0 - noted;
        room.put(1, rect(x + beside, over, width - 2.0 * beside, noted));
        // Gone when a tall message leaves it no room.
        let tall = room.height_at(0, width);
        let tall = if over < tall + 32.0 { 0.0 } else { tall };
        let middle = ((over - tall) / 2.0).round();
        room.put(0, rect(x, middle, width, tall));
        height
    });
    page.grow().clip().drops(move |files| Do::Attach {
        to: to.clone(),
        over: None,
        clip: Clip {
            files,
            ..Clip::default()
        },
    })
}

fn heading(page: &NewAgentView) -> El<Do> {
    let plain = |said: &str| span(said.to_owned(), HEADING, TEXT);
    let heading = match &page.folder {
        Some(folder) => rich([
            plain(said::HEADING),
            plain(" in "),
            span(folder.name.clone(), HEADING.weight(SEMIBOLD), TEXT),
            plain("?"),
        ]),
        None => rich([plain(said::HEADING), plain("?")]),
    };
    layers([heading.side(Align::Middle)]).clip()
}

/// Why an agent did not start and what else came of what was asked for, with
/// a way to put it away; then what is so of the page as it stands.
fn notes(page: &NewAgentView, device: Option<&str>) -> El<Do> {
    let quiet = |said: String| with_code(&said);
    let once = maybe(
        Some(&page.put_away).filter(|it| **it != Offered::Hidden),
        |away| {
            let why = maybe(page.why.as_ref(), |why| {
                let icon = mark(icons::TRIANGLE_ALERT, 14.0, FAILURE).stiff();
                let said = words(span(notices::not_started(why), SMALL, FAILURE));
                row([icon, said.selects().grow()])
                    .gap(6.0)
                    .cross(Align::Start)
            });
            let more = said::said_once(page, device).into_iter().map(quiet);
            let said = [why].into_iter().chain(more);
            row([
                column(said.collect::<Vec<_>>()).gap(6.0).grow(),
                dismiss(offer(away)),
            ])
            .gap(8.0)
            .cross(Align::Start)
        },
    );
    let stands = said::stands(page, device).into_iter().map(quiet);
    let all = [once].into_iter().chain(stands);
    column(all.collect::<Vec<_>>()).gap(6.0)
}

/// Where the agent is to run: its folder and device, and whether it gets a
/// workspace of its own.
fn shelf(desk: &DeskScreen, page: &NewAgentView) -> El<Do> {
    let (picture, name, ink) = match &page.folder {
        Some(folder) => (
            match &folder.mark {
                Some(mark) => tile(Some(mark), false, 16.0),
                None => middle(mark(icons::FOLDER, 13.0, TERTIARY)).size(16.0, 16.0),
            },
            folder.name.as_str(),
            TEXT,
        ),
        // With no device listed yet there is nothing to choose among.
        None => (
            middle(mark(icons::FOLDER, 14.0, SECONDARY)).size(16.0, 16.0),
            match page.devices.is_empty() {
                true => said::LOADING,
                false => said::CHOOSE,
            },
            SECONDARY,
        ),
    };
    let on = page.devices.iter().find(|device| device.chosen);
    let on = on.filter(|_| page.devices.len() > 1);
    let on = on.map(|device| format!("on {}", crate::words::device(&device.name)));
    let called = match (&page.folder, &on) {
        (None, _) => name.to_owned(),
        (Some(_), None) => format!("Folder: {name}"),
        (Some(_), Some(on)) => format!("Folder: {name} {on}"),
    };
    let on = maybe(on, |on| words(span(on, BODY, SECONDARY)).lines(1));
    let choose = match &page.choose_folder_anywhere {
        Offered::Hidden => &page.choose_folder,
        anywhere => anywhere,
    };
    let choose = offer(choose);
    let whole = match (&choose, &page.folder) {
        (Offer::Ready(_), Some(folder)) => fleet::folder(&folder.path),
        _ => help(said::CHOOSE, "", &choose),
    };
    let named = words(span(name.to_owned(), BODY, ink))
        .cut_middle()
        .most_width(NAME_MOST);
    let place = face(row([picture.stiff(), named.stiff(), on]).gap(6.0))
        .name(called)
        .help(whole)
        .press(choose);
    let place = match page.folders.as_ref() {
        Some(folders) => {
            let above = Opens::Beside(el::Beside {
                below: false,
                align: Align::Start,
            });
            let keys = desk.pages.keys.as_ref();
            match offer(&folders.close) {
                Offer::Ready(close) => {
                    place
                        .fill(HOVER)
                        .opens(above, close, places(&page.profile, folders, keys))
                }
                _ => place,
            }
        }
        None => place,
    };
    let workspace = maybe(page.new_workspace, |on| {
        let turn = Act::NewAgent(page.profile.clone(), NewAgentAct::NewWorkspace(!on));
        row([
            small_switch(on),
            words(span(said::WORKSPACE, BODY, SECONDARY)).lines(1),
        ])
        .gap(6.0)
        .height(BUTTON)
        .pad_xy(8.0, 0.0)
        .stiff()
        .round(CONTROL)
        .lights()
        .name(said::WORKSPACE)
        .help(said::workspace(on))
        .role(Role::Switch)
        .on(on)
        .press(Offer::Ready(turn.into()))
    });
    let on_it = row([place, workspace, space()])
        .gap(2.0)
        .height(SHELF)
        .pad_xy(5.0, 0.0);
    let corner = PANEL - 2.0;
    column([on_it])
        .fill(INSET)
        .border(1.0, LINE)
        .rounds([corner, corner, 0.0, 0.0])
}

fn composer(
    desk: &DeskScreen,
    page: &NewAgentView,
    to: &Message,
    picker: Option<&PickerView>,
    pictures: &Pictures,
    mac: bool,
) -> El<Do> {
    let here = pictures
        .all()
        .among(page.chips.iter().filter_map(|it| pictured(&it.view)));
    let written = message_field(("new agent", &page.profile), to, &page.field)
        .placeholder(said::PROMPT)
        .on(Key::Enter, offer(&page.enter).ready().cloned());
    let written = match &page.step {
        // With nothing to step through, Tab goes on to the next control.
        Offered::Hidden => written,
        step => written.on(Key::Tab, offer(step).ready().cloned()),
    };
    let written = written.el(chips(to, &page.chips, &here));
    let at = KeysTarget::Field(to.field());
    let written = typed_in(written.name("Message"), at, desk.pages.keys.as_ref());
    let device = said::device(page, mac);
    let device = device.as_deref().unwrap_or("a device");
    let agent = page.agents.iter().find(|agent| agent.chosen);
    let settings = agent
        .filter(|agent| agent.offered == Told::Said)
        .and_then(|agent| Some((agent, agent.settings.as_deref()?)));
    // Where only a folder is wanting, it asks for one, as Return does.
    let sends = match page.start {
        Offered::Disabled(Why::NoFolder) => said::CHOOSE.to_owned(),
        _ => format!("Start on {device}"),
    };
    let foot = [
        attach(to, "the first message"),
        space(),
        row([
            runs_on(page, agent, settings.map(|it| it.1), picker, device),
            maybe(settings, |(agent, settings)| {
                permission(page, agent, settings)
            }),
        ])
        .gap(2.0),
        round(
            &sends,
            format!("{sends} ({})", keys_said("↩", mac)),
            |ink| mark(icons::SEND, 14.0, ink),
            offer(&page.enter),
        ),
    ];
    frame(to, [], written, foot)
}

/// The agent, by its model where it says which, and the list of them all.
fn runs_on(
    page: &NewAgentView,
    agent: Option<&AgentChoice>,
    settings: Option<&SettingsView>,
    picker: Option<&PickerView>,
    device: &str,
) -> El<Do> {
    let turn = offer(&page.turn_picker);
    if turn == Offer::Hidden {
        return nothing();
    }
    let model = settings.and_then(|it| it.models.iter().find(|model| model.current));
    let model = model.map(|model| model.display_name.clone());
    let effort = settings
        .filter(|it| it.changeable.effort && model.is_some())
        .and_then(|it| it.efforts.iter().find(|effort| effort.current));
    // Tab steps through planning too, and it has to show.
    let mode = settings.and_then(|it| it.modes.iter().find(|mode| mode.current && !mode.normal));
    let rest = effort.map(|effort| says::effort(&effort.value));
    let rest = rest
        .into_iter()
        .chain(mode.map(|mode| mode.display_name.clone()));
    let rest = match agent {
        Some(agent) if agent.offered == Told::Asking => said::LOADING.to_owned(),
        _ => facts(rest),
    };
    let icon = agent.and_then(|agent| provider_mark(&agent.agent, 13.0, TEXT));
    let name = agent.map_or("Agent", |agent| &agent.name).to_owned();
    let now = facts([
        name.clone(),
        model.clone().unwrap_or_default(),
        rest.clone(),
    ]);
    let named = match (model, icon.is_some()) {
        (Some(model), true) => model,
        (Some(model), false) => format!("{name} · {model}"),
        (None, _) => name,
    };
    let rest = maybe(Some(rest).filter(|it| !it.is_empty()), |rest| {
        words(span(rest, BODY, SECONDARY)).lines(1)
    });
    let named = row([words(span(named, BODY, TEXT)).lines(1), rest]).gap(5.0);
    let panel = picker.and_then(|view| Some((close(view)?, panel(view, device))));
    chip(
        icon.unwrap_or_else(nothing),
        named,
        said::RUNS_ON,
        &now,
        turn,
        panel,
    )
}

/// What the agent may do without asking, and a menu of the rest.
fn permission(page: &NewAgentView, agent: &AgentChoice, settings: &SettingsView) -> El<Do> {
    let all = &settings.permissions;
    let current = all.iter().find(|it| it.current).or(all.first());
    let current = current.filter(|_| settings.changeable.permission);
    maybe(current, |current| {
        let items = all.iter().filter(|choice| choice.settable).map(|choice| {
            let name = says::permission(choice);
            let pick = NewAgentAct::Pick {
                agent: agent.agent.clone(),
                pick: NewAgentPick::Permission(Some(choice.value.clone())),
            };
            Item::Do {
                name: match says::permission_detail(choice) {
                    "" => name.to_owned(),
                    detail => format!("{name} — {detail}"),
                },
                offer: Offer::Ready(Act::NewAgent(page.profile.clone(), pick).into()),
                ticked: choice.current,
                shortcut: None,
            }
        });
        let (icon, ink) = match current.never_asks {
            true => (icons::SHIELD_ALERT, CAUTION),
            false => (icons::LOCK, SECONDARY),
        };
        let name = says::permission(current);
        let shown = row([
            mark(icon, 13.0, ink).stiff(),
            words(span(name.to_owned(), BODY, ink)).lines(1),
        ]);
        face(shown.gap(5.0))
            .name(format!("Permission: {name}"))
            .help(format!("Permission: {name}"))
            .menu(items.collect())
    })
}
