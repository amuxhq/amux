//! The list of agents, and the page of the settled ones over it.

mod row;

use std::rc::Rc;

use app_core::accounts::Standing;
use app_core::devices::DeviceRow;
use app_core::fleet::{AgentListView, AgentRow, AgentScope, NoAgents};
use app_core::kit::{self, Shared};
use app_core::new_agent::NotMade;
use app_core::sandboxes::SandboxNotice;
use app_core::{DeviceLine, DevicePlace, FieldId, FleetOnly, SectionKind};
use app_phone::{PhoneIntent, PhoneOffer, PhonePage, PhoneScreen};
use gui::el::{El, Offer, by_hand, column, mark, maybe, nothing, row, sideways, words};
use gui::geom::rect;
use gui::list::{RowId, list_of};
use gui::text::span;
use gui::window::accesskit::Role;
pub use row::agent_menu;
use row::{agent, at_work, heads, note, rule};
use ui_parts::fleet::line;
use ui_parts::look::SEMIBOLD;
use ui_parts::said::{device, offer};
use ui_parts::{icons, middle, notices};

use crate::controls::{Tone, button, cross, search_field};
use crate::does::Do;
use crate::fields::Written;
use crate::look::*;
use crate::sandboxes::notice_panel;
use crate::{FromApp, Now};

/// Room under the last row for the button that starts an agent, which the
/// system's frame has over the list's end.
const UNDER: f32 = 96.0;

/// One entry of the list.
#[derive(Clone, PartialEq)]
enum Entry {
    /// Something to know, by what it is of.
    Note(&'static str, [String; 2], &'static str, Offer<Do>),
    NotMade(NotMade, Offer<Do>),
    /// What of sandboxes only the person can mend.
    Sandbox(SandboxNotice),
    /// How the message waiting in New Agent begins.
    Waiting(String, Offer<Do>),
    Nothing(NoAgents, Offer<Do>),
    Settled(u32),
    Working(u32, Offer<Do>),
    /// Stands over the settled ones a search found.
    Found(&'static str),
    /// With its own words, whether they are a caution, and whether a line
    /// comes under it.
    Agent(Shared<AgentRow>, Option<(String, bool)>, bool),
    AtWork(Shared<AgentRow>, Option<(String, bool)>),
}

impl Entry {
    fn id(&self) -> RowId {
        let of = |row: &AgentRow| RowId::of(&row.row.card.agent);
        match self {
            Entry::Note(of, ..) => RowId::of(of),
            Entry::NotMade(it, _) => RowId::of(("not made", &it.chat)),
            Entry::Sandbox(it) => RowId::of(("sandbox", &it.title)),
            Entry::Waiting(..) => RowId::of("waiting"),
            Entry::Nothing(..) => RowId::of("nothing"),
            Entry::Settled(_) => RowId::of("settled"),
            Entry::Working(..) => RowId::of("working"),
            Entry::Found(_) => RowId::of("found"),
            Entry::Agent(row, ..) | Entry::AtWork(row, _) => of(row),
        }
    }
}

pub fn agents(screen: &PhoneScreen, app: &FromApp) -> El<Do> {
    let Some(view) = &screen.pages.fleet else {
        return nothing();
    };
    let look = app.look;
    let [top, right, bottom, left] = app.around.clear();
    let search = maybe(searches(view, app).then_some(()), |()| {
        search(look, view, app.searching)
    });
    let entries = entries(screen, view, app);
    let clear = |above| [above, right, bottom + UNDER, left];
    // What is found has a place of its own to be scrolled to, so that the
    // list is where it was once the search is over.
    let narrowed = offer::<_, Do>(&view.show_all).ready().is_some();
    let key = if narrowed { "found" } else { "agents" };
    let list = shown(look, key, entries);
    if look.system == System::Iphone {
        return list.pads(clear(top)).grow();
    }
    let kids = [
        list.pads(clear(8.0)),
        // The rows go under the bar where nothing else does.
        column([search]).pads([top, right, 0.0, left]).fill(GROUND),
    ];
    by_hand(kids, |room| {
        let Some(height) = room.height else {
            return 0.0;
        };
        let head = room.height_at(1, room.width);
        room.put(0, rect(0.0, head, room.width, height - head));
        room.put(1, rect(0.0, 0.0, room.width, head));
        height
    })
    .grow()
}

/// The person looks for an agent: they asked to, or the list is narrowed. On an
/// iPhone the field and what narrows the list are the system's, in its bar.
fn searches(view: &AgentListView, app: &FromApp) -> bool {
    let narrowed = offer::<_, Do>(&view.show_all).ready().is_some();
    app.look.system == System::Android && (app.searching || narrowed)
}

pub fn written(screen: &PhoneScreen, app: &FromApp) -> Vec<Written> {
    let view = screen.pages.fleet.iter();
    let view = view.filter(|view| searches(view, app));
    view.map(|view| {
        let field = FieldId::AgentSearch(view.profile.clone());
        Written::new(field, view.search.clone(), "Search")
    })
    .collect()
}

/// The settled ones, newest first.
pub fn settled(screen: &PhoneScreen, app: &FromApp) -> El<Do> {
    let Some(view) = &screen.pages.fleet else {
        return nothing();
    };
    let rows = screen.agents.iter();
    let rows = rows.filter(|row| row.section == SectionKind::Closed);
    let mut entries: Vec<_> = rows.map(|row| one(row, app.now)).collect();
    if let Some(Entry::Agent(_, _, ruled)) = entries.last_mut() {
        *ruled = false;
    }
    let [top, right, bottom, left] = app.around.clear();
    if entries.is_empty() && view.nothing != Some(NoAgents::Unknown) {
        let said = "Hold an agent to settle it once you are done with it.";
        return column([empty(app.look, "Nothing settled", said, nothing())])
            .pads([top, right, 0.0, left]);
    }
    shown(app.look, "settled", entries).pads([top + 4.0, right, bottom + 24.0, left])
}

fn shown(look: &Rc<Look>, key: &str, entries: Vec<Entry>) -> El<Do> {
    let look = look.clone();
    list_of(
        key,
        Rc::new(entries),
        Entry::id,
        move |entries, at| (look.clone(), entries[at].clone()),
        |(look, entry)| described(look, entry),
    )
    .about(100.0)
    .from_start()
    .el()
}

fn one(row: &Shared<AgentRow>, now: &Now) -> Entry {
    Entry::Agent(row.clone(), line(&row.row, now), true)
}

fn entries(screen: &PhoneScreen, view: &AgentListView, app: &FromApp) -> Vec<Entry> {
    let put_away = app.unfolded;
    let narrowed = offer::<_, Do>(&view.show_all).ready().is_some();
    let write = || from_frame(&screen.frame.offers.new_agent);
    let mut all = Vec::new();
    if !narrowed {
        let shown = notes(screen).filter(|note| match note {
            Entry::Note(of, ..) => !put_away.contains(&puts_away(of)),
            Entry::Sandbox(it) => !put_away.contains(&puts_away(&it.title)),
            _ => true,
        });
        all.extend(shown);
        let not_made = screen.frame.not_made.as_ref();
        all.extend(not_made.map(|it| {
            let open = if it.on_page { write() } else { Offer::Hidden };
            Entry::NotMade(it.clone(), open)
        }));
        let waiting = screen.frame.waiting.as_ref();
        all.extend(waiting.map(|begins| Entry::Waiting(begins.clone(), write())));
    }
    if let Some(why) = view.nothing {
        let does = match why {
            NoAgents::NoneFound => offer(&view.show_all),
            _ => write(),
        };
        all.push(Entry::Nothing(why, does));
    }
    let closed = view.sections.iter();
    let closed = closed.filter(|it| it.kind == SectionKind::Closed && !narrowed);
    all.extend(closed.map(|it| Entry::Settled(it.count)));
    for section in &view.sections {
        let rows = screen.agents.iter();
        let rows = rows.filter(|row| row.section == section.kind).cloned();
        match section.kind {
            SectionKind::Closed if !narrowed => {}
            SectionKind::Working => {
                all.push(Entry::Working(section.count, offer(&section.fold)));
                all.extend(rows.map(|row| {
                    let line = line(&row.row, app.now);
                    Entry::AtWork(row, line)
                }));
            }
            kind => {
                if kind == SectionKind::Closed {
                    all.push(Entry::Found("Settled"));
                }
                all.extend(rows.map(|row| one(&row, app.now)));
            }
        }
    }
    // No line where nothing follows, or another part does.
    let mut under: Option<Shared<AgentRow>> = None;
    for entry in all.iter_mut().rev() {
        let Entry::Agent(row, _, ruled) = entry else {
            under = None;
            continue;
        };
        *ruled = under.is_some();
        under = Some(row.clone());
    }
    all
}

/// What keeps agents out of reach, or would tell of them.
fn notes(screen: &PhoneScreen) -> impl Iterator<Item = Entry> {
    let account = screen.pages.account.as_ref().map(|it| &it.account);
    let expired = account.filter(|it| it.standing == Standing::SignInAgain);
    let expired = expired.map(|it| {
        let said = ["Sign in again", "Your sign-in expired"].map(str::to_owned);
        Entry::Note("sign in", said, "Sign In", offer(&it.sign_in))
    });
    let mut devices = screen.pages.devices.iter().flat_map(|it| &it.rows);
    let away = |it: &&DeviceRow| it.place == DevicePlace::Paired && it.line == DeviceLine::Away;
    let away = devices.find(away).map(|it| {
        let said = [
            format!("{} is away", device(&it.name)),
            "Relayed connections need Pro".to_owned(),
        ];
        Entry::Note("away", said, "Subscribe", offer(&it.get_pro))
    });
    let tells = screen.pages.notifications.as_ref().filter(|it| it.offer);
    let tells = tells.map(|it| {
        let said = ["Get notified", "When an agent needs you"].map(str::to_owned);
        Entry::Note("notifications", said, "Turn On", offer(&it.turn_on))
    });
    let sandboxes = screen.pages.sandboxes_around.notices.iter().take(1);
    let sandboxes = sandboxes.cloned().map(Entry::Sandbox);
    let account = expired.or(away).into_iter();
    account.chain(sandboxes).chain(tells)
}

/// The name under which a card stays put away.
fn puts_away(of: &str) -> String {
    format!("card {of}")
}

fn described(look: &Look, entry: &Entry) -> El<Do> {
    match entry {
        Entry::Note(of, said, action, does) => {
            let icon = if *of == "notifications" {
                icons::BELL
            } else {
                icons::USER_X
            };
            let away = Offer::Ready(Do::Fold(puts_away(of)));
            let away = cross(look, "Dismiss", away);
            note(
                look,
                icon,
                MUTED,
                said.clone(),
                (action, does.clone()),
                away,
            )
        }
        Entry::Sandbox(it) => match &it.buttons[..] {
            [only] => {
                let away = Offer::Ready(Do::Fold(puts_away(&it.title)));
                let said = [it.title.clone(), it.detail.clone().unwrap_or_default()];
                let act = (&*only.label, offer(&only.act));
                let away = cross(look, "Dismiss", away);
                note(look, icons::SANDBOX, MUTED, said, act, away)
            }
            _ => column([notice_panel(look, it)]).pad_xy(FLOATS_IN, 4.0),
        },
        Entry::NotMade(it, open) => {
            let begins = it.begins.trim_end_matches(['.', '…']);
            let title = match begins {
                "" => "The agent wasn’t started".to_owned(),
                begins => format!("“{begins}…” wasn’t started"),
            };
            let said = [title, notices::not_started(&it.why)];
            note(
                look,
                icons::TRIANGLE_ALERT,
                REMOVED,
                said,
                ("Open", open.clone()),
                nothing(),
            )
        }
        Entry::Waiting(begins, open) => waiting(look, begins, open.clone()),
        Entry::Nothing(why, does) => none(look, *why, does.clone()),
        Entry::Settled(count) => {
            let head = heads(look, icons::ARCHIVE, "Settled", *count);
            let head = head.least(0.0, look.grown(56.0)).held(SUNKEN);
            let head = head.name(format!("Settled, {count}"));
            let does = PhoneIntent::Open(PhonePage::Settled);
            column([
                head.press(Offer::Ready(does.into())),
                column([rule(look)]).pad_xy(MARGIN, 0.0),
            ])
        }
        Entry::Working(count, fold) => {
            let head = heads(look, icons::WORKING, "Working", *count);
            let head = head.least(0.0, look.grown(48.0)).held(SUNKEN);
            let head = head.name(format!("Working, {count}"));
            let head = match fold {
                // What a search finds is not folded away.
                Offer::Hidden => head.role(Role::Heading),
                fold => head.press(fold.clone()),
            };
            column([head]).pads([8.0, 0.0, 0.0, 0.0])
        }
        Entry::Found(said) => {
            let said = span((*said).to_owned(), look.detail.weight(SEMIBOLD), MUTED);
            column([words(said)]).pads([16.0, MARGIN, 4.0, MARGIN])
        }
        Entry::Agent(row, line, ruled) => agent(look, row, line.as_ref(), *ruled),
        Entry::AtWork(row, line) => at_work(look, row, line.as_ref()),
    }
}

fn waiting(look: &Look, begins: &str, open: Offer<Do>) -> El<Do> {
    let said = column([
        words(span("Draft in New Agent", look.caption, ACCENT)),
        words(span(begins.to_owned(), look.body, MUTED)).lines(1),
    ])
    .gap(2.0);
    let shown = row([
        mark(icons::PLUS, look.grown(18.0), ACCENT).stiff(),
        said.grow(),
        mark(icons::CHEVRON_RIGHT, look.grown(14.0), FAINT).stiff(),
    ])
    .gap(12.0)
    .pad_xy(MARGIN, 8.0)
    .least(0.0, 52.0)
    .held(SUNKEN)
    .name(format!("Draft in New Agent, {begins}"))
    .press(open);
    column([shown, column([rule(look)]).pad_xy(MARGIN, 0.0)])
}

/// Why no agent is listed.
fn none(look: &Look, why: NoAgents, does: Offer<Do>) -> El<Do> {
    match why {
        // Nothing can be said to be there or not.
        NoAgents::Unknown => nothing(),
        NoAgents::NoneFound => {
            let clear = row([button(look, "Clear", Tone::Beside, does)]);
            let said = "Try other words, or another scope.";
            empty(look, "No agents match", said, clear)
        }
        NoAgents::None { .. } => {
            let start = button(look, "New Agent", Tone::First, does);
            let said = "Start an agent on a device and it appears here.";
            empty(look, "No agents yet", said, start)
        }
    }
}

fn empty(look: &Look, title: &str, said: &str, act: El<Do>) -> El<Do> {
    let said = column([
        words(span(title.to_owned(), look.title, INK)).role(Role::Heading),
        words(span(said.to_owned(), look.detail, MUTED)),
    ]);
    column([said.gap(8.0), act]).gap(18.0).pad_xy(MARGIN, 24.0)
}

/// The words the list is searched for, and what it can be narrowed to.
fn search(look: &Look, view: &AgentListView, opened: bool) -> El<Do> {
    let field = FieldId::AgentSearch(view.profile.clone());
    let clears = match view.search.words.text.is_empty() {
        true => Offer::Hidden,
        false => Offer::Ready(Do::Clear(field.clone())),
    };
    let ends = Do::EndSearch(offer(&view.show_all).ready().cloned().map(Box::new));
    let scopes = view.scopes.iter().map(|it| scope(look, it, view.need_you));
    column([
        column([search_field(
            look,
            &field,
            opened,
            Offer::Ready(ends),
            clears,
        )])
        .pad_xy(MARGIN, 0.0),
        sideways("scopes", row(scopes).gap(8.0).pad_xy(MARGIN, 0.0)).role(Role::RadioGroup),
    ])
    .gap(10.0)
    .pads([4.0, 0.0, 10.0, 0.0])
}

fn scope(look: &Look, it: &AgentScope, need_you: u32) -> El<Do> {
    let said = match (&it.only, &it.device) {
        (None, _) => "All".to_owned(),
        (Some(FleetOnly::NeedsYou), _) if need_you > 0 => format!("Needs you {need_you}"),
        (Some(FleetOnly::NeedsYou), _) => "Needs you".to_owned(),
        (Some(FleetOnly::Working), _) => "Working".to_owned(),
        (Some(FleetOnly::Host { .. }), name) => {
            device(name.as_deref().unwrap_or_default()).to_owned()
        }
    };
    let ink = if it.on { ON_ACCENT } else { MUTED };
    let shown = middle(words(span(said, look.caption, ink)).lines(1))
        .height(look.grown(32.0))
        .pad_xy(16.0, 0.0)
        .round(8.0)
        .stiff();
    let shown = match it.on {
        true => shown.fill(ACCENT),
        false => shown.border(1.0, LINE).held(HELD),
    };
    shown
        .role(Role::RadioButton)
        .on(it.on)
        .press(offer(&it.pick))
}

pub fn from_frame(does: &PhoneOffer) -> Offer<Do> {
    match does {
        kit::Offer::Ready(intent) => Offer::Ready(intent.clone().into()),
        _ => Offer::Hidden,
    }
}
