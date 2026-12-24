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
    Align, El, Item, Link, Offer, by_hand, by_hand_wide, column, layers, mark, maybe, rich, row,
    sideways, words,
};
use gui::geom::rect;
use gui::layout::Placing;
use gui::text::{Span, Type, span};
use gui::window::accesskit::Role;
use ui_format::{FileLink, InlineRun, ProseBlock, ProseItem, TableAlign};

use crate::code::inks;
use crate::does::Does;
use crate::look::{Look, SEMIBOLD};
use crate::{icons, middle};

/// The proportions of `docs/PROSE.md`, of the size it is read at.
#[derive(Clone, Copy)]
struct Measures {
    /// Between blocks.
    apart: f32,
    above_heading: f32,
    below_heading: f32,
    around_rule: f32,
    /// Between the items of a list written without blank lines.
    close: f32,
    leading: f32,
    /// A list's markers have at least this, and its words start so far after.
    markers: f32,
    after_marker: f32,
    /// A quote's words after its bar.
    quote: f32,
    cells_apart: f32,
    cell_above: f32,
}

impl Measures {
    fn of(look: &Look) -> Self {
        let size = look.reading.size;
        let apart = (0.75 * size).round();
        Self {
            apart,
            above_heading: (1.6 * apart).round(),
            below_heading: (0.5 * apart).round(),
            around_rule: (1.5 * apart).round(),
            close: (0.25 * apart).round(),
            leading: (0.3 * size).round(),
            markers: (0.8 * size).round(),
            after_marker: (0.45 * size).round(),
            quote: (0.85 * size).round(),
            cells_apart: (1.2 * size).round(),
            cell_above: (0.5 * apart).round(),
        }
    }
}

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
    pub fn file<A: Does>(&self, link: &FileLink) -> A {
        let open = FilesAct::Open {
            link: link.clone(),
            aside: false,
        };
        Act::Files(self.files.clone(), open).into()
    }

    /// The file a step changed, at the change.
    pub fn changed<A: Does>(&self, link: &FileLink) -> A {
        Act::Files(self.files.clone(), FilesAct::OpenStep(link.clone())).into()
    }

    fn web<A: Does>(&self, url: &str) -> A {
        match &self.chat {
            Some(chat) => Act::Feed(chat.clone(), FeedAct::Link(url.to_owned())).into(),
            None => A::open(url.to_owned()),
        }
    }

    fn to_web<A: Does>(&self, url: &str) -> Link<A> {
        let item = |name: String, does: A| Item::Do {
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
        menu.push(item("Copy Link".to_owned(), A::copy(url.to_owned())));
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
struct Voice {
    set: Type,
    ink: Shade,
    /// A step back from the words around it, or as loud where those are
    /// quiet themselves.
    code: Shade,
}

fn loud(look: &Look) -> Voice {
    Voice {
        set: look.reading,
        ink: look.prose,
        code: look.secondary,
    }
}

/// The person's own words.
fn own(look: &Look) -> Voice {
    Voice {
        ink: look.text,
        ..loud(look)
    }
}

fn quiet(look: &Look) -> Voice {
    Voice {
        set: look.reading,
        ink: look.secondary,
        code: look.prose,
    }
}

/// What an agent wrote.
#[track_caller]
pub fn prose<A: Does>(look: &Look, blocks: &[ProseBlock], leads: &Leads) -> El<A> {
    stack(look, blocks, loud(look), leads)
}

/// What an agent wrote on its way, quieter than its answer.
#[track_caller]
pub fn aside<A: Does>(look: &Look, blocks: &[ProseBlock], leads: &Leads) -> El<A> {
    stack(look, blocks, quiet(look), leads)
}

/// One block that stands by itself in a message of the person's.
#[track_caller]
pub fn block<A: Does>(look: &Look, one: &ProseBlock, leads: &Leads) -> El<A> {
    column([self::one(look, one, own(look), leads)])
}

/// Words of a line that has other things among them, and where they lead.
pub fn in_line<A: Does>(
    look: &Look,
    runs: &[InlineRun],
    leads: &Leads,
    spans: &mut Vec<Span>,
    links: &mut Vec<Link<A>>,
) {
    push(look, runs, own(look), Some(leads), spans, links);
}

/// What an agent asks.
#[track_caller]
pub fn asked<A: Does>(look: &Look, runs: &[InlineRun], leads: &Leads) -> El<A> {
    inline(look, runs, loud(look), leads).leading(6.0)
}

/// One line of it, for a choice or a caption: its links lead nowhere, since
/// a press there means something else.
#[track_caller]
pub fn line<A: Does>(look: &Look, runs: &[InlineRun], set: Type, ink: Shade) -> El<A> {
    let voice = Voice {
        set,
        ink,
        code: look.secondary,
    };
    rich(spans::<A>(look, runs, voice, None).0)
}

#[track_caller]
fn stack<A: Does>(look: &Look, blocks: &[ProseBlock], voice: Voice, leads: &Leads) -> El<A> {
    stack_apart(look, blocks, voice, Measures::of(look).apart, leads)
}

/// The same with this much between its blocks.
fn stack_apart<A: Does>(
    look: &Look,
    blocks: &[ProseBlock],
    voice: Voice,
    apart: f32,
    leads: &Leads,
) -> El<A> {
    column((0..blocks.len()).map(|at| in_stack(look, blocks, at, voice, apart, leads)))
}

/// One block of a file of prose, with the room above it, for a file too long
/// to be set all at once.
pub fn part<A: Does>(look: &Look, blocks: &[ProseBlock], at: usize, leads: &Leads) -> El<A> {
    let apart = Measures::of(look).apart;
    in_stack(look, blocks, at, loud(look), apart, leads)
}

fn in_stack<A: Does>(
    look: &Look,
    blocks: &[ProseBlock],
    at: usize,
    voice: Voice,
    apart: f32,
    leads: &Leads,
) -> El<A> {
    let measures = Measures::of(look);
    let heads = |block: Option<&ProseBlock>| matches!(block, Some(ProseBlock::Heading { .. }));
    let rules = |block: Option<&ProseBlock>| matches!(block, Some(ProseBlock::Rule));
    let block = &blocks[at];
    let above = at.checked_sub(1).map(|at| &blocks[at]);
    let room = match above {
        None => 0.0,
        _ if rules(above) || rules(Some(block)) => measures.around_rule,
        _ if heads(Some(block)) && heads(above) => measures.above_heading - measures.below_heading,
        _ if heads(Some(block)) => measures.above_heading,
        _ if heads(above) => measures.below_heading,
        _ => apart,
    };
    // Lines of words stand apart by more than the letters are high, and
    // so do blocks of them.
    let room = match above {
        Some(above) if flows(above) && flows(block) => room + measures.leading,
        _ => room,
    };
    column([one(look, block, voice, leads)]).pads([room, 0.0, 0.0, 0.0])
}

/// Whether it is lines of words and nothing else.
fn flows(block: &ProseBlock) -> bool {
    match block {
        ProseBlock::Paragraph { .. } | ProseBlock::Heading { .. } => true,
        ProseBlock::List { items, .. } => items.iter().all(|item| item.blocks.iter().all(flows)),
        _ => false,
    }
}

fn one<A: Does>(look: &Look, block: &ProseBlock, voice: Voice, leads: &Leads) -> El<A> {
    let measures = Measures::of(look);
    match block {
        ProseBlock::Paragraph { text } => inline(look, text, voice, leads),
        ProseBlock::Heading { level, text } => {
            let larger = match level {
                0 | 1 => 1.33,
                2 => 1.15,
                3 => 1.05,
                _ => 1.0,
            };
            let size = match larger {
                1.0 => look.reading.size,
                larger => (larger * look.reading.size).round(),
            };
            let ink = if *level >= 5 {
                look.secondary
            } else {
                look.text
            };
            let voice = Voice {
                set: voice.set.sized(size).weight(SEMIBOLD),
                ink,
                code: ink,
            };
            inline(look, text, voice, leads).role(Role::Heading)
        }
        ProseBlock::List {
            ordered,
            start,
            tight,
            items,
            ..
        } => {
            let apart = if *tight {
                measures.close
            } else {
                measures.apart
            };
            let first = ordered.then_some(*start);
            let between = if flows(block) {
                apart + measures.leading
            } else {
                apart
            };
            list(look, first, items, voice, (apart, between), leads)
        }
        ProseBlock::Quote { blocks } => row([
            column([]).width(3.0).round(1.5).fill(look.line),
            stack(look, blocks, quiet(look), leads).grow(),
        ])
        .gap(measures.quote)
        .cross(Align::Stretch),
        ProseBlock::Table {
            alignments,
            header,
            rows,
        } => table(look, alignments, header, rows, voice, leads),
        ProseBlock::Rule => column([]).height(look.hair).fill(look.line),
        ProseBlock::Code { language, code, .. } => fenced(look, language, code),
    }
}

/// Each item's words start at one edge, after the widest of its markers,
/// which end at one.
fn list<A: Does>(
    look: &Look,
    first: Option<u64>,
    items: &[ProseItem],
    voice: Voice,
    (apart, between): (f32, f32),
    leads: &Leads,
) -> El<A> {
    let measures = Measures::of(look);
    // A line of words stands as tall as a tick.
    let tick = (look.reading.size * 13.0 / 15.0).round();
    let tall = (look.reading.size * 19.0 / 15.0).round();
    let kids = items.iter().enumerate().flat_map(|(at, item)| {
        let said = |marker: String| words(span(marker, voice.set.even_digits(), look.secondary));
        let marker = match (item.task, first) {
            // Its sign is in few of the faces a system has.
            (Some(true), _) => middle(mark(icons::CHECK, tick, look.secondary))
                .size(tick, tall)
                .name("Done"),
            (Some(false), _) => said("\u{25CB}".to_owned()).name("Not done"),
            (None, Some(first)) => said(format!("{}.", first + at as u64)),
            (None, None) => said("\u{2022}".to_owned()),
        };
        let voice = match item.task {
            Some(true) => Voice {
                ink: look.tertiary,
                ..voice
            },
            _ => voice,
        };
        let said = stack_apart(look, &item.blocks, voice, apart, leads);
        [marker, said.joined(" ")]
    });
    by_hand(kids, move |room| {
        let markers = (0..room.count()).step_by(2);
        let widest = markers.clone().map(|kid| room.natural(kid));
        let widest = widest.fold(measures.markers, f32::max).ceil();
        let x = widest + measures.after_marker;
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
fn fenced<A: Does>(look: &Look, language: &str, text: &str) -> El<A> {
    let fence = look.fence;
    let colours = ui_code::highlight_block(text, language);
    let lines = code(text, look.code, look.prose)
        .inked(inks(look, text, &colours))
        .leading(fence.leading);
    let what = match language {
        "" => row([
            lines
                .el("code")
                .grow()
                .pads([fence.around, 0.0, fence.around, 12.0])
                .level(Align::Start),
            copy(look, text, false)
                .level(Align::Start)
                .pads([4.0, 0.0, 0.0, 0.0]),
        ])
        .gap(2.0)
        .pads([0.0, fence.edge, 0.0, 0.0]),
        language => column([
            row([
                words(span(language.to_owned(), fence.names, look.tertiary))
                    .lines(1)
                    .aside()
                    .grow(),
                copy(look, text, fence.says),
            ])
            .gap(8.0)
            .height(fence.head)
            .pads([0.0, fence.edge, 0.0, fence.starts]),
            lines.after(12.0 - fence.cut).el("code").pads([
                fence.under_head,
                fence.cut,
                fence.around,
                12.0,
            ]),
        ]),
    };
    what.fill(look.inset)
        .border(look.hair, look.line)
        .round(look.round)
        .clip()
}

/// Copies it, and says for a moment that it did.
fn copy<A: Does>(look: &Look, text: &str, says: bool) -> El<A> {
    let fence = look.fence;
    let icon = |icon: Drawing| mark(icon, fence.copy, look.tertiary).hover_ink(look.secondary);
    let done = row([
        icon(icons::CHECK),
        maybe(says.then_some("Copied"), |said| {
            words(span(said, look.caption, look.tertiary))
                .lines(1)
                .aside()
        }),
    ]);
    let [wide, tall] = fence.copies;
    let end = |what: El<A>| what.side(Align::End).level(Align::Middle);
    layers([
        end(middle(icon(icons::COPY)).size(wide, tall)).until_press(COPIED),
        end(done.gap(4.0).pad_xy((wide - fence.copy) / 2.0, 0.0)).after_press(COPIED),
    ])
    .size(if says { wide + 46.0 } else { wide }, tall)
    .stiff()
    .name("Copy")
    .help("Copy")
    .press(Offer::Ready(A::copy(text.to_owned())))
}

fn table<A: Does>(
    look: &Look,
    aligned: &[TableAlign],
    header: &[Vec<InlineRun>],
    rows: &[Vec<Vec<InlineRun>>],
    voice: Voice,
    leads: &Leads,
) -> El<A> {
    let measures = Measures::of(look);
    let of_cells = look
        .reading
        .sized((0.93 * look.reading.size * 2.0).round() / 2.0);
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
                0 => (of_cells.weight(SEMIBOLD), look.text),
                _ => (of_cells, voice.ink),
            };
            let runs = cells.get(column).map_or(&[][..], |cell| cell);
            let voice = Voice { set, ink, ..voice };
            let cell = inline(look, runs, voice, leads)
                .leading(3.0)
                .lines_stand(stands);
            let between = if column == 0 { "\n" } else { "\t" };
            cell.joined(between)
        })
    });
    let rules =
        (0..rows.len()).map(|at| column([]).fill(if at == 0 { look.rule } else { look.line }));
    let kids: Vec<_> = cells.chain(rules).collect();
    let grid = Grid {
        columns,
        rows: rows.len() + 1,
        measures,
        hair: look.hair,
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
    measures: Measures,
    hair: f32,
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
        self.measures.cells_apart * self.columns.saturating_sub(1) as f32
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
        let above = self.measures.cell_above;
        for row in 0..self.rows {
            if row > 0 {
                let rule = self.rows * self.columns + row - 1;
                room.put(rule, rect(0.0, y + above, whole, self.hair));
                y += 2.0 * above + self.hair;
            }
            let cells = (row * self.columns..).zip(&widths);
            let tall = cells
                .clone()
                .map(|(cell, width)| room.height_at(cell, *width));
            let tall = tall.fold(0.0, f32::max);
            let mut x = 0.0;
            for (cell, width) in cells {
                room.put(cell, rect(x, y, *width, tall));
                x += width + self.measures.cells_apart;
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
fn inline<A: Does>(look: &Look, runs: &[InlineRun], voice: Voice, leads: &Leads) -> El<A> {
    let (spans, links) = spans(look, runs, voice, Some(leads));
    let leading = Measures::of(look).leading;
    rich(spans).links(links).leading(leading)
}

fn spans<A: Does>(
    look: &Look,
    runs: &[InlineRun],
    voice: Voice,
    leads: Option<&Leads>,
) -> (Vec<Span>, Vec<Link<A>>) {
    let (mut spans, mut links) = (Vec::new(), Vec::new());
    push(look, runs, voice, leads, &mut spans, &mut links);
    (spans, links)
}

fn push<A: Does>(
    look: &Look,
    runs: &[InlineRun],
    voice: Voice,
    leads: Option<&Leads>,
    spans: &mut Vec<Span>,
    links: &mut Vec<Link<A>>,
) {
    for run in runs {
        let mut set = voice.set;
        let mut ink = voice.ink;
        if run.code {
            // As tall as the words beside it, whose lowercase is lower; and
            // no smaller than code is read at beside a caption, which has
            // only a word or two of it.
            let beside = (set.size * 13.0 / 15.0 * 2.0).round() / 2.0;
            set = look.code.sized(match set.size <= look.code.size {
                true => look.code.size,
                false => beside,
            });
            // A heading made of code is a heading.
            if voice.set.weight >= SEMIBOLD {
                set = set.weight(voice.set.weight);
            }
            ink = voice.code;
        } else {
            if run.strong {
                set = set.weight(set.weight.max(SEMIBOLD));
            }
            if run.emphasis {
                set = set.italic();
            }
        }
        let web = run.link.as_deref().filter(|url| opens(url));
        if let (Some(_), Some(_), Some(own)) = (leads, web, look.link) {
            ink = own;
        }
        let dress = |mut it: Span, link: usize| {
            if run.strikethrough {
                it = it.through(ink);
            }
            match leads {
                Some(_) if run.file.is_some() => it.dotted(look.tertiary).link(link),
                Some(_) if web.is_some() && look.link.is_some() => it.link(link),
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
                menu: file_menu(&file.path, leads.file(file)),
            }),
            (Some(leads), None, Some(url)) => links.push(leads.to_web(url)),
            _ => {}
        }
    }
}

/// What a menu over a file's path has.
pub fn file_menu<A: Does>(path: &str, opens: A) -> Vec<Item<A>> {
    let item = |name: &str, does: A| Item::Do {
        name: name.to_owned(),
        offer: Offer::Ready(does),
        ticked: false,
        shortcut: None,
    };
    vec![
        item("Open File", opens),
        item("Copy Path", A::copy(path.to_owned())),
    ]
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
        let look = crate::look::tests::look();
        let heading = Voice {
            set: look.reading.sized(16.0).weight(SEMIBOLD),
            ink: look.text,
            code: look.text,
        };
        let run = |code| InlineRun {
            text: "save_tasks(tasks)".to_owned(),
            code,
            ..Default::default()
        };
        let of = |voice, code| {
            spans::<crate::does::tests::Nothing>(&look, &[run(code)], voice, None)
                .0
                .remove(0)
        };
        let (code, words) = (of(heading, true), of(heading, false));
        assert_eq!(
            (code.set.weight, code.color),
            (words.set.weight, words.color)
        );
        assert_eq!(of(loud(&look), true).set.weight, look.code.weight);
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
