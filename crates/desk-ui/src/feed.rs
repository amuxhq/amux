//! A chat's rows, and what stands around them in the same list: that older
//! ones are coming, messages on their way, what the agent is at.

use std::rc::Rc;

use app_core::feed::{self, FeedAct};
use app_core::files::FilesOf;
use app_core::kit::{ChatId, Shared};
use app_core::{
    Act, ActivityNotice, ChatPane, GroupState, Lands, OpenedAgent, Placement, Row, RowKind,
    SentPrompt, compaction_kind,
};
use gui::el::{Align, El, Offer, by_hand, column, mark, maybe, nothing, rich, row, words};
use gui::geom::rect;
use gui::list::{Go, Reading, RowId, Spot, To, list_of};
use gui::text::span;
use ui_format::{AttachmentView, ProsePart};
use wire::BlobRef;

use crate::chat::column_in;
use crate::does::Do;
use crate::icons;
use crate::message::{Message, bubble};
use crate::pictures::{Of, Pictures, drawn};
use crate::prose::{Leads, prose};
use crate::step::{RUN_LINE, RunLine, run_line, step, working};
use crate::theme::*;
use crate::words::{self as said, chat as says};

/// One entry of the list.
#[derive(Clone, PartialEq)]
enum Item {
    Row(Shared<Row>),
    /// The line of a run of steps, which stays where it is as the run opens
    /// and folds. The core says it on the step it stands at.
    Run(Shared<Row>),
    /// About the rows before the first of these.
    Older(String),
    Loading(String),
    NothingYet,
    /// A message of the person's that is not in the chat yet.
    Landing(SentPrompt),
    /// What the agent is at, where no row shows it.
    Activity {
        words: String,
        clock: Option<String>,
        more: Option<String>,
    },
}

impl Item {
    fn id(&self) -> RowId {
        match self {
            Item::Row(row) => RowId::of(&row.id),
            Item::Run(row) => RowId::of(("run", row.run.as_ref().map(|run| &run.last))),
            Item::Older(_) => RowId::of("older"),
            Item::Loading(_) => RowId::of("loading"),
            Item::NothingYet => RowId::of("nothing yet"),
            Item::Landing(prompt) => RowId::of(("landing", &prompt.input_id)),
            Item::Activity { .. } => RowId::of("activity"),
        }
    }
}

/// A row with all that is drawn of it.
#[derive(Clone, PartialEq)]
pub struct Shown {
    pub row: Shared<Row>,
    /// Its detail is open.
    pub open: bool,
    /// The agent is at it: how long it has been, where that is its own time.
    pub live: Option<Option<String>>,
    /// The next row is a step of the same run, or of the same group.
    pub goes_on: bool,
    /// The agent it started, as that stands now, and the way to its chat.
    pub opened: Option<OpenedAgent>,
    pub go: Offer<Do>,
    pub group: Option<GroupState>,
    pub of: Of,
    /// The device whose pages can be opened here.
    pub preview: Option<String>,
    /// The agent's own.
    pub device: String,
    /// The reader was taken here: how many times they have been taken
    /// anywhere.
    lit: u64,
}

impl Shown {
    pub fn act(&self, act: FeedAct) -> Do {
        Act::Feed(self.of.chat.clone(), act).into()
    }

    pub fn leads(&self) -> Leads {
        leads(&self.of.chat, &self.preview)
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

/// What an entry of the list is drawn from.
#[derive(PartialEq)]
struct Value {
    /// The chat's card stands beside the rows, where there is room.
    card: bool,
    what: What,
}

#[derive(PartialEq)]
enum What {
    Row(Box<Shown>),
    Run(RunLine),
    Landing {
        prompt: SentPrompt,
        caption: Option<String>,
        of: Of,
        leads: Leads,
    },
    Notice(Item),
}

/// The chat's rows, from its oldest to what the agent is at now.
pub fn feed(id: &ChatId, chat: &ChatPane, card: bool, now_ms: i64, pictures: &Pictures) -> El<Do> {
    let view = &chat.feed;
    let host = chat
        .agent
        .card
        .as_ref()
        .map(|card| said::device(&card.host));
    let host = host.unwrap_or("its device").to_owned();
    let items = Rc::new(items(chat, &host, now_ms));
    let jump = view.jump.as_ref();
    // Both count from the chat's start, so the later of the two is the one
    // to follow.
    let go = match jump {
        Some(jump) if view.to_newest == 0 || !view.following => Go {
            number: jump.number << 32 | view.to_newest,
            to: To::Row {
                row: RowId::of(&jump.row),
                at: Spot::Line(LANDS),
                glides: true,
            },
        },
        _ => Go {
            number: jump.map_or(0, |jump| jump.number) << 32 | view.to_newest,
            to: To::End,
        },
    };
    let left_at = view.left_at.as_ref().map(|spot| {
        let of = |row: &Row| row.id == spot.row;
        let there = |item: &&Item| match item {
            Item::Row(row) => of(row),
            Item::Run(row) => folded(row) && of(row),
            _ => false,
        };
        let row = items.iter().find(there);
        (row.map_or(RowId::of(&spot.row), Item::id), spot.below)
    });
    let list = list_of(
        ("chat", id),
        items,
        Item::id,
        value(id, chat, card, host, now_ms, pictures),
        drawn_item,
    );
    let list = list
        .follows()
        .pages()
        .about(48.0)
        .notices(|item| matches!(item, Item::Older(_) | Item::Loading(_)))
        .go(Some(go))
        .tells(reading(id, view.has_older));
    let list = match left_at {
        Some((row, below)) => list.starts(To::Row {
            row,
            at: Spot::Line(below as f32),
            glides: false,
        }),
        None => list,
    };
    list.el().pads([24.0, 0.0, 12.0, 0.0]).selects()
}

/// What the core hears of where the reader is.
fn reading(id: &ChatId, has_older: bool) -> impl Fn(Reading<'_, Item>) -> Vec<Do> + 'static {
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
                below: (reading.below + if folded(row) { 0.0 } else { RUN_LINE }) as i32,
            }),
            _ => None,
        });
        let newest = reading.at_end;
        let older = (reading.wants_before && has_older).then_some(FeedAct::Older);
        let acts = [FeedAct::Reading { newest, at }].into_iter().chain(older);
        acts.map(|act| Act::Feed(id.clone(), act).into()).collect()
    }
}

/// How far below the top a message the reader is taken to stands.
const LANDS: f32 = 58.0;

/// A step that shows as its run's line alone.
fn folded(row: &Row) -> bool {
    matches!(row.placement, Placement::Folded { kept: false, .. })
}

fn items(chat: &ChatPane, host: &str, now_ms: i64) -> Vec<Item> {
    let view = &chat.feed;
    let mut items = Vec::with_capacity(chat.rows.len() + 4);
    items.extend(says::older(view.older, host).map(Item::Older));
    if chat.rows.is_empty() && view.loading {
        items.push(Item::Loading(host.to_owned()));
    }
    if view.nothing_yet {
        items.push(Item::NothingYet);
    }
    // What the agent asks stands under the rows, with its answers.
    let asked = chat.asks.as_ref().map(|asks| &asks.card.item_key);
    let rows = chat.rows.iter().filter(|row| Some(&row.id) != asked);
    for row in rows {
        if matches!(
            row.placement,
            Placement::Under { .. } | Placement::Folded { .. }
        ) {
            items.push(Item::Run(row.clone()));
        }
        if !folded(row) {
            items.push(Item::Row(row.clone()));
        }
    }
    let landing = chat.composer.underway.iter();
    let landing = landing.filter(|it| it.prompt.lands == Lands::Feed);
    items.extend(landing.map(|it| Item::Landing(it.prompt.clone())));
    if let (Some(activity), None) = (&view.activity, &view.live) {
        let (words, clock) = says::activity(activity, now_ms);
        let jobs = chat.agent.card.as_ref().map_or(0, |it| it.background_jobs);
        let told = matches!(activity, ActivityNotice::BackgroundJobs { .. });
        let more = (jobs > 0 && !told).then(|| format!("{jobs} in background"));
        items.push(Item::Activity { words, clock, more });
    }
    items
}

/// Gathers what an entry shows, which is more than its own value.
fn value(
    id: &ChatId,
    chat: &ChatPane,
    card: bool,
    device: String,
    now_ms: i64,
    pictures: &Pictures,
) -> impl Fn(&[Item], usize) -> Value + 'static {
    let id = id.clone();
    let view = &chat.feed;
    let (expanded, agents, go_to) = (
        view.expanded.clone(),
        view.agents.clone(),
        view.go_to.clone(),
    );
    let live = view.live.as_ref().map(|live| {
        let activity = view.activity.as_ref().filter(|_| live.timed);
        let since = activity.map(|it| says::clock(began(it), now_ms));
        (live.row.clone(), since)
    });
    let jump = view.jump.clone();
    let preview = preview_of(chat);
    let in_rows = chat.rows.iter().flat_map(|row| files(row));
    let sent = chat.composer.underway.iter();
    let sent = sent.flat_map(|it| attached(&it.prompt.text));
    let here = pictures.among(in_rows.chain(sent));
    move |items, at| {
        let of = |files: Vec<&BlobRef>| Of {
            chat: id.clone(),
            here: here.only(files),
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
            Item::Run(row) => What::Run(RunLine {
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
            }),
            Item::Landing(prompt) => What::Landing {
                caption: says::underway(prompt.underway, &device),
                of: of(attached(&prompt.text).collect()),
                leads: leads(&id, &preview),
                prompt: prompt.clone(),
            },
            item => What::Notice(item.clone()),
        };
        Value { card, what }
    }
}

/// A step stands close to the step under it. What is read rather than looked
/// over, and what closes a turn, stands apart.
fn goes_on(row: &Row, next: Option<&Item>) -> bool {
    let step = |row: &Row| {
        !matches!(
            row.kind,
            RowKind::Prompt { .. }
                | RowKind::Prose { .. }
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
        RowKind::Prompt { text, .. } => &text[..],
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

fn drawn_item(value: &Value) -> El<Do> {
    let what = match &value.what {
        What::Row(shown) => row_of(shown),
        What::Run(line) => run_line(line),
        What::Landing {
            prompt,
            caption,
            of,
            leads,
        } => {
            let message = Message {
                parts: &prompt.text,
                caption: caption.clone(),
                open: false,
                toggle: None,
                of,
                leads,
            };
            bubble(&message, 0)
        }
        What::Notice(item) => notice(item),
    };
    let card = value.card;
    by_hand([what], move |room| {
        let (x, width, _) = column_in(room.width, card);
        let height = room.height_at(0, width);
        room.put(0, rect(x, 0.0, width, height));
        height
    })
}

fn row_of(shown: &Shown) -> El<Do> {
    let what = match &shown.row.kind {
        RowKind::Prompt { text, steered } => {
            let detail = FeedAct::Detail(shown.row.id.clone());
            let message = Message {
                parts: text,
                caption: steered.then(|| "steered".to_owned()),
                open: shown.open,
                toggle: Some(shown.act(detail)),
                of: &shown.of,
                leads: &shown.leads(),
            };
            bubble(&message, shown.lit)
        }
        RowKind::Prose {
            text, working_note, ..
        } => {
            let blocks = text.iter().filter_map(|part| match part {
                ProsePart::Text(text) => Some(&text.blocks[..]),
                ProsePart::Attachment(_) => None,
            });
            let blocks: Vec<_> = blocks.flatten().cloned().collect();
            let leads = shown.leads();
            let said = match working_note {
                true => crate::prose::aside(&blocks, &leads),
                false => prose(&blocks, &leads),
            };
            column([said]).pads([0.0, 0.0, 14.0, 0.0])
        }
        RowKind::TurnLine(line) => fold(
            shown,
            line.turn,
            says::turn_line(line),
            line.outcome == app_core::TurnEnding::Failed,
            line.work.then_some(line.open),
            says::unfolding(line.unreachable, line.failed, line.loading, &shown.device),
        ),
        RowKind::EarlierWork {
            turn,
            open,
            loading,
            unreachable,
            failed,
        } => fold(
            shown,
            *turn,
            "Earlier work".to_owned(),
            false,
            Some(*open),
            says::unfolding(*unreachable, *failed, *loading, &shown.device),
        ),
        RowKind::Compaction {
            tokens_before,
            tokens_after,
            automatic,
            idle,
        } => {
            let kind = compaction_kind(*idle, *automatic);
            rule(says::compaction(*tokens_before, *tokens_after, kind))
        }
        RowKind::Boundary { kind, cause } => rule(says::boundary(*kind, cause)),
        _ => step(shown),
    };
    let closing = maybe(shown.row.closing.as_ref(), |closing| {
        let ink = if closing.failed { FAILURE } else { SECONDARY };
        let said = words(span(closing.words.clone(), ROW, ink));
        column([said]).pads([0.0, 0.0, 14.0, 0.0])
    });
    column([what, closing])
}

/// The line of a turn whose work folds away under it.
fn fold(
    shown: &Shown,
    turn: u64,
    said: String,
    failed: bool,
    open: Option<bool>,
    state: Option<String>,
) -> El<Do> {
    let ink = if failed { FAILURE } else { SECONDARY };
    let line = row([
        // The face sits low in its line: this puts the middle of its letters
        // at the arrow's.
        words(span(said, READING, ink))
            .lines(1)
            .pads([0.0, 0.0, 4.0, 0.0]),
        maybe(open, |open| {
            let icon = if open {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            };
            mark(icon, 12.0, TERTIARY).hover_ink(SECONDARY)
        }),
        maybe(state, |state| words(span(state, SMALL, TERTIARY)).lines(1)),
    ])
    .gap(6.0)
    .height(20.0);
    let line = match open {
        Some(open) => {
            let what = match shown.row.kind {
                RowKind::EarlierWork { .. } => "the earlier work",
                _ => "the turn’s work",
            };
            let does = if open { "Hide" } else { "Show" };
            line.help(format!("{does} {what}"))
                .press(Offer::Ready(shown.act(FeedAct::Turn(turn))))
        }
        None => line,
    };
    column([line, column([]).height(1.0).fill(LINE)])
        .gap(10.0)
        .pads([10.0, 0.0, 14.0, 0.0])
}

/// Words in the middle of a line across the chat.
fn rule(said: String) -> El<Do> {
    let line = || column([]).height(1.0).fill(LINE).grow();
    row([
        line(),
        words(span(said, CAPTION, TERTIARY)).lines(1),
        line(),
    ])
    .gap(10.0)
    .height(38.0)
}

fn notice(item: &Item) -> El<Do> {
    let middle = |what: El<Do>| what.side(Align::Middle);
    match item {
        Item::Older(said) => {
            let said = words(span(said.clone(), SMALL, TERTIARY)).aside();
            column([middle(said)]).height(28.0)
        }
        Item::Loading(host) => {
            let said = format!("Loading chat from {host}…");
            let said = words(span(said, ROW, SECONDARY)).lines(1).aside();
            column([middle(row([working(), said]).gap(12.0).height(20.0))])
                .pads([39.0, 0.0, 1.0, 0.0])
        }
        Item::NothingYet => {
            let said = "Nothing here yet. Write to the agent below to start.";
            column([middle(words(span(said, ROW, TERTIARY)).aside())]).pads([39.0, 0.0, 1.0, 0.0])
        }
        Item::Activity {
            words: said,
            clock,
            more,
        } => {
            let even = ROW.even_digits();
            let mut spans = vec![span(said.clone(), ROW, SECONDARY)];
            for more in [clock, more].into_iter().flatten() {
                spans.push(span(format!("  {more}"), even, TERTIARY));
            }
            let dot = row([working()]).pad_xy(6.0, 0.0);
            row([dot, rich(spans).lines(1).aside()])
                .gap(12.0)
                .height(28.0)
                .pads([2.0, 0.0, 8.0, 0.0])
        }
        Item::Row(_) | Item::Run(_) | Item::Landing(_) => nothing(),
    }
}
