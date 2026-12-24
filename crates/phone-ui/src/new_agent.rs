//! The page an agent is started from: its first message, where it is to run
//! and as what, and its name; and the chooser of its folder, which takes the
//! page's place while it is open.

mod folders;

use app_core::kit::Offer as Offered;
use app_core::new_agent::{AgentChoice, NewAgentAct, NewAgentView, Offered as Told};
use app_core::{Act, FieldId, NewAgentPick, SettingsView};
use app_phone::PhoneScreen;
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{
    Align, El, Item, Offer, column, hosted, mark, maybe, nothing, rich, row, scroll, words,
};
use gui::text::span;
use ui_parts::fleet::{self, Stands};
use ui_parts::marks::provider_mark;
use ui_parts::said::{device, offer};
use ui_parts::{icons, middle, new_agent as says, notices, writing};

use crate::controls::{Tone, button, cross};
use crate::does::Do;
use crate::fields::{Written, number};
use crate::look::*;
use crate::rows::{PLAIN, between_parts, chevron, group, line, section, switched};
use crate::{FromApp, HERE};

/// What a choice says while none of what there is to choose is chosen.
const CHOOSE: &str = "Choose";
/// How many lines of the message there is room for, however few are written.
const LINES: f32 = 3.0;

pub fn new_agent(screen: &PhoneScreen, app: &FromApp) -> El<Do> {
    let Some(view) = &screen.pages.new_agent else {
        return nothing();
    };
    if let Some(choosing) = &view.folders {
        return folders::folders(view, choosing, app);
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
    let written = part("First message", vec![message(look, view)], nothing());
    let workspace = workspace(look, view);
    let stands = stands.gap(6.0).pad_xy(MARGIN, 0.0);
    let (mut place, mut agent) = (place(look, view), runs_on(look, view));
    // Each app has its own order, which its people know.
    let parts = match look.system {
        System::Android => {
            agent.push(workspace);
            column([
                written,
                part("Where", place, nothing()),
                part("Agent", agent, stands),
                part("Name", vec![name(look, view)], nothing()),
            ])
        }
        System::Iphone => {
            place.push(workspace);
            column([
                part("Where", place, nothing()),
                part("Agent", agent, stands),
                written,
                group(look, PLAIN, [name(look, view)]),
            ])
        }
    };
    let parts = parts
        .gap(between_parts(look))
        .pads([top + 8.0, right, 24.0, left]);
    let start = button(look, &start(on), Tone::First, offer(&view.start));
    let foot = column([once(look, view, on), start]).gap(10.0).pads([
        10.0,
        right + MARGIN,
        bottom + 10.0,
        left + MARGIN,
    ]);
    column([scroll("new agent", parts).fades(GROUND).grow_down(), foot]).grow_down()
}

pub fn written(screen: &PhoneScreen) -> Vec<Written> {
    let Some(view) = &screen.pages.new_agent else {
        return Vec::new();
    };
    let profile = || view.profile.clone();
    match &view.folders {
        Some(choosing) => {
            let field = FieldId::NewAgentFolder(profile());
            vec![Written::new(
                field,
                choosing.words.clone(),
                "Search, or type a path",
            )]
        }
        None => vec![
            Written::new(
                FieldId::NewAgent(profile()),
                view.field.clone(),
                says::PROMPT,
            ),
            Written::new(
                FieldId::NewAgentName(profile()),
                view.name.clone(),
                "Optional",
            ),
        ],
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
    let on = on(view)?;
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
    let parts = said.split('`').enumerate();
    let parts = parts.map(|(at, part)| {
        let set = if at % 2 == 1 {
            look.small_mono
        } else {
            look.detail
        };
        span(part.to_owned(), set, ink)
    });
    rich(parts.collect::<Vec<_>>()).selects()
}

/// Why an agent did not start and what else came of what was asked for,
/// until it is put away.
fn once(look: &Look, view: &NewAgentView, on: Option<&str>) -> El<Do> {
    if view.put_away == Offered::Hidden {
        return nothing();
    }
    let why = view.why.as_ref();
    let why = why.map(|why| note(look, &notices::not_started(why), REMOVED));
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

fn message(look: &Look, view: &NewAgentView) -> El<Do> {
    let field = FieldId::NewAgent(view.profile.clone());
    let written = hosted(number(&field))
        .least(0.0, look.grown(22.0) * LINES)
        .name("First message");
    let attach = match look.system {
        System::Iphone => icons::PAPERCLIP,
        System::Android => icons::PLUS,
    };
    let picks = |name: &str, does: Do| item(name.to_owned(), false, Offer::Ready(does));
    let attach = middle(mark(attach, look.grown(21.0), INK))
        .size(44.0, 44.0)
        .round(CONTROL)
        .held(HELD)
        .name("Attach")
        .menu(vec![
            picks("Photo", Do::PickPhotos(field.clone())),
            picks("File", Do::PickFiles(field)),
        ]);
    let attaching = view.chips.iter().any(|chip| chip.attaching);
    let attaching = maybe(attaching.then_some("Attaching…"), |said| {
        words(span(said, look.caption, FAINT)).lines(1)
    });
    let what = match look.system {
        System::Iphone => {
            let written = column([written, attaching]).gap(4.0);
            row([written.pads([6.0, 0.0, 6.0, 0.0]).grow(), attach])
                .cross(Align::End)
                .gap(6.0)
                .pads([8.0, 6.0, 8.0, 16.0])
        }
        System::Android => column([
            column([written]).pads([14.0, 16.0, 0.0, 16.0]),
            row([attach, attaching])
                .gap(6.0)
                .pads([0.0, 16.0, 2.0, 4.0]),
        ]),
    };
    what.leads_to_field()
}

fn place(look: &Look, view: &NewAgentView) -> Vec<El<Do>> {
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

fn workspace(look: &Look, view: &NewAgentView) -> El<Do> {
    maybe(view.new_workspace, |on| {
        let turn = Act::NewAgent(view.profile.clone(), NewAgentAct::NewWorkspace(!on));
        let turn = Offer::Ready(turn.into());
        let under = "A worktree of its own, made from the folder’s repository";
        switched(look, says::WORKSPACE, Some(under), on, turn)
    })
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
    let warns = permission.is_some_and(|it| it.never_asks);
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
            REMOVED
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
    if opens { row.held(HELD) } else { row }
}

fn name(look: &Look, view: &NewAgentView) -> El<Do> {
    let field = FieldId::NewAgentName(view.profile.clone());
    let field = hosted(number(&field))
        .least(0.0, look.grown(22.0))
        .name("Name");
    // On Android the part's own heading says what it is.
    let label = (look.system == System::Iphone).then_some("Name");
    let label = maybe(label, |label| {
        words(span(label, look.body, INK)).lines(1).stiff()
    });
    let what = row([label, field.grow()]).gap(14.0);
    line(look, nothing(), what, nothing()).leads_to_field()
}

/// The icon of something a row leads to, in the middle of its column.
fn led(icon: Drawing, look: &Look, ink: Shade) -> El<Do> {
    mark(icon, look.grown(20.0).min(32.0), ink)
}
