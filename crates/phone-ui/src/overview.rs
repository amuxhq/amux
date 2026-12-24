//! What is behind a chat's header: a card over the chat's foot that says
//! where the agent works, what it changed and what it has under way, the edge
//! it is pulled in by, and the agent's settings.

mod settings;

use app_core::card::{CardView, JobLine, LiveWork, RelatedAgent, StopQuestion, WorksIn};
use app_core::kit::ChatId;
use app_core::terminals::{TerminalItem, TerminalRunState, TerminalsView};
use app_core::{ChatPane, ChildStanding, ServerView, TaskLine, TaskMark, TasksView, Tool};
use app_phone::{PhoneIntent, PhonePage, PhoneScreen};
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{
    Align, El, Item, Offer, Opens, by_hand, column, layers, mark, maybe, nothing, rich, row,
    scroll, space, words,
};
use gui::geom::rect;
use gui::text::{Type, span};
use gui::window::Time;
use gui::window::accesskit::Role;
pub use settings::settings;
use ui_parts::look::{MEDIUM, SEMIBOLD};
use ui_parts::marks::provider_mark;
use ui_parts::said::{count_of, device, first_line, offer, plural};
use ui_parts::{card as says, fleet, icons, middle};
use wire::BackgroundKind;

use crate::FromApp;
use crate::controls::{Tone, button, buttons};
use crate::does::Do;
use crate::look::*;

/// Between the card's edge and what is in it, and between a row's icon and
/// its words.
const IN: f32 = 18.0;
const BETWEEN: f32 = 12.0;
/// Between the card and the end of the screen's room.
const FOOT: f32 = 10.0;
const COMES: Time = Time::from_millis(220);

/// The chat's page with its card over it, while that is open.
pub fn over(page: El<Do>, screen: &PhoneScreen, id: &ChatId, app: &FromApp) -> El<Do> {
    let chat = screen.chats.get(id);
    let open = chat.and_then(|chat| Some((chat, chat.card.as_ref().filter(|it| it.open)?)));
    let Some((chat, view)) = open else {
        return page;
    };
    let around = app.around;
    let [top, right, bottom, left] = around.clear();
    let scale = around.scale;
    let (width, height) = (around.width as f32 / scale, around.height as f32 / scale);
    // A glimpse of the chat is left beside it, but where the words need all
    // the room there is.
    let widest = if app.look.text >= 1.35 { 380.0 } else { 346.0 };
    let wide = (width - left - right - 2.0 * FLOATS_IN).min(widest);
    let turn: Offer<Do> = offer(&view.turn);
    let beside = layers([]).name("Close Overview").press(turn.clone());
    let what = by_hand([beside, card(id, chat, view, app)], move |room| {
        room.put(0, rect(0.0, 0.0, width, height));
        let ends = height - bottom - FOOT;
        let tall = room.height_at(1, wide).min(ends - top - 8.0);
        let x = width - right - FLOATS_IN - wide;
        room.put(1, rect(x, ends - tall, wide, tall));
        height
    });
    let what = what.width(width).height(height).comes_and_goes(COMES);
    page.opens(Opens::Middle, turn.ready().cloned(), what)
}

/// How long the card stands as it is: how long a job has run is said by the
/// second at first, then by the minute.
pub fn stands_for(screen: &PhoneScreen, id: &ChatId, now_ms: i64) -> Option<Time> {
    let card = screen.chats.get(id)?.card.as_ref().filter(|it| it.open)?;
    let ran = card
        .jobs
        .iter()
        .map(|it| (now_ms - it.started_at_ms).max(0));
    let next = ran.map(|ran| {
        let step = if ran < 60_000 { 1_000 } else { 60_000 };
        step - ran % step
    });
    let next = next.min()?;
    Some(Time::from_millis(next as u64))
}

fn card(id: &ChatId, chat: &ChatPane, view: &CardView, app: &FromApp) -> El<Do> {
    let look = app.look;
    let at = &view.works_in;
    let agent = chat.agent.card.as_ref();
    let files = PhonePage::Tool(id.clone(), Tool::Files);
    // An agent inside another works in that one's folder, whose files are the
    // other's, as its changes are.
    let has_files = !at.folder.is_empty() && (at.reviews || !at.repository);
    let mut rows = vec![
        head(look, chat, at),
        maybe(at.reviews.then_some(at), |at| changes(look, at)),
        maybe(has_files.then_some(files), |files| {
            let row = Row::new(look, icons::FOLDER, said(look, "Files", look.body, INK));
            row.opens("Files", Offer::Ready(PhoneIntent::Open(files).into()))
        }),
        maybe(view.parent.as_ref(), |it| parent(look, it)),
    ];
    let tasks = view.tasks.as_ref().filter(|it| !it.entries.is_empty());
    if let Some(all) = tasks {
        tasks_of(app, all, &mut rows);
    }
    if !view.servers.is_empty() || !view.jobs.is_empty() {
        // The servers are no part of the count, and a 0 over one would read
        // as an empty list.
        rows.push(heading(look, "Background", view.jobs.len()));
        rows.extend(view.servers.iter().map(|it| server(app, it)));
        for it in &view.jobs {
            rows.push(job(look, it, app.now.ms()));
            let asks = view.stopping.as_ref();
            let asks = asks.filter(|asks| asks.job.as_ref() == Some(&it.words));
            rows.extend(asks.map(|asks| stops(look, asks, it)));
        }
    }
    if !view.subagents.is_empty() || !view.over.is_empty() {
        rows.push(heading(look, "Subagents", view.subagents.len()));
        rows.extend(view.subagents.iter().map(|it| subagent(look, it)));
        if !view.over.is_empty() {
            let (fold, open) = folds(app, "finished", view.over.len(), icons::SETTLED);
            rows.push(fold);
            rows.extend(
                open.then_some(&view.over)
                    .into_iter()
                    .flatten()
                    .map(|it| subagent(look, it)),
            );
        }
    }
    rows.extend(chat.terminals.as_ref().map(|it| terminals(look, it)));
    let rows = column(rows).pad_xy(0.0, 8.0);
    let name = agent.map_or("Overview".to_owned(), |it| format!("Overview, {}", it.name));
    let card = layers([scroll(("card", id), rows).fades(RAISED)])
        .fill(RAISED)
        .border(look.hair, LINE)
        .round(PANEL)
        .clip()
        .name(name);
    match look.floating() {
        Some(shadow) => card.shadow(shadow),
        None => card,
    }
}

/// How tall a line's icon is, and how wide the column they stand in.
fn icon(look: &Look) -> f32 {
    look.grown(20.0).min(32.0)
}

/// Words of a row: one line, until the person reads so large that it would
/// hold a word or two.
fn said(look: &Look, said: &str, set: Type, ink: Shade) -> El<Do> {
    let said = words(span(said.to_owned(), set, ink));
    match look.text >= 1.5 {
        true => said,
        false => said.lines(1),
    }
}

/// A row of the card: an icon in the column every row's stands in, words, and
/// what stands at its end.
struct Row<'a> {
    look: &'a Look,
    icon: El<Do>,
    what: El<Do>,
    end: El<Do>,
    tall: f32,
}

impl<'a> Row<'a> {
    fn new(look: &'a Look, with: Drawing, what: El<Do>) -> Self {
        Self::marked(look, mark(with, icon(look), MUTED), what)
    }

    fn marked(look: &'a Look, icon: El<Do>, what: El<Do>) -> Self {
        Self {
            look,
            icon,
            what,
            end: nothing(),
            tall: 48.0,
        }
    }

    fn end(self, end: El<Do>) -> Self {
        Self { end, ..self }
    }

    fn el(self) -> El<Do> {
        let end = match self.end.is_nothing() {
            true => self.end,
            false => self.end.stiff(),
        };
        row([
            middle(self.icon).width(icon(self.look)).stiff(),
            self.what.grow(),
            end,
        ])
        .gap(BETWEEN)
        .least(0.0, self.tall)
        .pad_xy(IN, 5.0)
    }

    /// One that opens something, or folds what is under it.
    fn turns(self, chevron: Drawing, name: &str, does: Offer<Do>) -> El<Do> {
        let chevron = mark(chevron, self.look.grown(16.0).min(26.0), FAINT);
        let end = match self.end.is_nothing() {
            true => chevron,
            false => row([self.end, chevron]).gap(8.0),
        };
        let row = Self { end, ..self }.el();
        row.held(HELD).name(name).press(does)
    }

    fn opens(self, name: &str, does: Offer<Do>) -> El<Do> {
        self.turns(icons::CHEVRON_RIGHT, name, does)
    }
}

/// The branch, what it was made from and where the folder is, or the folder
/// itself outside a repository. Held, it copies what it names.
fn head(look: &Look, chat: &ChatPane, at: &WorksIn) -> El<Do> {
    let agent = chat.agent.card.as_ref();
    let on = agent.map_or("", |it| device(&it.host));
    let in_repository = agent.map_or("", |it| &*it.place);
    let mut parts = at.folder.split(['/', '\\']);
    let last = parts.rfind(|part| !part.is_empty());
    let (with, name, place) = match at.repository {
        true => (
            icons::GIT_BRANCH,
            at.branch.as_deref().unwrap_or("No branch"),
            place(at.base.as_deref(), in_repository, on),
        ),
        false => (
            icons::FOLDER,
            last.unwrap_or(&chat.agent.name),
            place(None, "", on),
        ),
    };
    let copies = |name: &str, what: &str| Item::Do {
        name: name.to_owned(),
        offer: Offer::Ready(Do::Copy(what.to_owned())),
        ticked: false,
        shortcut: None,
    };
    let branch = at.branch.as_ref().filter(|_| at.repository);
    let branch = branch.map(|branch| copies("Copy Branch", branch));
    let folder = Some(&at.folder).filter(|it| !it.is_empty());
    let folder = folder.map(|folder| copies("Copy Folder Path", folder));
    let spoken = [name, &place].into_iter().filter(|it| !it.is_empty());
    let spoken = spoken.collect::<Vec<_>>().join(", ");
    let what = column([
        said(look, name, look.body.weight(SEMIBOLD), INK).cut_middle(),
        maybe(Some(place).filter(|it| !it.is_empty()), |place| {
            said(look, &place, look.caption, MUTED)
        }),
    ]);
    let head = Row {
        tall: 60.0,
        ..Row::new(look, with, what.gap(1.0))
    };
    head.el()
        .role(Role::Heading)
        .name(spoken)
        .second_menu(branch.into_iter().chain(folder).collect())
}

/// "from main · amux on Studio", without what is not known.
fn place(base: Option<&str>, place: &str, on: &str) -> String {
    let at = match (place, on) {
        ("", "") => String::new(),
        ("", on) => format!("On {on}"),
        (place, "") => place.to_owned(),
        (place, on) => format!("{place} on {on}"),
    };
    let base = base.map(|base| format!("from {base}"));
    let at = Some(at).filter(|at| !at.is_empty());
    base.into_iter().chain(at).collect::<Vec<_>>().join(" · ")
}

fn changes(look: &Look, at: &WorksIn) -> El<Do> {
    let Some(changes) = &at.changes else {
        let none = said(look, "No changes yet", look.body, FAINT);
        return Row::marked(look, mark(icons::REVIEW, icon(look), FAINT), none).el();
    };
    let files = plural(changes.files as usize, "file changed", "files changed");
    let count = |sign: &str, count: u32, ink| {
        maybe((count > 0).then_some(count), |count| {
            words(span(format!("{sign}{count}"), look.mono, ink)).lines(1)
        })
    };
    let counts = row([
        count("+", changes.added, ADDED),
        count("−", changes.removed, REMOVED),
    ]);
    let named = format!(
        "{files}, {} added, {} removed",
        changes.added, changes.removed
    );
    Row::new(look, icons::REVIEW, said(look, &files, look.body, INK))
        .end(counts.gap(6.0))
        .opens(&named, offer(&at.review))
}

fn parent(look: &Look, it: &RelatedAgent) -> El<Do> {
    let name = fleet::name(&it.card);
    let waits = [it.card.attention, it.card.family_attention];
    let waits = waits.contains(&ui_state::Attention::NeedsYou);
    let what = rich([
        span("Started by ", look.body, MUTED),
        span(name.to_owned(), look.body, INK),
    ]);
    let what = if look.text >= 1.5 {
        what
    } else {
        what.lines(1)
    };
    Row::new(look, icons::ARROW_UP_LEFT, what)
        .end(maybe(waits.then_some(()), |()| needs_you(look)))
        .opens(&format!("Started by {name}"), offer(&it.go))
}

/// The mark of an agent that waits on the person.
fn needs_you(look: &Look) -> El<Do> {
    let side = look.grown(28.0).min(40.0);
    middle(mark(icons::NEEDS_YOU, side * 0.6, ACCENT))
        .size(side, side)
        .round(side / 2.0)
        .fill(ACCENT.alpha(36, 36))
}

/// Ruled off from what is over it.
fn heading(look: &Look, title: &str, count: usize) -> El<Do> {
    let count = Some(count).filter(|count| *count > 0);
    headed(look, title, count.map(|count| count.to_string()))
}

fn headed(look: &Look, title: &str, count: Option<String>) -> El<Do> {
    let spoken = match &count {
        Some(count) => format!("{title}, {count}"),
        None => title.to_owned(),
    };
    let title = words(span(title.to_owned(), look.caption.weight(MEDIUM), MUTED));
    let line = column([]).height(look.hair).fill(LINE);
    let count = maybe(count, |count| words(span(count, look.caption, FAINT)));
    let said = row([title, space(), count]);
    let said = said.role(Role::Heading).name(spoken);
    column([line, said]).gap(14.0).pads([8.0, IN, 2.0, IN])
}

/// How far along the list is, what is under way in the agent's own words, and
/// what is left. What is done is one line until asked for.
fn tasks_of(app: &FromApp, all: &TasksView, rows: &mut Vec<El<Do>>) {
    let look = app.look;
    let count = format!("{} of {}", all.done, all.total);
    rows.push(headed(look, "Tasks", Some(count)));
    rows.push(bar(&all.entries));
    let done = |it: &&TaskLine| it.mark == TaskMark::Done;
    let finished: Vec<_> = all.entries.iter().filter(done).collect();
    if !finished.is_empty() {
        let (fold, open) = folds(app, "done", finished.len(), icons::CIRCLE_CHECK);
        rows.push(fold);
        if open {
            rows.extend(finished.into_iter().map(|it| task(look, it, "")));
        }
    }
    let left = all.entries.iter().filter(|it| !done(it));
    rows.extend(left.map(|it| task(look, it, &all.current)));
}

/// A piece for each task: a done one full, the one under way half.
fn bar(all: &[TaskLine]) -> El<Do> {
    // A long list's pieces would be slivers: it is one bar.
    let (gap, round) = if all.len() <= 24 {
        (3.0, 2.0)
    } else {
        (0.0, 0.0)
    };
    let pieces = all.iter().map(|it| {
        let piece = |ink| column([]).height(4.0).fill(ink).round(round).grow();
        match it.mark {
            TaskMark::Done => piece(ACCENT),
            TaskMark::Todo => piece(LINE),
            TaskMark::Current => row([piece(ACCENT), column([]).grow()])
                .fill(ACCENT.alpha(66, 66))
                .round(round)
                .grow(),
        }
    });
    let bar = row(pieces.collect::<Vec<_>>()).gap(gap).round(2.0).clip();
    column([bar]).pads([8.0, IN, 6.0, IN])
}

/// Wraps rather than being cut: its words are all the row has to say.
fn task(look: &Look, it: &TaskLine, current: &str) -> El<Do> {
    let (with, icon_ink, ink, state) = match it.mark {
        TaskMark::Done => (icons::CIRCLE_CHECK, FAINT, FAINT, "Done"),
        TaskMark::Current => (icons::CIRCLE_DOT, ACCENT, INK, "Under way"),
        TaskMark::Todo => (icons::CIRCLE, FAINT, MUTED, "To do"),
    };
    let now = it.mark == TaskMark::Current;
    let said = match now && !current.is_empty() {
        true => current,
        false => &it.subject,
    };
    let set = if now {
        look.body.weight(MEDIUM)
    } else {
        look.body
    };
    row([
        mark(with, icon(look), icon_ink).stiff().name(state),
        words(span(said.to_owned(), set, ink)).grow(),
    ])
    .cross(Align::Start)
    .gap(BETWEEN)
    .pad_xy(IN, 9.0)
}

/// The one line that things which are over are, and whether it lists them.
fn folds(app: &FromApp, what: &'static str, count: usize, with: Drawing) -> (El<Do>, bool) {
    let look = app.look;
    let open = app.unfolded.contains(what);
    let title = format!("{count} {what}");
    let shown = said(look, &title, look.body, FAINT);
    let row = Row::marked(look, mark(with, icon(look), FAINT), shown);
    let turn = Offer::Ready(Do::Fold(what.to_owned()));
    (row.turns(chevron(open), &title, turn).on(open), open)
}

fn chevron(open: bool) -> Drawing {
    match open {
        true => icons::CHEVRON_UP,
        false => icons::CHEVRON_DOWN,
    }
}

/// Something opened under a row, set into the card.
fn well(what: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let well = column(what)
        .gap(2.0)
        .pad(14.0)
        .fill(INK.alpha(13, 13))
        .round(CARD);
    column([well]).pads([0.0, 14.0, 8.0, 14.0])
}

/// A tool server the agent is without; one that only waits to be signed in to
/// is not broken.
fn server(app: &FromApp, it: &ServerView) -> El<Do> {
    let look = app.look;
    let (with, icon_ink, ink) = match it.needs_auth {
        true => (icons::LOCK, MUTED, INK),
        false => (icons::TRIANGLE_ALERT, REMOVED, REMOVED),
    };
    let named = says::server(it);
    let shown = said(look, &named, look.body, ink);
    let row = Row::marked(look, mark(with, icon(look), icon_ink), shown);
    if it.error.is_empty() {
        return row.el();
    }
    let key = format!("server {}", it.name);
    let open = app.unfolded.contains(&key);
    let turn = Offer::Ready(Do::Fold(key));
    let error = open.then(|| {
        let error = words(span(it.error.clone(), look.small_mono, MUTED));
        well([error.selects()])
    });
    column([
        row.turns(chevron(open), &named, turn).on(open),
        maybe(error, |error| error),
    ])
}

/// A command the agent left running, or a watch its provider keeps, how long
/// it has run, and its own Stop.
fn job(look: &Look, it: &JobLine, now_ms: i64) -> El<Do> {
    let command = matches!(it.kind, BackgroundKind::Shell | BackgroundKind::Unspecified);
    let set = if command { look.mono } else { look.body };
    let ink = if it.stopping { FAINT } else { INK };
    let with = match it.kind {
        BackgroundKind::Monitor => icons::EYE,
        _ => icons::TERMINAL,
    };
    let first = first_line(&it.words);
    let ran = match it.stopping {
        true => says::STOPPING.to_owned(),
        false => fleet::age(now_ms - it.started_at_ms),
    };
    let ran = words(span(ran, look.detail.even_digits(), FAINT)).lines(1);
    let side = look.grown(32.0).min(44.0);
    let stop = middle(column([]).size(11.0, 11.0).round(2.5).fill(INK))
        .size(side, side)
        .round(side / 2.0)
        .fill(INK.alpha(18, 18))
        .held(HELD)
        .name(format!("Stop {first}"))
        .press(offer(&it.stop));
    let row = Row::new(look, with, said(look, first, set, ink)).end(row([ran, stop]).gap(8.0));
    let refused = maybe(it.refused.as_ref(), |why| {
        words(span(first_line(why).to_owned(), look.caption, REMOVED)).pads([
            0.0,
            IN,
            8.0,
            IN + icon(look) + BETWEEN,
        ])
    });
    column([row.el(), refused])
}

fn stops(look: &Look, asks: &StopQuestion, it: &JobLine) -> El<Do> {
    let title = format!("Stop {}?", first_line(&it.words));
    let answers = vec![
        button(look, "Stop", Tone::Destroys, offer(&asks.stop)),
        button(look, "Cancel", Tone::Beside, offer(&asks.keep)),
    ];
    well([
        words(span(title, look.body.weight(SEMIBOLD), INK)),
        words(span(says::KEEPS_RUNNING, look.detail, MUTED)),
        column([buttons(look, answers)]).pads([8.0, 0.0, 0.0, 0.0]),
    ])
}

fn subagent(look: &Look, it: &RelatedAgent) -> El<Do> {
    let provider = provider_mark(&it.card.provider, look.grown(17.0).min(28.0), INK);
    let provider = provider.unwrap_or_else(|| mark(icons::AGENT, icon(look), MUTED));
    let side = look.grown(19.0).min(30.0);
    let end = match it.standing {
        Some(ChildStanding::Waiting) => needs_you(look),
        Some(ChildStanding::Failed) => mark(icons::FAILED, side, REMOVED),
        Some(ChildStanding::Away) => mark(icons::OFFLINE, side, FAINT),
        Some(ChildStanding::Running | ChildStanding::Over) | None => nothing(),
    };
    let name = fleet::name(&it.card);
    let (ink, standing) = match it.standing {
        Some(ChildStanding::Over) => (MUTED, "Finished"),
        standing => (INK, says::standing(standing)),
    };
    Row::marked(look, provider, said(look, name, look.body, ink))
        .end(end)
        .opens(&format!("{name}, {standing}"), offer(&it.go))
}

fn terminals(look: &Look, view: &TerminalsView) -> El<Do> {
    if view.shells.is_empty() {
        return nothing();
    }
    let rows = view.shells.iter().map(|it| terminal(look, it));
    column(
        [heading(look, "Terminals", view.shells.len())]
            .into_iter()
            .chain(rows),
    )
}

/// A terminal in the agent's folder: its command, or else its name, and how
/// the command ended.
fn terminal(look: &Look, it: &TerminalItem) -> El<Do> {
    let running = it.state == TerminalRunState::Running;
    let command = !it.command.is_empty() && (running || it.exit_code.is_some());
    let (name, set) = match command {
        true => (first_line(&it.command), look.mono),
        false => (&*it.name, look.body),
    };
    let code = match it.state {
        TerminalRunState::Running => None,
        TerminalRunState::Prompt => it.exit_code,
        TerminalRunState::Exited => Some(it.exit_code.unwrap_or(0)),
    };
    let ended = maybe(code, |code| {
        let (said, ink) = match code {
            0 => ("exited", FAINT),
            _ => ("failed", REMOVED),
        };
        words(span(said, look.detail, ink)).lines(1)
    });
    Row::new(look, icons::TERMINAL, said(look, name, set, INK))
        .end(ended)
        .opens(name, offer(&it.show))
}

/// The card's edge at the side of the screen, there while something is under
/// way: it says what for a moment, then is a handle. It takes the accent only
/// where the person's turn has come.
pub fn edge(look: &Look, view: &CardView) -> El<Do> {
    let Some(live) = view.live.as_ref().filter(|_| !view.open) else {
        return nothing();
    };
    let (with, says) = match live {
        LiveWork::Waiting { name, count } => (
            icons::NEEDS_YOU,
            match (name.as_deref().filter(|name| !name.is_empty()), count) {
                (Some(name), _) => format!("{name} needs you"),
                (None, 1) => "A subagent needs you".to_owned(),
                (None, count) => format!("{count} subagents need you"),
            },
        ),
        LiveWork::Tasks { done, total } => (icons::LIST_CHECKS, format!("{done} of {total} tasks")),
        LiveWork::Subagents(count) => (icons::AGENT, count_of(*count, "subagent")),
        LiveWork::Background(count) => (icons::TERMINAL, format!("{count} in background")),
    };
    let (fill, line, ink, quiet) = match live.needs_you() {
        true => (ACCENT, ACCENT, ON_ACCENT, ON_ACCENT),
        false => (RAISED, LINE, INK, MUTED),
    };
    let set = Type::words(15.0 * look.text.min(1.35)).weight(MEDIUM);
    let named = format!("Overview, {says}");
    let grip = column([])
        .size(3.0, 16.0)
        .round(1.5)
        .fill(quiet.alpha(180, 180));
    let said = maybe(view.speaks.then_some(says), |says| {
        row([
            mark(with, 16.0, quiet).stiff(),
            words(span(says, set, ink)).cut_middle().most_width(190.0),
        ])
        .gap(7.0)
        .pads([0.0, 7.0, 0.0, 13.0])
        .comes_and_goes(COMES)
    });
    row([grip.stiff(), said])
        .height(40.0)
        .pads([0.0, 6.0, 0.0, 6.0])
        .fill(fill)
        .border(look.hair, line)
        .rounds([13.0, 0.0, 0.0, 13.0])
        .clip()
        .name(named)
        .press(offer(&view.turn))
}
