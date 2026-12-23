//! Immediate-mode layout of a chat's rows as the core hands them: each frame lays rows out from the anchor at the
//! known width until the feed is full, so heights are exact before
//! anything is painted and the cost is the rows on screen, not the window.
//!
//! The rows are the shared feed's (`app_core::feed`): only rows that draw,
//! in order, each placed in its run. A finished turn is folded there to
//! what opened it, its line and its answer unless the reader opened it;
//! a run to its one line unless opened; a live run to its newest step and
//! any still running, under a line of what the rest did. Layout picks the
//! terminal's drawing for each placement and draws a turn's closing words
//! under the row that carries them.

use std::collections::{HashMap, HashSet};

use app_core::feed::FeedRows;
use app_core::{Row, RowKind};
use ratatui::layout::Size;
use ratatui::text::Line;
use ui_state::Key;

use crate::chat::feed::{self, Header, LineHits, Placement};
use crate::chat::rows::{GroupLine, RowFacts, row_lines};
use crate::chat::selection::{FeedSelection, LineText, Piece, joined};
use crate::theme::Theme;
/// Fewer drawn rows than this above the screen asks for an older page.
pub const LOOKAHEAD: usize = 40;

/// The feed as the layout reads it: the core's rows, shared rather than
/// copied as they stream, and where each id sits.
#[derive(Clone, Debug, Default)]
pub struct Rows {
    pub rows: FeedRows,
    at: HashMap<Key, usize>,
}

impl Rows {
    /// The rows the core handed over now, the index of ids kept from
    /// `before` while no row came, went or moved: as a turn streams, only
    /// its newest row changes.
    pub fn new(feed: &FeedRows, before: Option<Rows>) -> Rows {
        let same_ids = before.as_ref().is_some_and(|before| {
            before.rows.len() == feed.len()
                && before
                    .rows
                    .iter()
                    .zip(feed.iter())
                    .all(|(was, now)| was.is(now) || was.id == now.id)
        });
        let at = match before {
            Some(before) if same_ids => before.at,
            _ => feed
                .iter()
                .enumerate()
                .map(|(at, row)| (row.id.clone(), at))
                .collect(),
        };
        Rows {
            rows: feed.clone(),
            at,
        }
    }

    /// An opened turn's work, or the running turn's earlier work, is
    /// still being read.
    pub fn loading(&self) -> bool {
        self.rows.iter().any(|row| match &row.kind {
            RowKind::TurnLine(line) => line.open && line.loading,
            RowKind::EarlierWork { open, loading, .. } => *open && *loading,
            _ => false,
        })
    }

    pub fn index(&self, key: &str) -> Option<usize> {
        self.at.get(key).copied()
    }

    /// Where the row at `at` sits, for a selection: see [`Place`].
    pub fn place(&self, at: usize) -> Place {
        let row = &self.rows[at];
        match row.kind {
            RowKind::TurnLine(_) | RowKind::EarlierWork { .. } => (
                at.checked_sub(1)
                    .map_or(row.order, |before| self.rows[before].order),
                1,
            ),
            _ => (row.order, 0),
        }
    }
}

/// Where a block sits in the feed, for a selection held across frames: its
/// row's order, and for a turn's line or the running turn's earlier work,
/// which share their order with what opened the turn, the order of the row
/// drawn before it and a half step after, so the line sorts between the
/// rows it is drawn between.
pub type Place = (u64, u8);

/// Where the reader is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    /// Following the newest row.
    #[default]
    Bottom,
    /// This row at the top of the feed, with `offset` of its lines above
    /// the screen.
    Top { key: Key, offset: usize },
    /// This row, the oldest drawn, `lead` blank lines below the top of the
    /// feed: a short chat held where it stood while what it shows grows.
    Lead { key: Key, lead: usize },
}

/// One drawn row: its key and its lines.
#[derive(Clone, Debug)]
pub struct Block {
    pub key: Key,
    /// Its row's index in the feed it was drawn from.
    pub at: usize,
    pub place: Place,
    pub row: Row,
    pub lines: Vec<Line<'static>>,
    /// What clicking along each line does, one entry per line.
    pub hits: Vec<LineHits>,
    /// How each line reads when copied.
    pub text: Vec<LineText>,
    /// Safe to reuse across frames when environment and `row` match.
    pub reusable: bool,
}

/// What a frame's layout produced.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    /// Exactly the feed's lines, top first; blank lines pad a short chat.
    pub lines: Vec<Line<'static>>,
    /// What clicking along each of `lines` does.
    pub hits: Vec<LineHits>,
    /// The drawn rows, top first, with how many of the first one's lines
    /// sit above the screen.
    pub blocks: Vec<Block>,
    pub top_offset: usize,
    /// Blank lines padding a short chat above its first row.
    pub pad: usize,
    /// The feed shows the newest row at its bottom.
    pub at_bottom: bool,
    /// The reader is within [`LOOKAHEAD`] rows of the oldest held and
    /// older history exists: an older page is wanted. The session picks
    /// its size.
    pub page: bool,
}

impl Laid {
    /// Which row's line each of `lines` is: none for the blank lines over
    /// a short chat or the live end under the rows.
    pub fn places(&self) -> Vec<Option<(Place, usize, LineText)>> {
        let mut out = vec![None; self.pad];
        let drawn = self.blocks.iter().flat_map(|block| {
            let lines = 0..block.lines.len();
            lines.map(|line| Some((block.place, line, block.text[line])))
        });
        out.extend(drawn.skip(self.top_offset));
        out.resize(self.lines.len(), None);
        out
    }

    /// The anchor that draws the feed exactly as it stands, whatever
    /// lands or leaves below its top row.
    pub fn held(&self) -> Option<Anchor> {
        let key = self.blocks.first()?.key.clone();
        Some(if self.pad > 0 {
            Anchor::Lead {
                key,
                lead: self.pad,
            }
        } else {
            Anchor::Top {
                key,
                offset: self.top_offset,
            }
        })
    }
}

/// The view state layout reads.
pub struct Frame<'a> {
    pub anchor: &'a Anchor,
    pub expanded: &'a HashSet<Key>,
    pub width: usize,
    pub height: usize,
    pub theme: Theme,
    pub leader: char,
    /// The feed's rows, as last read from the session.
    pub rows: &'a Rows,
    /// The step an ask in the composer's box points at: the box shows it,
    /// so the feed does not draw it twice.
    pub asking: Option<&'a Key>,
    /// Lines after the newest row, drawn by the caller and scrolled with
    /// the rest: the running turn's live end (your prompt on its way, the
    /// activity line).
    pub tail: &'a [Line<'static>],
    /// The step carrying the live mark: the one drawn as under way.
    pub live: Option<&'a Key>,
    /// How long that step has been at work, when its line says it.
    pub live_time: Option<&'a str>,
    /// A cell's size in pixels, on a terminal that draws images: images
    /// leave room for thumbnails.
    pub thumbnails: Option<Size>,
    /// How the agents the held rows open stand, from the fleet: the rows
    /// carry only which agent, so they change only with their items.
    pub agents: &'a app_core::ChatAgents,
    /// The agent's device by name, where a turn's line says it is away.
    pub host: Option<&'a str>,
    /// Blocks laid out on the previous frame under the same environment.
    pub prev: &'a [Block],
    /// Where the anchor's row was, should it have left the rows: the
    /// reader is held at the first row drawn after it.
    pub anchor_order: Option<u64>,
}

impl Frame<'_> {
    /// The agent `id` as the fleet has it.
    fn opened(&self, id: &[u8]) -> Option<app_core::OpenedAgent> {
        self.agents
            .agents
            .iter()
            .find(|opened| opened.agent.agent == id)
            .cloned()
    }

    /// Where a group's agents stand; none of them known when the fleet
    /// lists none yet.
    fn group_state(&self, group: &app_core::SubagentGroup) -> app_core::GroupState {
        self.agents
            .groups
            .iter()
            .find(|view| view.first == group.first)
            .map(|view| view.state.clone())
            .unwrap_or_else(|| app_core::GroupState {
                agents: group.agents.len() as u32,
                unknown: group.agents.len() as u32,
                ..app_core::GroupState::default()
            })
    }

    /// A row drawn on its own, outside the feed's turns: asks closed long
    /// ago, errors, boundaries and the other kinds the feed leaves as rows.
    fn row_block(&self, at: usize) -> Option<Block> {
        let row = &self.rows.rows[at];
        let expanded = self.expanded.contains(&row.id);
        let lines = row_lines(row, expanded, self.width, self.theme);
        if lines.is_empty() {
            return None;
        }
        let hits = vec![Vec::new(); lines.len()];
        let text = lines.iter().map(LineText::of).collect();
        Some(Block {
            key: row.id.clone(),
            at,
            place: self.rows.place(at),
            row: Row::clone(row),
            lines,
            hits,
            text,
            reusable: false,
        })
    }

    /// Whether a standalone row's rendered block depends solely on `row` and
    /// the frame's static layout environment (width, theme, leader, host)
    /// and carries no async syntax highlighting or attachment state.
    fn reusable_candidate(&self, row: &Row) -> bool {
        if row.run.is_some()
            || row.group.is_some()
            || row.opens.is_some()
            || self.asking == Some(&row.id)
            || self.expanded.contains(&row.id)
        {
            return false;
        }
        match &row.kind {
            RowKind::TurnLine(_) | RowKind::EarlierWork { .. } => true,
            RowKind::Prompt { text, .. } | RowKind::Prose { text, .. } => {
                text.iter().all(|part| match part {
                    ui_format::ProsePart::Text(md) => !has_code_block(&md.blocks),
                    ui_format::ProsePart::Attachment(_) => false,
                })
            }
            _ => false,
        }
    }

    /// The block for the feed's row at `at`, or None when the terminal
    /// draws nothing for it. Inside a run its placement picks the drawing:
    /// a step on its own line, under its run's line, the folded run's one
    /// line, or a failure a folded run keeps; outside one, text, asks and
    /// turn lines draw from [`feed`], and the rest keeps its own drawing.
    fn block(&self, at: usize) -> Option<Block> {
        let row = self.rows.rows.get(at)?;
        let reusable = self.reusable_candidate(row);
        if reusable
            && let Some(prev) = self
                .prev
                .iter()
                .find(|prev| prev.reusable && prev.key == row.id && prev.row == **row)
        {
            let mut block = prev.clone();
            block.at = at;
            block.place = self.rows.place(at);
            return Some(block);
        }
        if self.asking == Some(&row.id) {
            return self.asked_step(at);
        }
        let placement = match &row.run {
            Some(run) => {
                // Inside a run only its steps draw.
                if !feed::is_step(row) {
                    return None;
                }
                // The run's last step drawn: its newest, unless that is the
                // one the composer's box is asking about.
                let last =
                    run.is_last() || (run.recent == Some(1) && self.asking == Some(&run.last));
                // The step carrying the live mark is the bright one,
                // opened or not.
                let current = self.live == Some(&row.id);
                match &row.placement {
                    app_core::Placement::Folded { counts, kept, .. } => Placement::Folded {
                        run: run.clone(),
                        counts: counts.clone(),
                        kept: *kept,
                    },
                    app_core::Placement::Kept => Placement::Failed,
                    app_core::Placement::Under { counts, open, .. } => Placement::Step {
                        header: Some(Header {
                            run: run.clone(),
                            counts: counts.clone(),
                            open: *open,
                        }),
                        joined: !last,
                        current,
                    },
                    app_core::Placement::Own => Placement::Step {
                        header: None,
                        joined: !last,
                        current,
                    },
                }
            }
            None => {
                if matches!(row.kind, RowKind::TurnLine(_) | RowKind::EarlierWork { .. }) {
                    Placement::Plain
                } else if !matches!(
                    row.kind,
                    RowKind::Prompt { .. }
                        | RowKind::Prose { .. }
                        | RowKind::Thinking { .. }
                        | RowKind::Ask(_)
                ) && !feed::is_step(row)
                {
                    // Errors, boundaries and the rest draw as rows.
                    return self.under(at, self.row_block(at)?);
                } else if row.opens.is_some() || row.group.is_some() {
                    // A call that started an agent: drawn on its own, or
                    // as its group, which draws at its first call.
                    // An open group's calls sit together, as a run's steps.
                    let joined = row.group.as_ref().is_some_and(|group| {
                        group.open
                            && self.rows.rows.get(at + 1).is_some_and(|next| {
                                next.group
                                    .as_ref()
                                    .is_some_and(|next| next.first == group.first)
                            })
                    });
                    Placement::Call { joined }
                } else {
                    Placement::Plain
                }
            }
        };
        let expanded = self.expanded.contains(&row.id);
        let mut facts = RowFacts {
            leader: self.leader,
            thumbnails: self.thumbnails,
            host: self.host.map(str::to_owned),
            live_time: self
                .live_time
                .filter(|_| self.live == Some(&row.id))
                .map(str::to_owned),
            ..RowFacts::default()
        };
        if matches!(placement, Placement::Call { .. }) {
            facts.opened = row.opens.as_deref().and_then(|id| self.opened(id));
            facts.group = row
                .group
                .as_ref()
                .filter(|group| group.first == row.id)
                .map(|group| GroupLine {
                    state: self.group_state(group),
                    open: group.open,
                });
        }
        let drawn = feed::row_lines(row, &placement, expanded, &facts, self.width, self.theme)?;
        let text = drawn.line_text();
        self.under(
            at,
            Block {
                key: row.id.clone(),
                at,
                place: self.rows.place(at),
                row: Row::clone(row),
                lines: drawn.lines,
                hits: drawn.hits,
                text,
                reusable,
            },
        )
    }

    /// The block with the words a finished turn closes with under it, when
    /// its row carries them: before the blank that sets the block apart.
    fn under(&self, at: usize, mut block: Block) -> Option<Block> {
        let Some(closing) = &self.rows.rows[at].closing else {
            return Some(block);
        };
        let words = feed::turn_closing(closing, self.width, self.theme);
        let blank = block
            .lines
            .last()
            .is_some_and(|last| crate::text::line_width(last) == 0);
        let from = if blank {
            block.lines.len() - 1
        } else {
            block.lines.len()
        };
        for (offset, line) in words.into_iter().enumerate() {
            block.text.insert(from + offset, LineText::of(&line));
            block.hits.insert(from + offset, Vec::new());
            block.lines.insert(from + offset, line);
        }
        if !blank {
            block.lines.push(Line::default());
            block.hits.push(Vec::new());
            block.text.push(LineText::default());
        }
        Some(block)
    }

    /// The step the composer's box asks about, which the feed leaves to
    /// the box. Under way and folded, it may be the only step its run
    /// shows, carrying what the steps before it did: that line stays, so
    /// the work before the ask is not lost from view while the box asks.
    fn asked_step(&self, at: usize) -> Option<Block> {
        let row = &self.rows.rows[at];
        let run = row.run.clone().filter(|run| run.live)?;
        let app_core::Placement::Under {
            counts,
            open: false,
            ..
        } = &row.placement
        else {
            return None;
        };
        let drawn = feed::header_only(
            &Header {
                run: run.clone(),
                counts: counts.clone(),
                open: false,
            },
            self.width,
            self.theme,
        );
        let text = drawn.line_text();
        Some(Block {
            key: row.id.clone(),
            at,
            place: self.rows.place(at),
            row: Row::clone(row),
            lines: drawn.lines,
            hits: drawn.hits,
            text,
            reusable: false,
        })
    }

    pub fn layout(&self) -> Laid {
        let Some(head) = self.rows.rows.len().checked_sub(1) else {
            // The live end draws without a row above it: a new agent's first
            // message is on its way before the feed holds anything.
            return self.upward(0);
        };
        let mut laid = match self.anchored() {
            Some((at, offset, lead)) => self
                .downward(at, offset, lead)
                .unwrap_or_else(|| self.upward(head + 1)),
            None => self.upward(head + 1),
        };
        // Whether there is more is the core's to know: it is told the reader
        // came near the oldest row held.
        let top = laid.blocks.first().map_or(0, |block| block.at);
        laid.page = top < LOOKAHEAD;
        laid
    }

    /// The feed index, line offset and blank lead the anchor holds, when
    /// it is in history. A row that left the feed (its turn folded, say)
    /// holds its place by the first row drawn at or after its order.
    fn anchored(&self) -> Option<(usize, usize, usize)> {
        let (key, offset, lead) = match self.anchor {
            Anchor::Bottom => return None,
            Anchor::Top { key, offset } => (key, *offset, 0),
            Anchor::Lead { key, lead } => (key, 0, *lead),
        };
        if let Some(at) = self.rows.index(key) {
            return Some((at, offset, lead));
        }
        let order = self.anchor_order?;
        let at = self.rows.rows.iter().position(|row| row.order >= order)?;
        Some((at, 0, lead))
    }

    /// Fills the feed upward from the last of its first `rows` rows, newest
    /// at the bottom.
    fn upward(&self, rows: usize) -> Laid {
        let mut blocks = Vec::new();
        let mut total = self.tail.len();
        for at in (0..rows).rev() {
            if total >= self.height {
                break;
            }
            if let Some(block) = self.block(at) {
                total += block.lines.len();
                blocks.push(block);
            }
        }
        blocks.reverse();
        let top_offset = total.saturating_sub(self.height);
        let mut lines: Vec<Line<'static>> = blocks
            .iter()
            .flat_map(|block| block.lines.iter().cloned())
            .chain(self.tail.iter().cloned())
            .skip(top_offset)
            .collect();
        let mut hits: Vec<LineHits> = blocks
            .iter()
            .flat_map(|block| block.hits.iter().cloned())
            .chain(self.tail.iter().map(|_| Vec::new()))
            .skip(top_offset)
            .collect();
        let pad = self.height.saturating_sub(lines.len());
        if pad > 0 {
            let mut padded = vec![Line::default(); pad];
            padded.append(&mut lines);
            lines = padded;
            let mut padded = vec![Vec::new(); pad];
            padded.append(&mut hits);
            hits = padded;
        }
        Laid {
            lines,
            hits,
            blocks,
            top_offset,
            pad,
            at_bottom: true,
            ..Laid::default()
        }
    }

    /// Fills the feed downward from the anchor row, `lead` blank lines
    /// above it; None when what lies below it does not fill the feed, so
    /// the reader is at the bottom.
    fn downward(&self, from: usize, offset: usize, lead: usize) -> Option<Laid> {
        let head = self.rows.rows.len().checked_sub(1)?;
        let mut blocks = Vec::new();
        let mut total = 0usize;
        let mut reached_head = true;
        for at in from..=head {
            if let Some(block) = self.block(at) {
                total += block.lines.len();
                blocks.push(block);
            }
            if lead + total >= offset + self.height {
                reached_head = at == head;
                break;
            }
        }
        let offset = offset.min(
            blocks
                .first()
                .map_or(0, |b| b.lines.len().saturating_sub(1)),
        );
        // The live end follows the newest row.
        let tail = if reached_head { self.tail } else { &[] };
        let total = lead + total + tail.len();
        // What lies below fits exactly: that is the bottom too.
        if total < offset + self.height || (reached_head && total == offset + self.height) {
            return None;
        }
        let lines = std::iter::repeat_n(Line::default(), lead)
            .chain(blocks.iter().flat_map(|block| block.lines.iter().cloned()))
            .chain(tail.iter().cloned())
            .skip(offset)
            .take(self.height)
            .collect();
        let hits = std::iter::repeat_n(Vec::new(), lead)
            .chain(blocks.iter().flat_map(|block| block.hits.iter().cloned()))
            .chain(tail.iter().map(|_| Vec::new()))
            .skip(offset)
            .take(self.height)
            .collect();
        Some(Laid {
            lines,
            hits,
            blocks,
            top_offset: offset,
            pad: lead,
            at_bottom: false,
            ..Laid::default()
        })
    }

    /// The words between a selection's ends, wrapped lines rejoined. Rows
    /// scrolled out of view are drawn again to read them.
    pub fn selected_text(&self, selection: &FeedSelection) -> String {
        let (start, end) = selection.bounds();
        let mut pieces = Vec::new();
        for at in 0..self.rows.rows.len() {
            let place = self.rows.place(at);
            if place < start.place || place > end.place {
                continue;
            }
            let Some(block) = self.block(at) else {
                continue;
            };
            for (line_at, line) in block.lines.iter().enumerate() {
                if !selection.covers(place, line_at) {
                    continue;
                }
                let text = block.text[line_at];
                let piece = selection
                    .columns(place, line_at, text)
                    .map_or_else(String::new, |(from, to)| {
                        crate::text::columns(line, from, to)
                    });
                pieces.push(Piece {
                    text: piece,
                    join: text.join,
                    exact: text.exact,
                });
            }
        }
        joined(&pieces)
    }

    /// The anchor `lines` above (negative) or below the top of `laid`;
    /// Bottom once it would pass the newest row.
    pub fn scrolled(&self, laid: &Laid, delta: isize) -> Anchor {
        let Some(first) = laid.blocks.first() else {
            return Anchor::Bottom;
        };
        let mut at = first.at;
        let mut offset = laid.top_offset as isize + delta;
        let mut height = first.lines.len() as isize;
        while offset < 0 {
            let above = (0..at).rev().find_map(|above| self.block(above));
            let Some(block) = above else {
                offset = 0;
                break;
            };
            at = block.at;
            height = block.lines.len() as isize;
            offset += height;
        }
        while offset >= height {
            let below = (at + 1..self.rows.rows.len()).find_map(|below| self.block(below));
            let Some(block) = below else {
                return Anchor::Bottom;
            };
            offset -= height;
            at = block.at;
            height = block.lines.len() as isize;
        }
        let anchor = Anchor::Top {
            key: self.rows.rows[at].id.clone(),
            offset: offset as usize,
        };
        // Scrolling down to where the rest no longer fills the feed is
        // following again.
        if self.downward(at, offset as usize, 0).is_none() {
            return Anchor::Bottom;
        }
        anchor
    }
}

fn has_code_block(blocks: &[ui_format::ProseBlock]) -> bool {
    blocks.iter().any(|block| match block {
        ui_format::ProseBlock::Code { .. } => true,
        ui_format::ProseBlock::Quote { blocks } => has_code_block(blocks),
        ui_format::ProseBlock::List { items, .. } => {
            items.iter().any(|item| has_code_block(&item.blocks))
        }
        _ => false,
    })
}
