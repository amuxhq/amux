//! An agent not started yet, as the chat it is about to be: the composer
//! stands where every chat has it, and on a shelf tucked behind it where the
//! agent is to run. Sending starts it, and the page becomes its chat.

use app_core::card::AgentSetting;
use app_core::kit::{Given, KeysTarget, KeysWanted, Offer as Offered};
use app_core::new_agent::{
    AgentChoice, Need, NeedOf, NeedState, NewAgentView, NewSandboxView, Offered as Told,
    RepositoriesView, RepositoryChoice, RunsIn, StartFromView, StartRow,
};
use app_core::{ByteKey, FieldId, SettingsView, Why};
use app_desk::{DeskIntent, DeskScreen, PickerAct, PickerView};
use gui::el::{
    self, Align, El, Item, Offer, Opens, by_hand, column, layers, mark, maybe, nothing, rich, row,
    scroll, space, words,
};
use gui::geom::rect;
use gui::text::span;
use gui::window::Key;
use gui::window::accesskit::Role;

use crate::chat::{FOOT, column_in};
use crate::composer::{attach, chips, frame, message_field, round, with_code};
use crate::controls::{
    Controls, Tone, dismiss, help, line_across, popover, small_button, spinner, switch, typed_in,
};
use crate::does::Shares;
use crate::fields::{line_field, refused};
use crate::forms::{file_tick, raised_card};
use crate::marks::provider_mark;
use crate::picker::{chip, close, face, panel};
use crate::pictures::{Pictures, pictured};
use crate::places::places;
use crate::sandboxes::notice_card;
use crate::theme::*;
use crate::tile::{device_tile, provider_tile, tile};
use crate::words::{
    Now, composer as says, dated, facts, fleet, keys_said, new_agent as said, notices, offer,
};
use crate::{Do, Message, icons, middle};

/// How far in from the composer's sides its shelf stands, how much of it
/// shows, and how much of it is behind the composer.
const SHELF_IN: f32 = 14.0;
const SHELF: f32 = 36.0;
const TUCKED: f32 = 16.0;
/// A folder's name is cut past this: the switch beside it keeps its place.
const NAME_MOST: f32 = 240.0;

pub fn new_agent(desk: &DeskScreen, pictures: &Pictures, now: &Now, mac: bool) -> El<Do> {
    let Some(page) = &desk.pages.new_agent else {
        return nothing();
    };
    let picker = desk.frame.picker.as_ref();
    let to = Message::NewAgent(page.profile.clone());
    let device = said::device(page, crate::words::here(mac));
    let kids = [
        heading(page),
        notes(page, device.as_deref(), now),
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
        let noted = room.height_at(1, width - 2.0 * SHELF_IN);
        let over = top - SHELF - 10.0 - noted;
        room.put(1, rect(x + SHELF_IN, over, width - 2.0 * SHELF_IN, noted));
        // Gone when a tall message leaves it no room.
        let tall = room.height_at(0, width);
        let tall = if over < tall + 32.0 { 0.0 } else { tall };
        let middle = ((over - tall) / 2.0).round();
        room.put(0, rect(x, middle, width, tall));
        height
    });
    page.grow().clip().drops(move |clip| Do::Attach {
        to: to.clone(),
        over: None,
        clip,
    })
}

fn heading(page: &NewAgentView) -> El<Do> {
    let plain = |said: &str| span(said.to_owned(), HEADING, TEXT);
    let heading = match said::built_in(page) {
        Some(name) => rich([
            plain(said::HEADING),
            plain(" in "),
            span(name.to_owned(), HEADING.weight(SEMIBOLD), TEXT),
            plain("?"),
        ]),
        None => rich([plain(said::HEADING), plain("?")]),
    };
    layers([heading.side(Align::Middle)]).clip()
}

/// Why an agent did not start and what else came of what was asked for, with
/// a way to put it away; then what is so of the page as it stands.
fn notes(page: &NewAgentView, device: Option<&str>, now: &Now) -> El<Do> {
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
    let all = [once].into_iter().chain(stands).chain([
        needs(page),
        maybe(page.notice.as_ref(), |it| notice_card(&dated(it, now))),
    ]);
    column(all.collect::<Vec<_>>()).gap(6.0)
}

/// Where the agent is to run: its folder and device or its repository, what
/// of that it has to itself, and what it starts from.
fn shelf(desk: &DeskScreen, page: &NewAgentView) -> El<Do> {
    let of = match &page.sandbox {
        Some(sandbox) => repository(desk, page, sandbox),
        None => folder(desk, page),
    };
    let more = [runs_in(page), starts_from(desk, page)];
    let choices: Vec<_> = [of].into_iter().chain(more.into_iter().flatten()).collect();
    let count = choices.len();
    let on_it = by_hand(choices, move |room| {
        const APART: f32 = 2.0;
        let mut order: Vec<_> = (0..count).map(|at| (room.natural(at), at)).collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Where they do not all fit, the widest gives way and a short name
        // stays whole.
        let mut left = room.width - APART * (count - 1) as f32;
        let mut widths = vec![0.0; count];
        for (n, (wide, at)) in order.into_iter().enumerate() {
            widths[at] = wide.min(left / (count - n) as f32).max(0.0);
            left -= widths[at];
        }
        let mut x = 0.0;
        for (at, width) in widths.into_iter().enumerate() {
            let top = ((SHELF - BUTTON) / 2.0).round();
            room.put(at, rect(x, top, width, BUTTON));
            x += width + APART;
        }
        SHELF
    })
    .pad_xy(5.0, 0.0);
    let corner = PANEL - 2.0;
    column([on_it])
        .fill(INSET)
        .border(1.0, LINE)
        .rounds([corner, corner, 0.0, 0.0])
}

/// A choice on the shelf, which opens a menu.
fn choice(icon: El<Do>, name: El<Do>) -> El<Do> {
    face(row([icon.stiff(), name]).gap(6.0))
}

/// The repository a sandbox is of, and the list of others.
fn repository(desk: &DeskScreen, page: &NewAgentView, sandbox: &NewSandboxView) -> El<Do> {
    let picture = match &sandbox.mark {
        Some(mark) => tile(Some(mark), false, 16.0),
        None => middle(mark(icons::FOLDER_GIT_2, 13.0, SECONDARY)).size(16.0, 16.0),
    };
    let (name, ink) = match &sandbox.repository {
        Some(name) => (name.as_str(), TEXT),
        None => ("Choose a Repository", SECONDARY),
    };
    let shown = words(span(name.to_owned(), BODY, ink)).cut_middle();
    let turn = offer(&sandbox.choose.turn);
    let shown = choice(picture, shown.most_width(NAME_MOST))
        .name(format!("Repository: {name}"))
        .press(turn.clone());
    match turn {
        Offer::Ready(close) if sandbox.choose.open => {
            let panel = repositories(&page.profile, &sandbox.choose, desk.pages.keys.as_ref());
            shown.fill(HOVER).opens(above(), close, panel)
        }
        _ => shown,
    }
}

/// The repositories there are, with a search over them that also takes one
/// that is not listed.
fn repositories(profile: &ByteKey, of: &RepositoriesView, keys: Option<&KeysWanted>) -> El<Do> {
    let line = |at: &RepositoryChoice| found(&at.name, at.detail.as_ref(), at.chosen, &at.pick);
    let mut rows: Vec<El<Do>> = of.yours.iter().map(line).collect();
    if !of.on_github.is_empty() {
        rows.push(titled("On GitHub"));
        rows.extend(of.on_github.iter().map(line));
    }
    rows.extend(of.typed.iter().map(line));
    rows.extend(of.looking.clone().map(quiet));
    rows.extend(of.said.clone().map(quiet));
    rows.extend(of.sign_in.as_ref().map(|button| {
        let sign_in = small_button(&button.label, Tone::Quiet, offer(&button.act));
        row([sign_in]).pad_xy(8.0, 6.0)
    }));
    let field = FieldId::FindRepository(profile.clone());
    let search = Search {
        of: "Repository",
        hint: "Name, or owner/name",
        field,
        given: &of.search,
        enter: &of.enter,
    };
    searched(search, rows, keys)
}

/// The folder, a new worktree, or a new sandbox on something: one press
/// picks a sandbox and where it runs.
fn runs_in(page: &NewAgentView) -> Option<El<Do>> {
    if page.places.is_empty() {
        return None;
    }
    let icon = match page.place {
        RunsIn::Folder => icons::FOLDER,
        RunsIn::NewWorktree => icons::GIT_BRANCH,
        RunsIn::NewSandbox => icons::SANDBOX,
    };
    let places = (page.places.iter())
        .map(|at| Item::new(at.name.clone(), offer(&at.pick)).ticked(at.chosen));
    let mut items: Vec<_> = places.collect();
    if let Some(on) = &page.sandbox_places {
        items.push(Item::Line);
        items.push(Item::Title(format!("{} · {}", on.title, on.detail)));
        items.extend(on.rows.iter().chain([&on.more]).map(|at| {
            let more = at.first.clone().or_else(|| at.detail.clone());
            Item::new(at.name.clone(), offer(&at.pick))
                .ticked(at.chosen)
                .more(more)
        }));
    }
    let detail = page.places.iter().find(|at| at.chosen).map(|at| &at.detail);
    let detail = detail.or(page.sandbox_places.as_ref().map(|on| &on.detail));
    let shown = words(span(page.runs_in.clone(), BODY, TEXT)).lines(1);
    let shown = choice(mark(icon, 13.0, SECONDARY), shown)
        .name(format!("Runs in: {}", page.runs_in))
        .help(detail.map_or("", |detail| detail))
        .menu(items);
    Some(shown)
}

/// The branch or pull request it starts from, and the list of others.
fn starts_from(desk: &DeskScreen, page: &NewAgentView) -> Option<El<Do>> {
    let from = page.start_from.as_ref()?;
    let turn = offer(&from.turn);
    let shown = face(
        row([
            words(span("from", BODY, SECONDARY)).lines(1).stiff(),
            words(span(from.name.clone(), BODY, TEXT))
                .cut_middle()
                .most_width(NAME_MOST),
        ])
        .gap(5.0),
    )
    .name(format!("Starts from: {}", from.name))
    .press(turn.clone());
    let Offer::Ready(close) = turn else {
        return Some(shown);
    };
    if !from.open {
        return Some(shown);
    }
    let panel = start_points(&page.profile, from, desk.pages.keys.as_ref());
    Some(shown.fill(HOVER).opens(above(), close, panel))
}

/// What there is to start from, with a search over it that also takes one
/// that is not listed.
fn start_points(profile: &ByteKey, from: &StartFromView, keys: Option<&KeysWanted>) -> El<Do> {
    let line = |at: &StartRow| found(&at.name, at.detail.as_ref(), at.chosen, &at.pick);
    let mut rows: Vec<El<Do>> = from.branches.iter().map(line).collect();
    if !from.pull_requests.is_empty() {
        rows.push(titled("Carry On with a Pull Request"));
        rows.extend(from.pull_requests.iter().map(line));
    }
    rows.extend(from.typed.iter().map(line));
    rows.extend(from.looking.clone().map(quiet));
    rows.extend(from.said.clone().map(quiet));
    let search = Search {
        of: "Starts from",
        hint: "Branch or pull request",
        field: FieldId::StartFrom(profile.clone()),
        given: &from.search,
        enter: &from.enter,
    };
    searched(search, rows, keys)
}

fn above() -> Opens {
    Opens::Beside(el::Beside {
        below: false,
        align: Align::Start,
    })
}

struct Search<'a> {
    /// What the list is of.
    of: &'static str,
    hint: &'static str,
    field: FieldId,
    given: &'a Given,
    enter: &'a app_core::Offer,
}

/// A list with a search over it.
fn searched(it: Search<'_>, rows: Vec<El<Do>>, keys: Option<&KeysWanted>) -> El<Do> {
    let to = it.field.clone();
    let field = line_field((it.of, &it.field), it.given, BODY, move |edit| {
        to.typed(edit)
    });
    let field = field
        .placeholder(it.hint)
        .on(Key::Enter, offer(it.enter).ready().cloned());
    let at = KeysTarget::Field(it.field);
    let field = typed_in(field.el([]).name(it.hint), at, keys);
    let search = row([mark(icons::SEARCH, 15.0, SECONDARY).stiff(), field.grow()])
        .gap(8.0)
        .height(42.0)
        .pad_xy(14.0, 0.0)
        .leads_to_field();
    let rows = scroll(it.of, column(rows).pad(6.0)).most_height(340.0);
    let panel = column([search, line_across(), rows]);
    popover(it.of, panel.width(380.0))
}

/// One of such a list.
fn found(name: &str, detail: Option<&String>, chosen: bool, pick: &app_core::Offer) -> El<Do> {
    let detail = maybe(detail, |detail| {
        words(span(detail.clone(), SMALL, SECONDARY)).lines(1)
    });
    let ticked = maybe(chosen.then_some(icons::CHECK), |icon| {
        mark(icon, 13.0, SECONDARY).stiff()
    });
    row([
        column([words(span(name.to_owned(), BODY, TEXT)).lines(1), detail])
            .gap(1.0)
            .grow(),
        ticked,
    ])
    .gap(8.0)
    .pad_xy(8.0, 6.0)
    .round(CONTROL)
    .lights()
    .name(name)
    .role(Role::ListBoxOption)
    .on(chosen)
    .press(offer(pick))
}

fn titled(said: &str) -> El<Do> {
    let title = words(span(said.to_owned(), SMALL.weight(MEDIUM), SECONDARY)).lines(1);
    title.pads([10.0, 8.0, 4.0, 8.0])
}

fn quiet(said: String) -> El<Do> {
    words(span(said, SMALL, SECONDARY)).pad_xy(8.0, 6.0)
}

/// Everything a sandbox needs before it can start, with ticks for what is
/// there.
fn needs(page: &NewAgentView) -> El<Do> {
    let needs = page.sandbox.as_ref().and_then(|it| it.needs.as_ref());
    maybe(needs, |needs| {
        let title = maybe(needs.title.as_ref(), |title| {
            words(span(title.clone(), SMALL.weight(SEMIBOLD), SECONDARY))
                .pads([10.0, 14.0, 8.0, 14.0])
        });
        // One thing is to be done first.
        let mut buttons = needs.rows.iter().filter(|row| row.button.is_some());
        let first = buttons.next().map(|row| &row.of);
        let rows = needs.rows.iter();
        let rows = rows.map(|row| need(page, row, first == Some(&row.of)));
        raised_card([title].into_iter().chain(rows))
    })
}

fn need(page: &NewAgentView, it: &Need, first: bool) -> El<Do> {
    const TILE: f32 = 28.0;
    let tile = match &it.of {
        NeedOf::Computer(of) => device_tile(ui_parts::devices::icon(*of), TILE),
        NeedOf::Cloud => device_tile(icons::CLOUD, TILE),
        NeedOf::Agent(agent) => provider_tile(agent, &it.name, TILE),
        NeedOf::Key => device_tile(icons::KEY, TILE),
        NeedOf::GitHub => device_tile(icons::GIT_BRANCH, TILE),
        NeedOf::Repository => device_tile(icons::FOLDER, TILE),
        NeedOf::Files => device_tile(icons::FILE_TEXT, TILE),
        NeedOf::Personal => device_tile(icons::USER, TILE),
    };
    let (set, ink) = match (&it.of, it.failed) {
        // Closed, it lists the paths of those picked.
        (NeedOf::Files, _) if it.files.is_none() && it.state == NeedState::Done => {
            (SMALL_CODE, SECONDARY)
        }
        (_, true) => (SMALL, CAUTION),
        (_, false) => (SMALL, SECONDARY),
    };
    let said = column([
        words(span(it.name.clone(), BODY.weight(MEDIUM), TEXT)).lines(1),
        words(span(it.line.clone(), set, ink)),
    ]);
    let end = match (&it.button, it.state) {
        _ if let Some(it_is) = &it.switch => switch(&it.name, it_is.on, offer(&it_is.turn)),
        (Some(button), _) => {
            let tone = if first { Tone::Primary } else { Tone::Quiet };
            small_button(&button.label, tone, offer(&button.act))
                .name(format!("{} {}", button.label, it.name))
        }
        (None, NeedState::AtWork) => spinner(&it.line).stiff(),
        (None, NeedState::Done) => mark(icons::CHECK, 15.0, GOOD).stiff().name("Done"),
        (None, NeedState::Open) => nothing(),
    };
    let line = row([tile, said.gap(1.0).grow(), end])
        .gap(12.0)
        .pad_xy(14.0, 8.0)
        .name(&*it.name);
    let line = match offer(&it.opens) {
        Offer::Hidden => line,
        opens => line.lights().press(opens),
    };
    let files = maybe(it.files.as_ref(), |files| {
        let ticks = files.ticks.iter().map(|file| {
            let more = file.said.as_deref().unwrap_or_default();
            file_tick(&file.path, more, file.on, offer(&file.turn))
        });
        column([
            column(ticks.collect::<Vec<_>>()).gap(8.0),
            crate::sandboxes::adds_file(
                files.adds.as_ref(),
                Shares::NewAgent(page.profile.clone()),
            ),
            refused(files.problem.clone()),
        ])
        .gap(7.0)
        .pads([0.0, 14.0, 10.0, 14.0 + TILE + 12.0])
    });
    column([line, files])
}

/// The folder it works in, and on which device.
fn folder(desk: &DeskScreen, page: &NewAgentView) -> El<Do> {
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
    match page.folders.as_ref() {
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
    }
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
    let written = written.el(chips(to, &page.chips, &here));
    let at = KeysTarget::Field(to.field());
    let written = typed_in(written.name("Message"), at, desk.pages.keys.as_ref());
    let device = said::device(page, crate::words::here(mac));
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
            maybe(settings, |(_, settings)| permission(page, settings)),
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

/// What the agent may do without asking. A press opens the panel with all of
/// its settings, at this one.
fn permission(page: &NewAgentView, settings: &SettingsView) -> El<Do> {
    let all = &settings.permissions;
    let current = all.iter().find(|it| it.current).or(all.first());
    let current = current.filter(|_| settings.changeable.permission);
    maybe(current, |current| {
        let (icon, ink) = match current.never_asks {
            true => (icons::SHIELD_ALERT, CAUTION),
            false => (icons::LOCK, SECONDARY),
        };
        let name = says::permission(current);
        let shown = row([
            mark(icon, 13.0, ink).stiff(),
            words(span(name.to_owned(), BODY, ink)).lines(1),
        ]);
        let turn = match page.picking {
            true => offer(&page.turn_picker),
            false => Offer::Ready(Do::Core(DeskIntent::Picker(PickerAct::PickFrom(
                AgentSetting::Permission,
            )))),
        };
        face(shown.gap(5.0))
            .name(format!("Permission: {name}"))
            .help(format!("Permission: {name}"))
            .press(turn)
    })
}
