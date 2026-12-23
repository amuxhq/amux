//! Markdown as it is read: an agent's words, a plan, a file of prose. How it
//! is set is the same in every app, by the proportions in `docs/PROSE.md`.

use std::time::Duration;

use app_core::Act;
use app_core::feed::FeedAct;
use app_core::files::{FilesAct, FilesOf};
use app_core::kit::ChatId;
use app_core::previews::PreviewsAct;
use gui::brush::Drawing;
use gui::code::code;
use gui::color::Shade;
use gui::el::{
    Align, El, Item, Link, Offer, by_hand, by_hand_wide, column, layers, mark, nothing, rich, row,
    sideways, words,
};
use gui::geom::rect;
use gui::layout::Placing;
use gui::text::{Span, Type, span};
use gui::window::accesskit::Role;
use ui_format::{FileLink, InlineRun, ProseBlock, ProseItem, TableAlign};

use crate::code::inks;
use crate::does::Do;
use crate::theme::*;
use crate::{icons, middle};

/// Between blocks.
const APART: f32 = 11.0;
const ABOVE_HEADING: f32 = 18.0;
const BELOW_HEADING: f32 = 6.0;
const AROUND_RULE: f32 = 17.0;
/// Between the items of a list written without blank lines.
const CLOSE: f32 = 3.0;
const LEADING: f32 = 5.0;
/// A list's markers have at least this, and its words start so far after.
const MARKERS: f32 = 12.0;
const AFTER_MARKER: f32 = 7.0;
const TABLE: Type = READING.sized(14.0);
const CELLS_APART: f32 = 18.0;
const CELL_ABOVE: f32 = 6.0;
/// Code no longer than this keeps to one line, spaces and all.
const SHORT_CODE: usize = 24;
pub const COPIED: Duration = Duration::from_millis(1500);

/// Where the links in it lead.
#[derive(Clone, Debug, PartialEq)]
pub struct Leads {
    /// Whose files the paths in it are.
    pub files: FilesOf,
    /// The chat it is in: an address there may be of the agent's own device.
    pub chat: Option<ChatId>,
    /// The device whose pages can be opened here, by name.
    pub preview: Option<String>,
}

impl Leads {
    pub fn file(&self, link: &FileLink) -> Do {
        let open = FilesAct::Open {
            link: link.clone(),
            aside: false,
        };
        Act::Files(self.files.clone(), open).into()
    }

    /// The file a step changed, at the change.
    pub fn changed(&self, link: &FileLink) -> Do {
        Act::Files(self.files.clone(), FilesAct::OpenStep(link.clone())).into()
    }

    fn web(&self, url: &str) -> Do {
        match &self.chat {
            Some(chat) => Act::Feed(chat.clone(), FeedAct::Link(url.to_owned())).into(),
            None => Do::Open(url.to_owned()),
        }
    }

    fn to_web(&self, url: &str) -> Link<Do> {
        let item = |name: String, does: Do| Item::Do {
            name,
            offer: Offer::Ready(does),
            ticked: false,
            shortcut: None,
        };
        let mut menu = vec![item("Open Link".to_owned(), self.web(url))];
        let is_page = !scheme(url).eq_ignore_ascii_case("mailto");
        if let (Some(chat), Some(device), true) = (&self.chat, &self.preview, is_page) {
            let url = url.to_owned();
            let open = Act::Previews(chat.clone(), PreviewsAct::AsPreview { url });
            menu.push(item(format!("Open as Preview on {device}"), open.into()));
        }
        menu.push(item("Copy Link".to_owned(), Do::Copy(url.to_owned())));
        Link {
            press: Offer::Ready(self.web(url)),
            help: url.to_owned(),
            menu,
        }
    }
}

fn scheme(url: &str) -> &str {
    url.split_once(':').map_or("", |(scheme, _)| scheme)
}

/// Whether an address an agent wrote is opened. Words it read somewhere may
/// have put it there, and any other scheme is a command to whichever app
/// takes it.
fn opens(url: &str) -> bool {
    let schemes = ["https", "http", "mailto"];
    schemes
        .iter()
        .any(|it| scheme(url).eq_ignore_ascii_case(it))
}

/// How words are set, apart from what is said of some of them.
#[derive(Clone, Copy)]
struct Look {
    set: Type,
    ink: Shade,
    /// A step back from the words around it, or as loud where those are
    /// quiet themselves.
    code: Shade,
}

const LOUD: Look = Look {
    set: READING,
    ink: PROSE,
    code: SECONDARY,
};
/// The person's own words.
const SAID: Look = Look { ink: TEXT, ..LOUD };
const QUIET_LOOK: Look = Look {
    set: READING,
    ink: SECONDARY,
    code: PROSE,
};

/// What an agent wrote.
#[track_caller]
pub fn prose(blocks: &[ProseBlock], leads: &Leads) -> El<Do> {
    stack(blocks, LOUD, APART, leads)
}

/// What an agent wrote on its way, quieter than its answer.
#[track_caller]
pub fn aside(blocks: &[ProseBlock], leads: &Leads) -> El<Do> {
    stack(blocks, QUIET_LOOK, APART, leads)
}

/// One block that stands by itself in a message of the person's.
#[track_caller]
pub fn block(one: &ProseBlock, leads: &Leads) -> El<Do> {
    column([self::one(one, SAID, leads)])
}

/// Words of a line that has other things among them, and where they lead.
pub fn in_line(
    runs: &[InlineRun],
    leads: &Leads,
    spans: &mut Vec<Span>,
    links: &mut Vec<Link<Do>>,
) {
    push(runs, SAID, Some(leads), spans, links);
}

/// What an agent asks.
#[track_caller]
pub fn asked(runs: &[InlineRun], leads: &Leads) -> El<Do> {
    inline(runs, LOUD, leads).leading(6.0)
}

/// One line of it, for a choice or a caption: its links lead nowhere, since
/// a press there means something else.
#[track_caller]
pub fn line(runs: &[InlineRun], set: Type, ink: Shade) -> El<Do> {
    let look = Look {
        set,
        ink,
        code: SECONDARY,
    };
    rich(spans(runs, look, None).0)
}

#[track_caller]
fn stack(blocks: &[ProseBlock], look: Look, apart: f32, leads: &Leads) -> El<Do> {
    column((0..blocks.len()).map(|at| in_stack(blocks, at, look, apart, leads)))
}

/// One block of a file of prose, with the room above it, for a file too long
/// to be set all at once.
pub fn part(blocks: &[ProseBlock], at: usize, leads: &Leads) -> El<Do> {
    in_stack(blocks, at, LOUD, APART, leads)
}

fn in_stack(blocks: &[ProseBlock], at: usize, look: Look, apart: f32, leads: &Leads) -> El<Do> {
    let heads = |block: Option<&ProseBlock>| matches!(block, Some(ProseBlock::Heading { .. }));
    let rules = |block: Option<&ProseBlock>| matches!(block, Some(ProseBlock::Rule));
    let block = &blocks[at];
    let above = at.checked_sub(1).map(|at| &blocks[at]);
    let room = match above {
        None => 0.0,
        _ if rules(above) || rules(Some(block)) => AROUND_RULE,
        _ if heads(Some(block)) && heads(above) => ABOVE_HEADING - BELOW_HEADING,
        _ if heads(Some(block)) => ABOVE_HEADING,
        _ if heads(above) => BELOW_HEADING,
        _ => apart,
    };
    // Lines of words stand apart by more than the letters are high, and
    // so do blocks of them.
    let room = match above {
        Some(above) if flows(above) && flows(block) => room + LEADING,
        _ => room,
    };
    column([one(block, look, leads)]).pads([room, 0.0, 0.0, 0.0])
}

/// Whether it is lines of words and nothing else.
fn flows(block: &ProseBlock) -> bool {
    match block {
        ProseBlock::Paragraph { .. } | ProseBlock::Heading { .. } => true,
        ProseBlock::List { items, .. } => items.iter().all(|item| item.blocks.iter().all(flows)),
        _ => false,
    }
}

fn one(block: &ProseBlock, look: Look, leads: &Leads) -> El<Do> {
    match block {
        ProseBlock::Paragraph { text } => inline(text, look, leads),
        ProseBlock::Heading { level, text } => {
            let size = match level {
                0 | 1 => 20.0,
                2 => 17.0,
                3 => 16.0,
                _ => 15.0,
            };
            let look = Look {
                set: look.set.sized(size).weight(SEMIBOLD),
                ink: if *level >= 5 { SECONDARY } else { TEXT },
                code: if *level >= 5 { SECONDARY } else { TEXT },
            };
            inline(text, look, leads).role(Role::Heading)
        }
        ProseBlock::List {
            ordered,
            start,
            tight,
            items,
            ..
        } => {
            let apart = if *tight { CLOSE } else { APART };
            let first = ordered.then_some(*start);
            let between = if flows(block) { apart + LEADING } else { apart };
            list(first, items, look, (apart, between), leads)
        }
        ProseBlock::Quote { blocks } => row([
            column([]).width(3.0).round(1.5).fill(LINE),
            stack(blocks, QUIET_LOOK, APART, leads).grow(),
        ])
        .gap(13.0)
        .cross(Align::Stretch),
        ProseBlock::Table {
            alignments,
            header,
            rows,
        } => table(alignments, header, rows, look, leads),
        ProseBlock::Rule => column([]).height(1.0).fill(LINE),
        ProseBlock::Code { language, code, .. } => fenced(language, code),
    }
}

/// Each item's words start at one edge, after the widest of its markers,
/// which end at one.
fn list(
    first: Option<u64>,
    items: &[ProseItem],
    look: Look,
    (apart, between): (f32, f32),
    leads: &Leads,
) -> El<Do> {
    let kids = items.iter().enumerate().flat_map(|(at, item)| {
        let said = |marker: String| words(span(marker, look.set.even_digits(), SECONDARY));
        let marker = match (item.task, first) {
            // Its sign is in few of the faces a system has.
            (Some(true), _) => middle(mark(icons::CHECK, 13.0, SECONDARY))
                .size(13.0, 19.0)
                .name("Done"),
            (Some(false), _) => said("\u{25CB}".to_owned()).name("Not done"),
            (None, Some(first)) => said(format!("{}.", first + at as u64)),
            (None, None) => said("\u{2022}".to_owned()),
        };
        let look = match item.task {
            Some(true) => Look {
                ink: TERTIARY,
                ..look
            },
            _ => look,
        };
        let said = stack(&item.blocks, look, apart, leads);
        [marker, said.joined(" ")]
    });
    by_hand(kids, move |room| {
        let markers = (0..room.count()).step_by(2);
        let widest = markers.clone().map(|kid| room.natural(kid));
        let widest = widest.fold(MARKERS, f32::max).ceil();
        let x = widest + AFTER_MARKER;
        let mut y = 0.0;
        for marker in markers {
            let width = room.natural(marker);
            let height = room.height_at(marker, width);
            room.put(marker, rect(widest - width, y, width, height));
            let wide = (room.width - x).max(1.0);
            let said = room.height_at(marker + 1, wide);
            room.put(marker + 1, rect(x, y, wide, said));
            y += height.max(said) + between;
        }
        (y - between).max(0.0)
    })
}

/// Code by itself. A block that says what language it is in has that above
/// it, and Copy; any other has Copy beside its first line.
fn fenced(language: &str, text: &str) -> El<Do> {
    let colours = ui_code::highlight_block(text, language);
    let lines = code(text, CODE, PROSE)
        .inked(inks(text, &colours))
        .leading(LEADING)
        .el("code");
    let what = match language {
        "" => row([
            lines
                .grow()
                .pads([10.0, 0.0, 10.0, 12.0])
                .level(Align::Start),
            copy(text, 28.0, "")
                .level(Align::Start)
                .pads([4.0, 0.0, 0.0, 0.0]),
        ])
        .gap(2.0)
        .pads([0.0, 12.0, 0.0, 0.0]),
        language => column([
            row([
                words(span(language.to_owned(), SMALL, TERTIARY))
                    .lines(1)
                    .aside()
                    .grow(),
                copy(text, 74.0, "Copied"),
            ])
            .gap(8.0)
            .height(26.0)
            .pads([0.0, 12.0, 0.0, 14.0]),
            lines.pads([2.0, 12.0, 10.0, 12.0]),
        ]),
    };
    what.fill(INSET).border(1.0, LINE).round(CONTROL).clip()
}

/// Copies it, and says for a moment that it did.
fn copy(text: &str, wide: f32, said: &'static str) -> El<Do> {
    let icon = |icon: Drawing| mark(icon, 12.0, TERTIARY).hover_ink(SECONDARY);
    let done = row([
        icon(icons::CHECK),
        match said {
            "" => nothing(),
            said => words(span(said, CAPTION, TERTIARY)).lines(1).aside(),
        },
    ]);
    let end = |what: El<Do>| what.side(Align::End).level(Align::Middle);
    layers([
        end(middle(icon(icons::COPY)).size(28.0, 22.0)).until_press(COPIED),
        end(done.gap(4.0).pad_xy(8.0, 0.0)).after_press(COPIED),
    ])
    .size(wide, 22.0)
    .stiff()
    .name("Copy")
    .help("Copy")
    .press(Offer::Ready(Do::Copy(text.to_owned())))
}

fn table(
    aligned: &[TableAlign],
    header: &[Vec<InlineRun>],
    rows: &[Vec<Vec<InlineRun>>],
    look: Look,
    leads: &Leads,
) -> El<Do> {
    let columns = rows.iter().map(Vec::len).chain([header.len()]).max();
    let columns = columns.unwrap_or(0);
    let all = [header].into_iter().chain(rows.iter().map(|row| &row[..]));
    let cells = all.enumerate().flat_map(|(at, cells)| {
        (0..columns).map(move |column| {
            let stands = match aligned.get(column) {
                Some(TableAlign::Center) => Align::Middle,
                Some(TableAlign::Right) => Align::End,
                _ => Align::Start,
            };
            let (set, ink) = match at {
                0 => (TABLE.weight(SEMIBOLD), TEXT),
                _ => (TABLE, look.ink),
            };
            let runs = cells.get(column).map_or(&[][..], |cell| cell);
            let look = Look { set, ink, ..look };
            let cell = inline(runs, look, leads).leading(3.0).lines_stand(stands);
            let between = if column == 0 { "\n" } else { "\t" };
            cell.joined(between)
        })
    });
    let rules = (0..rows.len()).map(|at| column([]).fill(if at == 0 { RULE } else { LINE }));
    let kids: Vec<_> = cells.chain(rules).collect();
    let grid = Grid {
        columns,
        rows: rows.len() + 1,
    };
    let grid = by_hand_wide(
        kids,
        move |room| grid.widths(room),
        move |room| grid.place(room),
    );
    // In something of its own, so that each table of a text has its place.
    layers([sideways("table", grid)])
}

#[derive(Clone, Copy)]
struct Grid {
    columns: usize,
    /// With its header.
    rows: usize,
}

impl Grid {
    /// The longest word of each column, and its widest cell on one line.
    fn extents(&self, room: &mut Placing<'_>) -> Vec<(f32, f32)> {
        let extent = |column| {
            let cells = (0..self.rows).map(|row| row * self.columns + column);
            cells.fold((0.0, 0.0), |(least, most): (f32, f32), cell| {
                (least.max(room.least(cell)), most.max(room.natural(cell)))
            })
        };
        (0..self.columns).map(extent).collect()
    }

    fn gaps(&self) -> f32 {
        CELLS_APART * self.columns.saturating_sub(1) as f32
    }

    /// It needs no more than a word of each column, since a word too long
    /// for its share breaks.
    fn widths(&self, room: &mut Placing<'_>) -> (f32, f32) {
        let extents = self.extents(room);
        let least = extents.iter().map(|(least, _)| least.min(NARROWEST));
        let most = extents.iter().map(|(_, most)| most);
        (
            least.sum::<f32>() + self.gaps(),
            most.sum::<f32>() + self.gaps(),
        )
    }

    fn place(&self, room: &mut Placing<'_>) -> f32 {
        let extents = self.extents(room);
        let widths = shares(&extents, room.width, self.gaps());
        let whole = widths.iter().sum::<f32>() + self.gaps();
        let mut y = 0.0;
        for row in 0..self.rows {
            if row > 0 {
                let rule = self.rows * self.columns + row - 1;
                room.put(rule, rect(0.0, y + CELL_ABOVE, whole, 1.0));
                y += 2.0 * CELL_ABOVE + 1.0;
            }
            let cells = (row * self.columns..).zip(&widths);
            let tall = cells
                .clone()
                .map(|(cell, width)| room.height_at(cell, *width));
            let tall = tall.fold(0.0, f32::max);
            let mut x = 0.0;
            for (cell, width) in cells {
                room.put(cell, rect(x, y, *width, tall));
                x += width + CELLS_APART;
            }
            y += tall;
        }
        y
    }
}

/// No column gets narrower than this for others to have room.
const NARROWEST: f32 = 48.0;

/// How columns share the room. Where all their words fit on one line, each
/// is as wide as its own. Otherwise each has what it needs up to one width
/// for all, which leaves a column of numbers whole and splits the rest among
/// the sentences.
fn shares(extents: &[(f32, f32)], room: f32, gaps: f32) -> Vec<f32> {
    let most: f32 = extents.iter().map(|(_, most)| most).sum();
    if most + gaps <= room {
        return extents.iter().map(|(_, most)| *most).collect();
    }
    // A longer word than this breaks, so that one address cannot leave the
    // sentences beside it a word to a line.
    let cap = (room * 0.4).min(room / extents.len() as f32).floor();
    let cap = cap.max(NARROWEST);
    let extents = extents.iter().map(|(least, most)| (least.min(cap), *most));
    let extents: Vec<_> = extents.collect();
    let least: f32 = extents.iter().map(|(least, _)| least).sum();
    if least + gaps >= room {
        return extents.iter().map(|(least, _)| *least).collect();
    }
    let at = |level: f32| {
        let widths = extents.iter();
        widths.map(move |(least, most)| level.min(*most).max(*least))
    };
    let (mut low, mut high) = (0.0, room);
    for _ in 0..24 {
        let level = (low + high) / 2.0;
        match at(level).sum::<f32>() + gaps > room {
            true => high = level,
            false => low = level,
        }
    }
    at(low).map(|width| (width + 0.01).floor()).collect()
}

#[track_caller]
fn inline(runs: &[InlineRun], look: Look, leads: &Leads) -> El<Do> {
    let (spans, links) = spans(runs, look, Some(leads));
    rich(spans).links(links).leading(LEADING)
}

fn spans(runs: &[InlineRun], look: Look, leads: Option<&Leads>) -> (Vec<Span>, Vec<Link<Do>>) {
    let (mut spans, mut links) = (Vec::new(), Vec::new());
    push(runs, look, leads, &mut spans, &mut links);
    (spans, links)
}

fn push(
    runs: &[InlineRun],
    look: Look,
    leads: Option<&Leads>,
    spans: &mut Vec<Span>,
    links: &mut Vec<Link<Do>>,
) {
    for run in runs {
        let mut set = look.set;
        let mut ink = look.ink;
        if run.code {
            // As tall as the words beside it, whose lowercase is lower; and
            // no smaller than code is read at beside a caption, which has
            // only a word or two of it.
            let beside = (set.size * 13.0 / 15.0 * 2.0).round() / 2.0;
            set = CODE.sized(match set.size <= BODY.size {
                true => CODE.size,
                false => beside,
            });
            // A heading made of code is a heading.
            if look.set.weight >= SEMIBOLD {
                set = set.weight(look.set.weight);
            }
            ink = look.code;
        } else {
            if run.strong {
                set = set.weight(set.weight.max(SEMIBOLD));
            }
            if run.emphasis {
                set = set.italic();
            }
        }
        let web = run.link.as_deref().filter(|url| opens(url));
        let dress = |mut it: Span, link: usize| {
            if run.strikethrough {
                it = it.through(ink);
            }
            match leads {
                Some(_) if run.file.is_some() => it.dotted(TERTIARY).link(link),
                Some(_) if web.is_some() => it.under(ink).link(link),
                _ => it,
            }
        };
        let pieces = if run.code {
            held(&run.text)
        } else {
            vec![&*run.text]
        };
        for piece in pieces {
            let one = span(piece.to_owned(), set, ink);
            let one = if run.code { one.whole() } else { one };
            spans.push(dress(one, links.len()));
        }
        match (leads, &run.file, web) {
            (Some(leads), Some(file), _) => links.push(Link {
                press: Offer::Ready(leads.file(file)),
                help: where_in(file),
                menu: Vec::new(),
            }),
            (Some(leads), None, Some(url)) => links.push(leads.to_web(url)),
            _ => {}
        }
    }
}

/// A file and the lines of it that are meant.
fn where_in(file: &FileLink) -> String {
    match (file.line, file.last_line) {
        (Some(first), Some(last)) => format!("{}:{first}-{last}", file.path),
        (Some(line), None) => format!("{}:{line}", file.path),
        _ => file.path.clone(),
    }
}

/// Code in the pieces a line may end between: after a slash, where a path
/// reads on, and at the spaces of a long one. A short command reads as one
/// thing.
fn held(code: &str) -> Vec<&str> {
    let long = code.chars().count() > SHORT_CODE;
    let mut pieces = Vec::new();
    let mut from = 0;
    let mut signs = code.char_indices().peekable();
    while let Some((_, sign)) = signs.next() {
        let Some(&(at, next)) = signs.peek() else {
            break;
        };
        if (sign == '/' && next != '/') || (long && sign == ' ' && next != ' ') {
            pieces.push(&code[from..at]);
            from = at;
        }
    }
    pieces.push(&code[from..]);
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_may_end_a_line_after_a_slash_and_a_long_one_at_its_spaces() {
        assert_eq!(held("git push --force"), ["git push --force"]);
        assert_eq!(held("https://a/b"), ["https://", "a/", "b"]);
        let long = "just test --all --and more";
        assert_eq!(held(long), ["just ", "test ", "--all ", "--and ", "more"]);
    }

    #[test]
    fn columns_share_what_they_must_and_no_long_word_starves_the_rest() {
        let fits = shares(&[(20.0, 80.0), (30.0, 100.0)], 300.0, 18.0);
        assert_eq!(fits, [80.0, 100.0], "as wide as their words");
        let shared = shares(&[(20.0, 40.0), (30.0, 900.0), (30.0, 700.0)], 336.0, 36.0);
        assert_eq!(shared, [40.0, 130.0, 130.0]);
        let long = shares(&[(500.0, 500.0), (30.0, 900.0)], 418.0, 18.0);
        assert_eq!(long[0], 200.0);
        assert_eq!(long[1], 200.0);
    }

    #[test]
    fn a_heading_made_of_code_is_as_loud_as_one_of_words() {
        let heading = Look {
            set: LOUD.set.sized(16.0).weight(SEMIBOLD),
            ink: TEXT,
            code: TEXT,
        };
        let run = |code| InlineRun {
            text: "save_tasks(tasks)".to_owned(),
            code,
            ..Default::default()
        };
        let of = |look, code| spans(&[run(code)], look, None).0.remove(0);
        let (code, words) = (of(heading, true), of(heading, false));
        assert_eq!(
            (code.set.weight, code.color),
            (words.set.weight, words.color)
        );
        assert_eq!(of(LOUD, true).set.weight, CODE.weight);
    }

    #[test]
    fn only_pages_and_mail_are_opened() {
        for url in ["https://amux.sh", "HTTP://localhost:3000", "mailto:a@b.c"] {
            assert!(opens(url), "{url}");
        }
        for url in ["amux://sign-in", "file:///etc/passwd", "words"] {
            assert!(!opens(url), "{url}");
        }
    }
}
