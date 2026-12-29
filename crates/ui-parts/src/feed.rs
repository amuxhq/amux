//! A chat's rows, and what stands around them in the same list: that older
//! ones are coming, messages on their way, what the agent is at. What each
//! entry is and what it is drawn from is here; an app draws them.

use app_core::card::CardAct;
use app_core::composer::ComposerAct;
use app_core::feed::{self, FeedAct, FeedRows};
use app_core::files::FilesOf;
use app_core::kit::{ChatId, Memo, Older, Shared};
use app_core::message::MessageAct;
use app_core::sandboxes::Lacks;
use app_core::{
    Act, ActivityNotice, AskBody, ChatPane, GroupState, Lands, OpenedAgent, Placement, Row,
    RowKind, RunClause, SentPrompt,
};
use gui::el::{El, Item as MenuItem, Offer};
use gui::list::{Go, List, Reading, RowId, Spot, To, list_of};
use ui_format::{AttachmentView, ProsePart};
use wire::BlobRef;

use crate::does::Does;
use crate::pictures::{All, Of, drawn};
use crate::prose::Leads;
use crate::said;

/// One entry of the list.
#[derive(Clone, PartialEq)]
pub enum Item {
    Row(Shared<Row>),
    /// The line of a run of steps, which stays where it is as the run opens
    /// and folds. The core says it on the step it stands at.
    Run(Shared<Row>),
    /// About the rows before the first of these.
    Older(Older),
    Loading,
    NothingYet,
    /// A message of the person's that is not in the chat yet.
    Landing(SentPrompt),
    /// What the agent is at, where no row shows it.
    Activity,
}

/// The entries of the chat last shown, with what they are of. A long chat's
/// are gone through once for each change of its rows, not for each frame,
/// and the list knows them for the same.
#[derive(Default)]
pub struct Entries(Memo<MadeOf, Vec<Item>>);

#[derive(Clone, PartialEq)]
struct MadeOf {
    before: Vec<Item>,
    rows: FeedRows,
    /// What the agent asks about.
    asked: Option<String>,
    after: Vec<Item>,
}

impl Item {
    pub fn id(&self) -> RowId {
        match self {
            Item::Row(row) => RowId::of(&row.id),
            Item::Run(row) => RowId::of(("run", row.run.as_ref().map(|run| &run.last))),
            Item::Older(_) => RowId::of("older"),
            Item::Loading => RowId::of("loading"),
            Item::NothingYet => RowId::of("nothing yet"),
            Item::Landing(prompt) => RowId::of(("landing", &prompt.input_id)),
            Item::Activity => RowId::of("activity"),
        }
    }
}

/// A row with all that is drawn of it.
#[derive(Clone, PartialEq)]
pub struct Shown<A> {
    pub row: Shared<Row>,
    /// Its detail is open.
    pub open: bool,
    /// The agent is at it: how long it has been, where that is its own time.
    pub live: Option<Option<String>>,
    /// The next row is a step of the same run, or of the same group.
    pub goes_on: bool,
    /// The agent it started, as that stands now, and the way to its chat.
    pub opened: Option<OpenedAgent>,
    pub go: Offer<A>,
    pub group: Option<GroupState>,
    pub of: Of,
    /// The device whose pages can be opened here.
    pub preview: Option<String>,
    /// The agent's own.
    pub device: String,
    /// The reader was taken here: how many times they have been taken
    /// anywhere.
    pub lit: u64,
}

impl<A: Does> Shown<A> {
    pub fn act(&self, act: FeedAct) -> A {
        Act::Feed(self.of.chat.clone(), act).into()
    }

    pub fn leads(&self) -> Leads {
        leads(&self.of.chat, &self.preview)
    }
}

/// The one line of a run of steps, over them or in their place.
#[derive(Clone, Debug, PartialEq)]
pub struct Run<A> {
    pub clauses: Vec<RunClause>,
    pub open: bool,
    /// The agent is at a step it folds away.
    pub works: bool,
    /// What it is the line of is under it.
    pub goes_on: bool,
    pub does: A,
}

/// A message of the person's on its way.
#[derive(Clone, PartialEq)]
pub struct Landing {
    pub prompt: SentPrompt,
    pub of: Of,
    pub leads: Leads,
    /// The agent's own.
    pub device: String,
}

/// What the agent is at, as it is seen now.
#[derive(Clone, PartialEq)]
pub struct AtWork {
    pub notice: ActivityNotice,
    /// What it left running besides.
    pub jobs: u32,
    /// What could not be brought to its sandbox, which is said under it.
    pub lacks: Option<Lacks>,
    pub now_ms: i64,
}

/// What an entry of the list is drawn from.
#[derive(PartialEq)]
pub enum What<A> {
    Row(Box<Shown<A>>),
    Run(Box<Run<A>>),
    Landing(Box<Landing>),
    Activity(Option<Box<AtWork>>),
    /// About the rows before the first, which the agent's device has.
    Older(Older, String),
    Loading(String),
    NothingYet,
}

/// How an app draws an entry: from what it is, and what the app draws all of
/// them with, such as its look.
type Draw<A, X> = fn(&X, &What<A>) -> El<A>;

struct Value<A, X> {
    with: X,
    what: What<A>,
    draw: Draw<A, X>,
}

impl<A: PartialEq, X: PartialEq> PartialEq for Value<A, X> {
    fn eq(&self, other: &Self) -> bool {
        self.with == other.with && self.what == other.what
    }
}

/// A chat to draw the rows of.
pub struct Feed<'a> {
    pub id: &'a ChatId,
    pub chat: &'a ChatPane,
    pub entries: &'a Entries,
    pub pictures: All,
    pub now_ms: i64,
    /// How far below the top a message the reader is taken to stands.
    pub lands: f32,
    /// How tall the line of a run is over its first step.
    pub run_line: f32,
    /// A plan to approve is read here, as the card that asks about it does
    /// not show it.
    pub shows_plans: bool,
}

/// The chat's rows, from its oldest to what the agent is at now, each drawn
/// by `draw` from what it is and `with`.
pub fn feed<A: Does, X: Clone + PartialEq + 'static>(
    feed: Feed<'_>,
    with: X,
    draw: Draw<A, X>,
) -> List<A, Item> {
    let Feed { id, chat, .. } = feed;
    let view = &chat.feed;
    let edge_speaks = chat.card.as_ref().is_some_and(|card| card.speaks);
    let items = feed.entries.of(chat, feed.shows_plans);
    let jump = view.jump.as_ref();
    let to = match jump {
        Some(jump) if view.to_newest == 0 || !view.following => To::Row {
            row: RowId::of(&jump.row),
            at: Spot::Line(feed.lands),
            glides: true,
        },
        _ => To::End,
    };
    // Both count what was asked for, so either asks anew.
    let go = Go::once((jump.map(|jump| jump.number), view.to_newest), to);
    let list = list_of(
        ("chat", id),
        items,
        Item::id,
        value(id, chat, (with, draw), feed.now_ms, feed.pictures),
        |value: &Value<A, X>| (value.draw)(&value.with, &value.what),
    );
    let list = list
        .follows()
        .pages()
        .about(48.0)
        .notices(|item| matches!(item, Item::Older(_) | Item::Loading))
        .go(Some(go))
        .tells(reading(id, view.has_older, edge_speaks, feed.run_line));
    match view.left_at.spot.clone() {
        Some(spot) => list.starts(move |items| To::Row {
            row: shows(items, &spot.row),
            at: Spot::Line(spot.below as f32),
            glides: false,
        }),
        None => list,
    }
}

/// The device whose pages this chat can open here.
pub fn preview_of(chat: &ChatPane) -> Option<String> {
    chat.previews.as_ref()?.device.clone()
}

pub fn leads(chat: &ChatId, preview: &Option<String>) -> Leads {
    Leads {
        files: FilesOf::Agent(chat.clone()),
        chat: Some(chat.clone()),
        preview: preview.clone(),
    }
}

/// What a menu over words selected in the chat offers before Copy.
pub fn replies<A: Does>(id: &ChatId, words: &str) -> Vec<MenuItem<A>> {
    let quote = MessageAct::Quote {
        words: words.to_owned(),
        at: None,
    };
    let reply = Act::Composer(id.clone(), ComposerAct::Write(quote));
    let reply = MenuItem::new("Reply", Offer::Ready(reply.into()));
    vec![reply, MenuItem::Line]
}

/// What the core hears of where the reader is.
fn reading<A: Does>(
    id: &ChatId,
    has_older: bool,
    edge_speaks: bool,
    run_line: f32,
) -> impl Fn(Reading<'_, Item>) -> Vec<A> + 'static {
    let id = id.clone();
    move |reading| {
        let at = reading.row.and_then(|item| match item {
            Item::Row(row) => Some(feed::Spot {
                row: row.id.clone(),
                below: reading.below as i32,
            }),
            // Told as its step's place, which is under the line where it
            // shows at all.
            Item::Run(row) => Some(feed::Spot {
                row: row.id.clone(),
                below: (reading.below + if folded(row) { 0.0 } else { run_line }) as i32,
            }),
            _ => None,
        });
        let newest = reading.at_end;
        let older = (reading.wants_before && has_older).then_some(FeedAct::Older);
        let place = match reading.by_reader {
            true => FeedAct::Reading { newest, at },
            false => FeedAct::Shows { newest, at },
        };
        // One who stays at the end has not moved, though it does as rows come.
        let moves = reading.by_reader && !reading.rests && !newest;
        let gone_on = (edge_speaks && moves).then(|| Act::Card(id.clone(), CardAct::GoneOn));
        let acts = [place].into_iter().chain(older);
        let acts = acts.map(|act| Act::Feed(id.clone(), act));
        acts.chain(gone_on).map(A::from).collect()
    }
}

/// A step that shows as its run's line alone.
fn folded(row: &Row) -> bool {
    matches!(row.placement, Placement::Folded { kept: false, .. })
}

impl Entries {
    fn of(&self, chat: &ChatPane, shows_plans: bool) -> Shared<Vec<Item>> {
        let view = &chat.feed;
        let loading = chat.rows.is_empty() && view.loading;
        let older = (view.older != Older::Idle).then_some(Item::Older(view.older));
        let loading = loading.then_some(Item::Loading);
        let nothing = view.nothing_yet.then_some(Item::NothingYet);
        let landing = chat.composer.underway.iter();
        let landing = landing.filter(|it| it.prompt.lands == Lands::Feed);
        let landing = landing.map(|it| Item::Landing(it.prompt.clone()));
        let works = view.activity.is_some() && view.live.is_none();
        let asked = chat.asks.as_ref().map(|asks| &asks.card);
        let asked =
            asked.filter(|card| !(shows_plans && matches!(card.body, AskBody::Plan { .. })));
        let from = MadeOf {
            before: older.into_iter().chain(loading).chain(nothing).collect(),
            rows: chat.rows.clone(),
            asked: asked.map(|card| card.item_key.clone()),
            after: landing.chain(works.then_some(Item::Activity)).collect(),
        };
        self.0.get(from.clone(), || {
            let rows = from.rows.iter();
            let rows = rows.flat_map(|row| entries(row, from.asked.as_ref()));
            let around = from.before.len() + from.after.len();
            let mut items = Vec::with_capacity(from.rows.len() + around);
            items.extend(from.before.iter().cloned());
            items.extend(rows);
            items.extend(from.after.iter().cloned());
            items
        })
    }
}

/// The entry that shows a row, or the line of the run it is folded in.
fn shows(items: &[Item], row: &str) -> RowId {
    let of = |it: &Row| it.id == row;
    let there = |item: &&Item| match item {
        Item::Row(row) => of(row),
        Item::Run(row) => folded(row) && of(row),
        _ => false,
    };
    let found = items.iter().find(there);
    found.map_or(RowId::of(row), Item::id)
}

/// A row as entries of the list: the line of the run it is in, where it has
/// one, and itself. What the agent asks about stands under the rows, with its
/// answers; what the run did before that is still said.
fn entries(row: &Shared<Row>, asked: Option<&String>) -> impl Iterator<Item = Item> + use<> {
    let run = matches!(
        row.placement,
        Placement::Under { .. } | Placement::Folded { .. }
    );
    let own = !folded(row) && Some(&row.id) != asked;
    let run = run.then(|| Item::Run(row.clone()));
    run.into_iter().chain(own.then(|| Item::Row(row.clone())))
}

/// Gathers what an entry shows, which is more than its own value.
fn value<A: Does, X: Clone + 'static>(
    id: &ChatId,
    chat: &ChatPane,
    (with, draw): (X, Draw<A, X>),
    now_ms: i64,
    pictures: All,
) -> impl Fn(&[Item], usize) -> Value<A, X> + 'static {
    let id = id.clone();
    let view = &chat.feed;
    let (expanded, agents, go_to) = (
        view.expanded.clone(),
        view.agents.clone(),
        view.go_to.clone(),
    );
    let live = view.live.as_ref().map(|live| {
        let activity = view.activity.as_ref().filter(|_| live.timed);
        let since = activity.map(|it| said::clock(began(it), now_ms));
        (live.row.clone(), since)
    });
    let jump = view.jump.clone();
    let preview = preview_of(chat);
    let card = chat.agent.card.as_ref();
    let device = card.map(|card| said::device(&card.host));
    let device = device.unwrap_or("its device").to_owned();
    let jobs = card.map_or(0, |card| card.background_jobs);
    let activity = view.activity.clone();
    let lacks = chat.sandbox_lacks.clone();
    move |items, at| {
        let of = |files: Vec<&BlobRef>| Of {
            chat: id.clone(),
            here: pictures.among(files),
        };
        let what = match &items[at] {
            Item::Row(row) => {
                let live = live.as_ref().filter(|(live, _)| *live == row.id);
                let opened = row.opens.as_ref();
                let opened = opened.and_then(|opens| {
                    let mut agents = agents.agents.iter();
                    agents.find(|it| it.agent.agent == *opens)
                });
                let go = opened.and_then(|opened| {
                    let go = go_to.iter().find(|go| go.agent == opened.agent)?;
                    Some(said::offer(&go.go))
                });
                let group = row.group.as_ref().and_then(|group| {
                    let mut groups = agents.groups.iter();
                    groups.find(|it| it.first == group.first)
                });
                let lit = jump.as_ref().filter(|jump| jump.row == row.id);
                What::Row(Box::new(Shown {
                    open: expanded.contains(&row.id),
                    live: live.map(|(_, since)| since.clone()),
                    goes_on: goes_on(row, items.get(at + 1)),
                    opened: opened.cloned(),
                    go: go.unwrap_or(Offer::Hidden),
                    group: group.map(|it| it.state.clone()),
                    of: of(files(row).collect()),
                    preview: preview.clone(),
                    device: device.clone(),
                    lit: lit.map_or(0, |jump| jump.number),
                    row: row.clone(),
                }))
            }
            Item::Run(row) => What::Run(Box::new(Run {
                clauses: match &row.placement {
                    Placement::Under { clauses, .. } | Placement::Folded { clauses, .. } => {
                        clauses.clone()
                    }
                    Placement::Own | Placement::Kept => Vec::new(),
                },
                open: matches!(row.placement, Placement::Under { open: true, .. }),
                works: folded(row) && matches!(&live, Some((live, None)) if *live == row.id),
                goes_on: goes_on(row, items.get(at + 1)),
                does: Act::Feed(id.clone(), FeedAct::Run(row.id.clone())).into(),
            })),
            Item::Landing(prompt) => What::Landing(Box::new(Landing {
                of: of(attached(&prompt.text).collect()),
                leads: leads(&id, &preview),
                device: device.clone(),
                prompt: prompt.clone(),
            })),
            Item::Activity => What::Activity(activity.clone().map(|notice| {
                Box::new(AtWork {
                    notice,
                    jobs,
                    lacks: lacks.clone(),
                    now_ms,
                })
            })),
            Item::Older(older) => What::Older(*older, device.clone()),
            Item::Loading => What::Loading(device.clone()),
            Item::NothingYet => What::NothingYet,
        };
        Value {
            with: with.clone(),
            what,
            draw,
        }
    }
}

/// A step stands close to the step under it. What is read rather than looked
/// over, what the person did, and what closes a turn, stand apart.
fn goes_on(row: &Row, next: Option<&Item>) -> bool {
    let step = |row: &Row| {
        !matches!(
            row.kind,
            RowKind::Prompt { .. }
                | RowKind::Prose { .. }
                | RowKind::KeyAnswer { .. }
                | RowKind::TurnLine(_)
                | RowKind::EarlierWork { .. }
                | RowKind::Compaction { .. }
                | RowKind::Boundary { .. }
                | RowKind::Hidden
        )
    };
    matches!(next, Some(Item::Row(next) | Item::Run(next)) if step(row) && step(next))
}

/// The pictures a row draws.
fn files(row: &Row) -> impl Iterator<Item = &BlobRef> {
    let image = match &row.kind {
        RowKind::Image { image, .. } => image.as_ref(),
        _ => None,
    };
    let parts = match &row.kind {
        RowKind::Prompt { text, .. } | RowKind::Prose { text, .. } => &text[..],
        _ => &[],
    };
    image.into_iter().chain(attached(parts))
}

fn attached(parts: &[ProsePart]) -> impl Iterator<Item = &BlobRef> {
    parts.iter().filter_map(|part| match part {
        ProsePart::Attachment(view @ (AttachmentView::Image(_) | AttachmentView::Video(_))) => {
            drawn(view)
        }
        _ => None,
    })
}

/// When what the agent does now began.
pub fn began(activity: &ActivityNotice) -> i64 {
    match activity {
        ActivityNotice::Working { since_ms }
        | ActivityNotice::StartingSandbox { since_ms, .. }
        | ActivityNotice::Thinking { since_ms }
        | ActivityNotice::Running { since_ms, .. }
        | ActivityNotice::SubagentsWorking { since_ms, .. }
        | ActivityNotice::SubagentsWaiting { since_ms, .. }
        | ActivityNotice::BackgroundJobs { since_ms, .. }
        | ActivityNotice::Compacting { since_ms }
        | ActivityNotice::SafetyCheck { since_ms }
        | ActivityNotice::Retrying { since_ms, .. } => *since_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_done_before_an_ask_is_said_over_it() {
        let step = Shared::new(Row {
            id: "row".to_owned(),
            order: 1,
            at_ms: 0,
            kind: RowKind::Hidden,
            run: None,
            placement: Placement::Under {
                counts: Default::default(),
                clauses: Vec::new(),
                open: false,
            },
            decision: None,
            attention: false,
            opens: None,
            reads: None,
            group: None,
            closing: None,
        });
        let there = |asked| {
            let all = entries(&step, asked);
            let kinds = all.map(|item| matches!(item, Item::Run(_)));
            kinds.collect::<Vec<_>>()
        };
        assert_eq!(there(None), [true, false]);
        assert_eq!(there(Some(&"row".to_owned())), [true]);
    }
}
