//! The page an agent is started from: where it is to run and as what, and its
//! name; and the choosers of its folder and of what it starts from, each of
//! which takes the page's place while it is open. It is written to in its chat.

mod folders;
mod repositories;
mod start_from;

use app_core::kit::Offer as Offered;
use app_core::new_agent::{
    AgentChoice, Need, NeedOf, NeedState, NeedsCard, NewAgentAct, NewAgentView, Offered as Told,
    RunsIn,
};
use app_core::{Act, FieldId, NewAgentPick, SettingsView};
use app_phone::PhoneScreen;
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{
    Align, El, Item, Offer, column, hosted, mark, maybe, nothing, rich, row, scroll, words,
};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::fleet::{self, Stands};
use ui_parts::marks::provider_mark;
use ui_parts::said::{dated, device, offer};
use ui_parts::{icons, new_agent as says, notices, writing};

use crate::controls::{Tone, button, cross, tick};
use crate::does::Do;
use crate::fields::{Written, number};
use crate::look::*;
use crate::rows::{
    AFTER_LEAD, BETWEEN_PARTS, LEAD, PAD, PLAIN, chevron, coded, dot, group, line, section,
};
use crate::sandboxes::{acts, notice_panel, small, two};
use crate::{FromApp, HERE};

/// What a choice says while none of what there is to choose is chosen.
const CHOOSE: &str = "Choose";

pub fn new_agent(screen: &PhoneScreen, app: &FromApp) -> El<Do> {
    let Some(view) = &screen.pages.new_agent else {
        return nothing();
    };
    if let Some(choosing) = &view.folders {
        return folders::folders(view, choosing, app);
    }
    if let Some(from) = view.start_from.as_ref().filter(|from| from.open) {
        return start_from::start_from(&view.profile, from, app);
    }
    if let Some(sandbox) = view.sandbox.as_ref().filter(|at| at.choose.open) {
        return repositories::repositories(&view.profile, &sandbox.choose, app);
    }
    let look = app.look;
    let [top, right, bottom, left] = app.around.clear();
    let part = |title: &str, rows: Vec<El<Do>>, note: El<Do>| {
        column([section(look, title, None), group(look, PLAIN, rows), note]).gap(8.0)
    };
    let on = on(view);
    let stands = says::stands(view, on);
    let stands = stands.iter().map(|said| note(look, said, MUTED));
    let asking = asking(view).map(|said| note(look, &said, MUTED));
    let stands = column(asking.into_iter().chain(stands).collect::<Vec<_>>());
    let stands = stands.gap(6.0).pad_xy(MARGIN, 0.0);
    let card = view.sandbox.as_ref().and_then(|it| it.needs.as_ref());
    let card = maybe(card, |card| needs(look, card));
    let notice = maybe(view.notice.as_ref(), |notice| {
        column([notice_panel(look, &dated(notice, app.now))]).pad_xy(FLOATS_IN, 0.0)
    });
    let parts = column([
        part("Where", place(look, view), notice),
        card,
        part("Agent", runs_on(look, view), stands),
        group(look, PLAIN, [name(look, view)]),
    ]);
    let parts = parts
        .gap(BETWEEN_PARTS)
        .pads([top + 8.0, right, 24.0, left]);
    let start = match view.sandbox {
        Some(_) => "Start in a New Sandbox".to_owned(),
        None => start(on),
    };
    let start = button(look, &start, Tone::First, offer(&view.start));
    // Words kept from before, or from a start that failed.
    let held = (!view.blank).then(|| {
        let said = "What you wrote is kept for the new agent’s message box.";
        note(look, said, MUTED)
    });
    let held = held.unwrap_or_else(nothing);
    let foot = column([once(look, view, on), held, start]).gap(10.0).pads([
        10.0,
        right + MARGIN,
        bottom + 10.0,
        left + MARGIN,
    ]);
    column([
        scroll("new agent", parts).fades(app.ground).grow_down(),
        foot,
    ])
    .grow_down()
}

pub fn written(screen: &PhoneScreen) -> Vec<Written> {
    let Some(view) = &screen.pages.new_agent else {
        return Vec::new();
    };
    let profile = || view.profile.clone();
    if let Some(from) = view.start_from.as_ref().filter(|from| from.open) {
        let field = FieldId::StartFrom(profile());
        let hint = "Branch or pull request";
        return vec![Written::new(field, from.search.clone(), hint)];
    }
    if let Some(sandbox) = view.sandbox.as_ref().filter(|at| at.choose.open) {
        let field = FieldId::FindRepository(profile());
        let search = sandbox.choose.search.clone();
        return vec![Written::new(field, search, "Name, or owner/name")];
    }
    match &view.folders {
        Some(choosing) => {
            let field = FieldId::NewAgentFolder(profile());
            vec![Written::new(
                field,
                choosing.words.clone(),
                "Search, or type a path",
            )]
        }
        None => {
            let field = FieldId::NewAgentName(profile());
            vec![Written::new(field, view.name.clone(), "Optional").called("Name")]
        }
    }
}

/// The device it is to run on, by its name.
fn on(view: &NewAgentView) -> Option<&str> {
    let chosen = view.devices.iter().find(|it| it.chosen)?;
    Some(if chosen.here {
        HERE
    } else {
        device(&chosen.name)
    })
}

fn start(on: Option<&str>) -> String {
    format!("Start on {}", on.unwrap_or("the device"))
}

/// What is still to come from the device.
fn asking(view: &NewAgentView) -> Option<String> {
    let on = on(view).filter(|_| view.sandbox.is_none())?;
    let agent = view.agents.iter().find(|it| it.chosen);
    match agent {
        None if view.agents.is_empty() => Some(format!("Asking {on} which agents it runs…")),
        Some(agent) if agent.offered == Told::Asking => {
            Some(format!("Asking {on} what {} offers…", agent.name))
        }
        _ => None,
    }
}

/// Something to know, with code between backticks.
fn note(look: &Look, said: &str, ink: Shade) -> El<Do> {
    rich(coded(look, said, ink)).selects()
}

/// Why an agent did not start and what else came of what was asked for,
/// until it is put away.
fn once(look: &Look, view: &NewAgentView, on: Option<&str>) -> El<Do> {
    if view.put_away == Offered::Hidden {
        return nothing();
    }
    let why = view.why.as_ref();
    let why = why.map(|why| note(look, &notices::not_started(why), FAILURE));
    let more = says::said_once(view, on);
    let more = more.iter().map(|said| note(look, said, MUTED));
    let said = why.into_iter().chain(more).collect::<Vec<_>>();
    row([
        column(said).gap(6.0).grow(),
        cross(look, "Dismiss", offer(&view.put_away)),
    ])
    .gap(8.0)
    .cross(Align::Start)
}

/// Where it runs comes first: the rest is of that. One press picks a sandbox
/// and what that runs on.
fn place(look: &Look, view: &NewAgentView) -> Vec<El<Do>> {
    let places = view.places.iter();
    let places = places
        .map(|it| item(it.name.clone(), it.chosen, offer(&it.pick)).more(Some(it.detail.clone())));
    let mut items: Vec<_> = places.collect();
    if let Some(on) = &view.sandbox_places {
        if !items.is_empty() {
            items.push(Item::Line);
        }
        items.push(Item::Title(format!("{} · {}", on.title, on.detail)));
        items.extend(on.rows.iter().chain([&on.more]).map(|it| {
            let more = it.first.clone().or_else(|| it.detail.clone());
            item(it.name.clone(), it.chosen, offer(&it.pick)).more(more)
        }));
    }
    let runs_in = maybe((!items.is_empty()).then_some(items), |items| {
        chooses(look, "Runs In", None, &view.runs_in, MUTED, items)
    });
    let mut rows = vec![runs_in];
    match &view.sandbox {
        Some(sandbox) => {
            // With none yet, it is among what is needed.
            rows.extend(sandbox.repository.as_ref().map(|now| {
                let turn = offer(&sandbox.choose.turn);
                opens(look, "Repository", None, now, MUTED, true).press(turn)
            }));
        }
        None => rows.extend(on_device(look, view)),
    }
    rows.extend(view.start_from.as_ref().map(|from| {
        opens(look, "Start From", None, &from.name, MUTED, true).press(offer(&from.turn))
    }));
    rows
}

/// Everything a sandbox needs before it can start, with ticks for what is
/// there.
fn needs(look: &Look, card: &NeedsCard) -> El<Do> {
    let rows = card.rows.iter().map(|it| need(look, it));
    let rows = group(look, AFTER_LEAD, rows);
    match &card.title {
        Some(title) => column([section(look, title, None), rows]).gap(8.0),
        None => rows,
    }
}

fn need(look: &Look, it: &Need) -> El<Do> {
    let side = look.grown(LEAD).min(32.0);
    let lead = match &it.of {
        NeedOf::Agent(agent) => provider_mark(agent, side, INK),
        _ => None,
    };
    let lead = lead.unwrap_or_else(|| {
        let icon = match it.of {
            NeedOf::Computer(of) => ui_parts::devices::icon(of),
            NeedOf::Cloud => icons::CLOUD,
            NeedOf::Agent(_) => icons::SANDBOX,
            NeedOf::Key => icons::KEY,
            NeedOf::GitHub => icons::GIT_BRANCH,
            NeedOf::Repository => icons::FOLDER,
            // A phone has no instructions to copy.
            NeedOf::Files | NeedOf::Personal => icons::FILE_TEXT,
        };
        mark(icon, side, MUTED)
    });
    let ink = if it.failed { CAUTION } else { MUTED };
    let end = match (&it.button, it.state) {
        (Some(button), _) => small(look, button, &it.name, INK),
        (None, NeedState::AtWork) => dot(MUTED),
        (None, NeedState::Done) => mark(icons::CHECK, look.grown(18.0).min(28.0), GOOD)
            .stiff()
            .name("Done"),
        (None, NeedState::Open) => nothing(),
    };
    let row = acts(look, lead, two(look, &it.name, &it.line, ink), vec![end]);
    let row = match offer(&it.opens) {
        Offer::Hidden => row,
        opens => row.held(HELD).name(&*it.name).press(opens),
    };
    let files = maybe(it.files.as_ref(), |files| {
        let ticks = files.ticks.iter().map(|file| {
            let more = file.said.as_deref().unwrap_or_default();
            tick(look, &file.path, more, file.on, offer(&file.turn))
        });
        let problem = files.problem.as_ref();
        let problem = problem.map(|said| note(look, said, FAILURE));
        let all: Vec<_> = ticks.chain(problem).collect();
        column(all).gap(14.0).pads([6.0, PAD, 14.0, AFTER_LEAD])
    });
    column([row, files])
}

fn on_device(look: &Look, view: &NewAgentView) -> Vec<El<Do>> {
    if view.devices.is_empty() {
        let said = "Pair a device before starting an agent.";
        let said = words(span(said, look.detail, MUTED));
        return vec![line(look, nothing(), said, nothing())];
    }
    let devices = view.devices.iter();
    let devices = devices.map(|it| {
        let name = if it.here { HERE } else { device(&it.name) };
        let away = !it.here && !it.reach.online();
        item(name.to_owned(), it.chosen, offer(&it.pick))
            .more(away.then(|| Stands::Offline.word().to_owned()))
    });
    let now = on(view).unwrap_or(CHOOSE);
    let folder = view.folder.as_ref();
    let folder = folder.map(|it| fleet::folder(&it.path));
    let folder = folder.as_deref().unwrap_or(CHOOSE);
    vec![
        chooses(look, "Device", None, now, MUTED, devices.collect()),
        opens(look, "Folder", None, folder, MUTED, true).press(offer(&view.choose_folder)),
    ]
}

fn runs_on(look: &Look, view: &NewAgentView) -> Vec<El<Do>> {
    let agent = view.agents.iter().find(|it| it.chosen);
    let agents = view.agents.iter();
    let device = on(view).unwrap_or("the device");
    let agents = agents.map(|it| {
        let signed_out = it.signed_out.is_some();
        let signed_out = signed_out.then(|| format!("Not signed in on {device}"));
        item(it.name.clone(), it.chosen, offer(&it.pick)).more(signed_out)
    });
    let provider = agent.and_then(|it| provider_mark(&it.agent, look.grown(16.0).min(26.0), INK));
    let now = agent.map_or(CHOOSE, |it| &it.name);
    let mut rows = vec![chooses(
        look,
        "Agent",
        provider,
        now,
        MUTED,
        agents.collect(),
    )];
    let settings = agent.and_then(|it| Some((it, it.settings.as_deref()?)));
    if let Some((agent, settings)) = settings {
        rows.extend(picked(look, view, agent, settings));
    }
    rows
}

/// What the agent starts with, each a list to pick another from.
fn picked(
    look: &Look,
    view: &NewAgentView,
    agent: &AgentChoice,
    settings: &SettingsView,
) -> Vec<El<Do>> {
    let one = |name: String, on: bool, can: bool, pick: NewAgentPick| {
        let pick = NewAgentAct::Pick {
            agent: agent.agent.clone(),
            pick,
        };
        let does = match can {
            true => Offer::Ready(Act::NewAgent(view.profile.clone(), pick).into()),
            false => Offer::Off(format!("{} doesn’t offer it now", agent.name)),
        };
        item(name, on, does)
    };
    let can = &settings.changeable;
    let model = |older: bool| {
        let models = settings.models.iter().filter(move |it| it.older == older);
        let models = models.map(|it| {
            let pick = NewAgentPick::Model(Some(it.value.clone()));
            one(it.display_name.clone(), it.current, can.model, pick)
        });
        models.collect::<Vec<_>>()
    };
    let (mut models, older) = (model(false), model(true));
    if !older.is_empty() {
        models.push(Item::Under("Older models".to_owned(), older));
    }
    let efforts = settings.efforts.iter().filter(|_| can.effort);
    let efforts = efforts.map(|it| {
        let pick = NewAgentPick::Effort(Some(it.value.clone()));
        one(writing::effort(&it.value), it.current, true, pick)
    });
    let permissions = settings.permissions.iter().filter(|_| can.permission);
    let permissions = permissions.filter(|it| it.settable || it.current);
    let permissions = permissions.map(|it| {
        let pick = NewAgentPick::Permission(Some(it.value.clone()));
        let means = Some(writing::permission_detail(it)).filter(|it| !it.is_empty());
        let name = writing::permission(it).to_owned();
        one(name, it.current, it.settable, pick)
            .more(means.map(str::to_owned))
            .warns(it.never_asks)
    });
    let modes = settings.modes.iter().filter(|_| can.mode);
    let modes = modes.filter(|it| !it.unlisted || it.current);
    let modes = modes.map(|it| {
        let pick = NewAgentPick::Mode(Some(it.value.clone()));
        one(it.display_name.clone(), it.current, !it.unlisted, pick)
    });
    let model = settings.models.iter().find(|it| it.current);
    let effort = settings.efforts.iter().find(|it| it.current);
    let permission = settings.permissions.iter().find(|it| it.current);
    let mode = settings.modes.iter().find(|it| it.current);
    let mode = mode.or(settings.modes.first());
    // In a sandbox it is what amux chose, and reaches nothing outside.
    let warns = permission.is_some_and(|it| it.never_asks) && view.place != RunsIn::NewSandbox;
    let rows = [
        ("Model", model.map(|it| it.display_name.clone()), models),
        (
            "Effort",
            effort.map(|it| writing::effort(&it.value)),
            efforts.collect(),
        ),
        (
            "Permission",
            permission.map(|it| writing::permission(it).to_owned()),
            permissions.collect(),
        ),
        (
            "Mode",
            mode.map(|it| it.display_name.clone()),
            modes.collect(),
        ),
    ];
    let rows = rows.into_iter().map(|(name, now, all)| {
        let ink = if warns && name == "Permission" {
            CAUTION
        } else {
            MUTED
        };
        chooses(look, name, None, now.as_deref().unwrap_or("…"), ink, all)
    });
    rows.collect()
}

fn item(name: String, ticked: bool, offer: Offer<Do>) -> Item<Do> {
    Item::new(name, offer).ticked(ticked)
}

/// A row that says what is chosen, with the system's own menu of what else
/// there is. There is none where nothing is offered.
fn chooses(
    look: &Look,
    name: &str,
    lead: Option<El<Do>>,
    now: &str,
    ink: Shade,
    all: Vec<Item<Do>>,
) -> El<Do> {
    if all.is_empty() && now != CHOOSE {
        return nothing();
    }
    // One that is chosen already leaves nothing to choose.
    let several = all.len() > 1 || now == CHOOSE;
    let row = opens(look, name, lead, now, ink, several);
    if several { row.menu(all) } else { row }
}

/// The end of what is chosen is kept, where a folder says which it is.
fn opens(
    look: &Look,
    name: &str,
    lead: Option<El<Do>>,
    now: &str,
    ink: Shade,
    opens: bool,
) -> El<Do> {
    let label = words(span(name.to_owned(), look.body, INK));
    let value = words(span(now.to_owned(), look.body, ink)).cut_start();
    let lead = maybe(lead, |lead| lead.stiff());
    let what = match look.stacks() {
        true => column([label, row([lead, value]).gap(6.0)]).gap(2.0),
        false => row([
            label.lines(1).stiff(),
            row([column([]).grow(), lead, value]).gap(6.0).grow(),
        ])
        .gap(14.0),
    };
    let end = if opens { chevron(look) } else { nothing() };
    let row = line(look, nothing(), what, end).name(format!("{name}, {now}"));
    if opens {
        row.held(HELD)
    } else {
        // Read whole, as the rows that open are.
        row.role(Role::Label)
    }
}

fn name(look: &Look, view: &NewAgentView) -> El<Do> {
    let field = FieldId::NewAgentName(view.profile.clone());
    let field = hosted(number(&field)).least(0.0, look.grown(22.0));
    // The field says it.
    let label = words(span("Name", look.body, INK))
        .lines(1)
        .stiff()
        .unsaid();
    let what = row([label, field.grow()]).gap(14.0);
    line(look, nothing(), what, nothing()).leads_to_field()
}

/// The icon of something a row leads to, in the middle of its column.
fn led(icon: Drawing, look: &Look, ink: Shade) -> El<Do> {
    mark(icon, look.grown(20.0).min(32.0), ink)
}
