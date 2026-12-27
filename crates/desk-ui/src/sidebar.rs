//! The list of agents beside the chat: a way to a new one, the agents in the
//! core's order, those at work in a line each at the foot, and the way to
//! the settled ones and back.

use app_core::fleet::{AgentListView, AgentRow, AgentSection, FleetAct, NoAgents, Walk};
use app_core::kit::{KeysTarget, Shared};
use app_core::{Act, FieldId, SectionKind};
use app_desk::{DeskIntent, DeskScreen, SidebarAct};
use gui::el::{Align, El, Offer, column, layers, mark, maybe, nothing, row, space, words};
use gui::list::{Go, RowId, Spot, To, list_of};
use gui::text::span;
use gui::window::Key;

use crate::agent_row::{APART, LINE_TALL, Listed, Shape, about, agent_row};
use crate::asks::answers_by_key;
use crate::controls::{
    Controls, SLIDE, foot_row, line_across, listed as in_list, typed_in, waiting,
};
use crate::drawing::dashes;
use crate::fields::{line_field, search};
use crate::offers::home_offers;
use crate::sandboxes::sandbox_notices;
use crate::theme::*;
use crate::title::OpensIn;
use crate::words::fleet::line;
use crate::words::{Now, keys_said, offer};
use crate::{Do, icons, open_chat};

/// In room this tall.
pub fn agents(desk: &DeskScreen, tall: f32, opens: &OpensIn, now: &Now) -> El<Do> {
    let side = &desk.frame.sidebar;
    let Some(list) = &desk.pages.fleet else {
        return waiting("Loading agents");
    };
    let rows = |shape: Shape| {
        let rows = desk.agents.iter().filter(|row| match row.section {
            SectionKind::Working => shape == Shape::Working,
            // Among the others they are only while a search finds them.
            SectionKind::Closed => shape != Shape::Working,
            _ => shape == Shape::Card,
        });
        rows.cloned().collect::<Vec<_>>()
    };
    let shape = if side.settled {
        Shape::Settled
    } else {
        Shape::Card
    };
    let (listed, at_work) = (rows(shape), rows(Shape::Working));
    let middle = match (listed.is_empty(), at_work.is_empty()) {
        (false, _) => several(desk, "agents", listed, shape, opens, now).pads([4.0, 8.0, 8.0, 8.0]),
        (true, false) if !side.settled => space().grow_down(),
        (true, _) => nobody(list, side.settled),
    };
    let working = list.sections.iter();
    let working = working.clone().find(|it| it.kind == SectionKind::Working);
    let back = offer(&side.show_others);
    let whole = column([
        top(desk, list, opens.mac),
        new_agent(desk, opens.mac),
        middle,
        sandbox_notices(desk),
        home_offers(desk, tall),
        maybe(working, |it| {
            column([
                line_across(),
                heading(it),
                match at_work.is_empty() {
                    true => nothing(),
                    false => {
                        let tall = at_work_tall(at_work.len(), tall);
                        several(desk, "at work", at_work, Shape::Working, opens, now)
                            .pads([0.0, 8.0, 4.0, 8.0])
                            .height(tall)
                    }
                }
                .comes_and_goes(SLIDE),
            ])
        }),
        foot(desk, list),
    ]);
    // Nobody types here, so what the chat beside it asks is answered by the
    // keys its card shows. Behind tools or a list that has all the room it
    // is not there to be read.
    let covered = desk.frame.tools.as_ref();
    let covered = side.alone || covered.is_some_and(|tools| tools.open && tools.wide);
    let asked = open_chat(desk).filter(|_| !covered);
    let answer = asked.and_then(|(_, chat)| chat.asks.as_ref());
    let answer = answer.map(answers_by_key);
    // In the chat's place, Escape goes back to that.
    let enter = Do::from(DeskIntent::Sidebar(SidebarAct::Enter));
    let leaves = side.alone.then_some(enter);
    let whole = whole
        .name("Agents")
        .grow_down()
        .keys(move |press| match press.key {
            _ if let Some(answer) = answer.as_ref().and_then(|answer| answer(press)) => {
                Some(answer)
            }
            Key::Up => Some(DeskIntent::Sidebar(SidebarAct::Walk(Walk::Up)).into()),
            Key::Down => Some(DeskIntent::Sidebar(SidebarAct::Walk(Walk::Down)).into()),
            Key::Enter => Some(DeskIntent::Sidebar(SidebarAct::Enter).into()),
            Key::Escape => back.ready().cloned().or_else(|| leaves.clone()),
            _ => None,
        });
    typed_in(whole, KeysTarget::Agents, desk.pages.keys.as_ref())
}

/// Those at work have at most a third of the room, and then scroll.
fn at_work_tall(count: usize, room: f32) -> f32 {
    let under = 4.0;
    let all = count as f32 * (LINE_TALL + APART) + under;
    all.min((room / 3.0).max(LINE_TALL + under))
}

fn several(
    desk: &DeskScreen,
    key: &str,
    rows: Vec<Shared<AgentRow>>,
    shape: Shape,
    opens: &OpensIn,
    now: &Now,
) -> El<Do> {
    let (opens, now) = (opens.clone(), now.clone());
    let id = |row: &Shared<AgentRow>| RowId::of(&row.row.card.agent);
    let lit = desk.frame.sidebar.lit.clone();
    let open = rows
        .iter()
        .find(|row| Some(&row.row.card.agent) == lit.as_ref());
    // The one opened from elsewhere is brought into sight, once.
    let go = open.map(|row| {
        let to = To::Row {
            row: id(row),
            at: Spot::Near,
            glides: true,
        };
        Go::once(id(row), to)
    });
    let value = move |rows: &[Shared<AgentRow>], at: usize| {
        let row = &rows[at];
        let line = line(&row.row, &now);
        let said = line.as_ref().map(|(words, _)| words.clone());
        Listed {
            row: row.clone(),
            lit: Some(&row.row.card.agent) == lit.as_ref(),
            shape,
            about: about(row, said, now.ms()),
            line,
            opens: opens.clone(),
        }
    };
    let tall = if shape == Shape::Card { 74.0 } else { 30.0 };
    list_of(key, std::rc::Rc::new(rows), id, value, agent_row)
        .about(tall)
        .from_start()
        .go(go)
        .el()
}

/// The search as a plain row until it is used, so that an idle list holds
/// rows and not an empty box.
fn top(desk: &DeskScreen, list: &AgentListView, mac: bool) -> El<Do> {
    let side = &desk.frame.sidebar;
    let keys = keys_said("⌘F", mac);
    let title = |said: &'static str| words(span(said, ROW.weight(MEDIUM), SECONDARY)).lines(1);
    let shown = if side.settled {
        row([title("Settled")]).pad_xy(6.0, 0.0)
    } else if side.search {
        let act = |act| Act::Fleet(list.profile.clone(), act);
        let profile = list.profile.clone();
        let typed = move |edit| Act::Fleet(profile.clone(), FleetAct::Search(edit));
        let sidebar = |act| Some(DeskIntent::Sidebar(act).into());
        let field = line_field(("find agents", &list.profile), &list.search, BODY, typed)
            .on(Key::Enter, offer(&side.open_found).ready().cloned())
            .on(Key::Down, sidebar(SidebarAct::IntoList))
            .on(Key::Escape, sidebar(SidebarAct::LeaveSearch));
        let empty = list.search.words.text.is_empty();
        let at = KeysTarget::Field(FieldId::AgentSearch(list.profile.clone()));
        let clear = Offer::Ready(act(FleetAct::ShowAll).into());
        let wanted = desk.pages.keys.as_ref();
        search(field, "Search", empty, &keys, clear, at, wanted).grow()
    } else {
        row([mark(icons::SEARCH, 16.0, SECONDARY), title("Search")])
            .gap(8.0)
            .height(BUTTON)
            .grow()
            .pad_xy(6.0, 0.0)
            .lights()
            .round(CONTROL)
            .help(format!("Search agents ({keys})"))
            .press(Offer::Ready(DeskIntent::Sidebar(SidebarAct::Find).into()))
    };
    row([shown]).height(BAR).pad_xy(8.0, 0.0)
}

/// The way to the New Agent page: a message begun there and left is in
/// sight, and a press away.
fn new_agent(desk: &DeskScreen, mac: bool) -> El<Do> {
    let side = &desk.frame.sidebar;
    let waiting = desk.frame.waiting.as_deref();
    let keys = keys_said("⌘N", mac);
    let end = match waiting {
        Some(_) => "Draft".to_owned(),
        None => keys.clone(),
    };
    let name = match waiting {
        Some(waiting) => format!("New agent, draft: {waiting}"),
        None => "New agent".to_owned(),
    };
    let does = offer(&side.new_agent);
    let shown = row([
        mark(icons::NEW_AGENT, 16.0, SECONDARY),
        words(span(
            waiting.unwrap_or("New agent").to_owned(),
            ROW.weight(MEDIUM),
            TEXT,
        ))
        .lines(1),
        space(),
        words(span(end, SMALL, TERTIARY)).lines(1).stiff(),
    ])
    .gap(8.0)
    .height(34.0)
    .pad_xy(10.0, 0.0);
    let lit = side.lit.is_none() && desk.frame.chat.is_none();
    match does {
        Offer::Hidden => nothing(),
        does => column([in_list(shown, lit)
            .name(name)
            .help(format!("New agent ({keys})"))
            .press(does)])
        .pads([0.0, 8.0, 2.0, 8.0]),
    }
}

/// Why no agent is listed. Where there are none at all, the places the first
/// will take fade out down the list.
fn nobody(list: &AgentListView, settled: bool) -> El<Do> {
    let nothing_yet = matches!(list.nothing, Some(NoAgents::None { .. }));
    let said = match &list.nothing {
        Some(NoAgents::Unknown) => return waiting("Loading agents"),
        _ if settled => "Nothing settled yet.".to_owned(),
        Some(NoAgents::NoneFound) => {
            let words = &list.search.words.text;
            format!("No name, folder or device matches “{words}”. Chats aren’t searched.")
        }
        _ => "Your agents will show up here.".to_owned(),
    };
    let place = |fade: f32| {
        let bar = |width: f32, tall: f32| {
            column([])
                .size(width, tall)
                .round(tall / 2.0)
                .fill(WELL)
                .side(Align::Start)
        };
        let row = row([
            column([]).size(18.0, 18.0).round(5.0).fill(WELL),
            column([bar(112.0, 5.0), bar(72.0, 4.0).fade(0.6)]).gap(7.0),
        ])
        .gap(10.0)
        .height(52.0)
        .pad_xy(12.0, 0.0);
        layers([row, dashes(EDGE, CONTROL, 1.0, [4.0, 4.0])]).fade(fade)
    };
    let places = match nothing_yet && !settled {
        true => column([1.0, 0.65, 0.3].map(place))
            .gap(8.0)
            .pads([0.0, 0.0, 16.0, 0.0]),
        false => nothing(),
    };
    column([
        places,
        words(span(said, SMALL, TERTIARY))
            .lines_stand(Align::Middle)
            .side(Align::Middle),
    ])
    .grow_down()
    .pads([14.0, 8.0, 0.0, 8.0])
}

/// Over the agents at work, folding them and unfolding them.
fn heading(section: &AgentSection) -> El<Do> {
    let (chevron, stands) = match section.folded {
        true => (icons::CHEVRON_RIGHT, "Collapsed"),
        false => (icons::CHEVRON_DOWN, "Expanded"),
    };
    let shown = foot_row([
        mark(icons::WORKING, 14.0, TERTIARY),
        words(span("Working", SMALL.weight(MEDIUM), SECONDARY))
            .lines(1)
            .pads([0.0, 0.0, 0.0, 2.0]),
        space(),
        count(section.count),
        mark(chevron, 12.0, TERTIARY),
    ]);
    // What a search finds is never folded away, so there is nothing to do.
    let shown = match offer(&section.fold) {
        Offer::Hidden => shown,
        fold => shown.press(fold),
    };
    let name = format!("{} working, {stands}", section.count);
    column([shown.name(name)]).pads([4.0, 8.0, 4.0, 8.0])
}

fn count(count: u32) -> El<Do> {
    let set = SMALL.weight(MEDIUM).even_digits();
    words(span(count.to_string(), set, TERTIARY))
        .lines(1)
        .stiff()
}

/// Swaps the list for the other one: "Settled 4 ›", and from there
/// "‹ Agents 5".
fn foot(desk: &DeskScreen, list: &AgentListView) -> El<Do> {
    let side = &desk.frame.sidebar;
    let held = |settled: bool| -> u32 {
        let sections = list.sections.iter();
        let these = sections.filter(|it| (it.kind == SectionKind::Closed) == settled);
        these.map(|it| it.count).sum()
    };
    // While a search narrows them they count what it found, not what is there.
    let all = list.search.words.text.is_empty();
    let number = |of: u32| maybe(all.then_some(of), count);
    let named = |name: &str, of: u32| match all {
        true => format!("{name}, {of}"),
        false => name.to_owned(),
    };
    let title = |said: &'static str| words(span(said, SMALL.weight(MEDIUM), SECONDARY)).lines(1);
    let arrow = |icon| mark(icon, 12.0, TERTIARY);
    let (back, others) = (offer(&side.show_others), held(false));
    let (settled, away) = (offer(&side.show_settled), held(true));
    let shown = match (back, settled) {
        (Offer::Hidden, Offer::Hidden) => return nothing(),
        (Offer::Hidden, does) => foot_row([
            title("Settled"),
            space(),
            number(away),
            arrow(icons::CHEVRON_RIGHT),
        ])
        .name(named("Settled", away))
        .press(does),
        (does, _) => foot_row([
            arrow(icons::CHEVRON_LEFT),
            title("Agents"),
            space(),
            number(others),
        ])
        .name(named("Agents", others))
        .help("Back (Esc)")
        .press(does),
    };
    column([line_across(), column([shown]).pads([4.0, 8.0, 4.0, 8.0])])
}
