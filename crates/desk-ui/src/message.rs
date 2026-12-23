//! A message of the person's, as they wrote it: words with their files in
//! line, and what was pasted, pictured or run standing by itself.

use app_core::feed::FeedAct;
use gui::el::{
    Align, El, Link, Offer, by_hand_wide, column, layers, mark, maybe, picture, rich_with, row,
    words,
};
use gui::geom::{rect, size};
use gui::layout::Placing;
use gui::text::{HOLE, Span, span};
use ui_format::terminal::TerminalCard;
use ui_format::{AttachmentView, ProseBlock, ProsePart};
use wire::BlobRef;

use crate::does::Do;
use crate::pictures::{Here, Of, drawn, framed, pictured, whole};
use crate::prose::{Leads, block, in_line};
use crate::theme::*;
use crate::words::{chat as says, chip_icon, chip_words, facts};
use crate::{ansi, icons, middle};

/// How much of a paste shows until all of it is asked for.
const PASTE_LINES: usize = 8;
const PASTE_LETTERS: usize = 900;
/// How much of a paste shows while the pointer rests on its chip.
const TIP_LINES: usize = 12;
/// Between what stands under one another.
const APART: f32 = 10.0;

/// A message and what is known about it.
pub struct Message<'a> {
    pub parts: &'a [ProsePart],
    /// What stands under it: how it was sent, or what keeps it.
    pub caption: Option<String>,
    /// All of a long paste shows.
    pub open: bool,
    /// Shows all, or less again; nothing for one still on its way.
    pub toggle: Option<Do>,
    pub of: &'a Of,
    pub leads: &'a Leads,
}

/// At the right, no wider than leaves its start in from the reader's edge.
pub fn bubble(message: &Message<'_>, lit: u64) -> El<Do> {
    let pieces = pieces(message.parts).into_iter();
    let pieces = pieces.map(|piece| shown(piece, message));
    let held = column(pieces)
        .gap(APART)
        .cross(Align::Start)
        .pad_xy(14.0, 10.0)
        .fill(WELL)
        .round(PANEL)
        .joined("\n\n");
    let held = match lit {
        0 => held,
        lit => held.flashes(LIT, (&message.of.chat, lit)),
    };
    let held = by_hand_wide(
        [held],
        |room| (room.least(0), room.natural(0)),
        |room| {
            let widest = (room.width - READING_WIDTH / 5.0).max(80.0);
            let width = room.natural(0).min(widest);
            let height = room.height_at(0, width);
            room.put(0, rect(room.width - width, 0.0, width, height));
            height
        },
    );
    let caption = maybe(message.caption.clone(), |caption| {
        words(span(caption, CAPTION, TERTIARY))
            .side(Align::End)
            .aside()
    });
    column([held, caption]).gap(4.0).pads([6.0, 0.0, 14.0, 0.0])
}

/// What a message is drawn as, from the top down.
enum Piece<'a> {
    Words(Vec<InLine<'a>>),
    Block(&'a ProseBlock),
    Paste(&'a str),
    Terminal(&'a TerminalCard),
    Pictures(Vec<&'a BlobRef>),
}

/// What stands in a line of words.
enum InLine<'a> {
    /// The spaces and breaks as they were typed, which markdown drops.
    Space(&'a str),
    Words(&'a [ui_format::InlineRun]),
    Chip(&'a AttachmentView),
    Picture(&'a BlobRef),
}

/// Every file stays where it was put. A picture words go on after on its own
/// line is small in that line, and then so are all the message's: a sentence
/// about two of them reads on, and neither is the larger.
fn pieces(parts: &[ProsePart]) -> Vec<Piece<'_>> {
    let pictured = |part: &ProsePart| match part {
        ProsePart::Attachment(view) => drawn(view).is_some(),
        ProsePart::Text(_) => false,
    };
    let goes_on = |at: usize| {
        let mut rest = parts[at + 1..].iter().filter(|part| !pictured(part));
        rest.find_map(|part| match part {
            ProsePart::Attachment(AttachmentView::Text { .. } | AttachmentView::Terminal(_)) => {
                Some(false)
            }
            ProsePart::Attachment(_) => Some(true),
            ProsePart::Text(text) => {
                let mut signs = text.source.chars();
                let first = signs.find(|sign| !sign.is_whitespace() || *sign == '\n')?;
                Some(first != '\n')
            }
        })
    };
    let in_words = (0..parts.len()).any(|at| pictured(&parts[at]) && goes_on(at) == Some(true));
    let mut pieces = Vec::new();
    let mut line = Vec::new();
    for part in parts {
        match part {
            ProsePart::Attachment(AttachmentView::Text { text, .. }) => {
                end_line(&mut line, &mut pieces);
                pieces.push(Piece::Paste(text));
            }
            ProsePart::Attachment(AttachmentView::Terminal(card)) => {
                end_line(&mut line, &mut pieces);
                pieces.push(Piece::Terminal(card));
            }
            ProsePart::Attachment(view) => match drawn(view) {
                Some(file) if in_words => line.push(InLine::Picture(file)),
                Some(file) => {
                    end_line(&mut line, &mut pieces);
                    match pieces.last_mut() {
                        Some(Piece::Pictures(beside)) => beside.push(file),
                        _ => pieces.push(Piece::Pictures(vec![file])),
                    }
                }
                None => line.push(InLine::Chip(view)),
            },
            ProsePart::Text(text) => {
                let said = text.source.trim();
                let starts = text.source.len() - text.source.trim_start().len();
                line.push(InLine::Space(&text.source[..starts]));
                for (at, block) in text.blocks.iter().enumerate() {
                    match block {
                        ProseBlock::Paragraph { text } => {
                            if at > 0 {
                                end_line(&mut line, &mut pieces);
                            }
                            line.push(InLine::Words(text));
                        }
                        block => {
                            end_line(&mut line, &mut pieces);
                            pieces.push(Piece::Block(block));
                        }
                    }
                }
                if !said.is_empty() {
                    line.push(InLine::Space(&text.source[starts + said.len()..]));
                }
            }
        }
    }
    end_line(&mut line, &mut pieces);
    pieces
}

/// The line so far is a piece, unless it is only space.
fn end_line<'a>(line: &mut Vec<InLine<'a>>, pieces: &mut Vec<Piece<'a>>) {
    let blank = |one: &InLine<'_>| matches!(one, InLine::Space(_));
    let mut whole = std::mem::take(line);
    while whole.last().is_some_and(blank) {
        whole.pop();
    }
    let from = whole.iter().take_while(|one| blank(one)).count();
    whole.drain(..from);
    if !whole.is_empty() {
        pieces.push(Piece::Words(whole));
    }
}

fn shown(piece: Piece<'_>, message: &Message<'_>) -> El<Do> {
    match piece {
        Piece::Words(line) => said(&line, message),
        Piece::Block(one) => block(one, message.leads).side(Align::Stretch),
        Piece::Paste(text) => paste(text, message),
        Piece::Terminal(card) => terminal(card, message),
        Piece::Pictures(files) => match &files[..] {
            [file] => whole(message.of, file, 280.0, 200.0),
            files => {
                let several = files.iter();
                let several = several.map(|file| framed(message.of, file, 132.0, 96.0, CONTROL));
                wrapping(several, 6.0)
            }
        },
    }
}

/// Things of one size beside one another, in as many rows as they need.
fn wrapping(things: impl IntoIterator<Item = El<Do>>, gap: f32) -> El<Do> {
    let place = move |room: &mut Placing<'_>| {
        let (mut x, mut y, mut row) = (0.0, 0.0, 0.0);
        for one in 0..room.count() {
            let width = room.natural(one).min(room.width);
            let height = room.height_at(one, width);
            if x > 0.0 && x + width > room.width {
                (x, y, row) = (0.0, y + row + gap, 0.0);
            }
            room.put(one, rect(x, y, width, height));
            x += width + gap;
            row = f32::max(row, height);
        }
        y + row
    };
    let widths = move |room: &mut Placing<'_>| {
        let all = (0..room.count()).map(|one| room.natural(one));
        let all: Vec<_> = all.collect();
        let least = all.iter().copied().fold(0.0, f32::max);
        let gaps = gap * all.len().saturating_sub(1) as f32;
        (least, all.iter().sum::<f32>() + gaps)
    };
    by_hand_wide(things, widths, place)
}

/// Words with what stands among them.
fn said(line: &[InLine<'_>], message: &Message<'_>) -> El<Do> {
    let mut spans: Vec<Span> = Vec::new();
    let mut links: Vec<Link<Do>> = Vec::new();
    let mut kids = Vec::new();
    for one in line {
        match one {
            InLine::Space(space) => spans.push(span((*space).to_owned(), READING, TEXT)),
            InLine::Words(runs) => in_line(runs, message.leads, &mut spans, &mut links),
            InLine::Chip(view) => {
                spans.push(Span::hole(READING, size(0.0, 0.0)));
                let chip = chip(view, false, &message.of.here, None);
                let opens = opened(view, message.of);
                kids.push(match opens {
                    Some(does) => chip.press(Offer::Ready(does)),
                    None => chip,
                });
            }
            InLine::Picture(file) => {
                spans.push(Span::hole(READING, size(0.0, 0.0)));
                let wide = match (file.width, file.height) {
                    (_, 0) => 114.0,
                    (wide, tall) => (76.0 * wide as f32 / tall as f32).round(),
                };
                let one = framed(message.of, file, wide.clamp(44.0, 150.0), 76.0, TAG);
                kids.push(column([one]).pad_xy(2.0, 0.0));
            }
        }
    }
    debug_assert!(
        kids.len()
            == spans
                .iter()
                .filter(|it| it.words == HOLE.to_string())
                .count()
    );
    rich_with(spans, kids).links(links).leading(5.0)
}

/// What pressing a file in a message opens.
fn opened(view: &AttachmentView, of: &Of) -> Option<Do> {
    match view {
        AttachmentView::Image(file) | AttachmentView::Video(file) | AttachmentView::File(file) => {
            Some(app_core::Act::Feed(of.chat.clone(), FeedAct::Open(file.clone())).into())
        }
        AttachmentView::SentReview { review, text, .. } => {
            let open = app_core::review::ReviewAct::OpenRound {
                sent: review.clone(),
                text: text.clone(),
            };
            Some(app_core::Act::Review(of.chat.clone(), open).into())
        }
        _ => None,
    }
}

impl Message<'_> {
    fn feed(&self, act: FeedAct) -> Do {
        app_core::Act::Feed(self.of.chat.clone(), act).into()
    }
}

/// What an agent attached to its words: a picture or video as itself, any
/// other file by its name.
pub fn attached_to(of: &Of, view: &AttachmentView) -> El<Do> {
    let one = match drawn(view) {
        Some(file) => whole(of, file, 420.0, 320.0),
        None => {
            let chip = chip(view, false, &of.here, None);
            match opened(view, of) {
                Some(does) => chip.press(Offer::Ready(does)),
                None => chip,
            }
        }
    };
    row([one]).cross(Align::Start)
}

/// A file among words, no taller than their line, with a cross that takes it
/// `away` where it can be taken out.
pub fn chip(view: &AttachmentView, waiting: bool, here: &Here, away: Option<Offer<Do>>) -> El<Do> {
    let (name, detail) = chip_words(view);
    let ink = if waiting { TERTIARY } else { TEXT };
    let pixels = pictured(view).and_then(|file| here.pixels(file));
    let sign = match pixels {
        Some(pixels) => {
            let (wide, tall) = (pixels.width as f32, pixels.height as f32);
            let scale = (15.0 / wide).max(15.0 / tall);
            let image = picture(pixels.clone()).size(wide * scale, tall * scale);
            layers([image.side(Align::Middle).level(Align::Middle)])
                .size(15.0, 15.0)
                .round(3.0)
                .clip()
        }
        None => mark(chip_icon(view), 12.0, SECONDARY),
    };
    let start = if pixels.is_some() { 3.0 } else { 5.0 };
    let end = if away.is_some() { 0.0 } else { 7.0 };
    let cross = maybe(away, |away| {
        let name = format!("Remove {name}");
        middle(mark(icons::X, 10.0, SECONDARY))
            .size(18.0, 19.0)
            .stiff()
            .name(name.clone())
            .help(name)
            .press(away)
    });
    let chip = row([
        row([sign]).pads([0.0, 0.0, 0.0, start]).width(22.0).stiff(),
        words(span(name.replace(['\n', '\r'], " "), BODY, ink)).cut_middle(),
        match detail.as_str() {
            "" => gui::el::nothing(),
            _ => words(span(detail.clone(), SMALL, SECONDARY))
                .lines(1)
                .stiff()
                .pads([0.0, 0.0, 0.0, 6.0]),
        },
        cross,
    ]);
    let chip = chip
        .height(19.0)
        .pads([0.0, end, 0.0, 0.0])
        .most_width(280.0)
        .fill(CHIP)
        .round(TAG)
        .help(tip(view, &name))
        .name(facts([name, detail]));
    // Its line stays as tall as one of words alone, and it stands in the
    // middle of their capitals.
    layers([chip]).pads([-3.5, 0.0, -0.5, 0.0])
}

/// A paste's first lines, of which its name says nothing; else the whole name,
/// which the chip may have cut.
fn tip(view: &AttachmentView, name: &str) -> String {
    let AttachmentView::Text { text, .. } = view else {
        return name.to_owned();
    };
    match text.match_indices('\n').nth(TIP_LINES - 1) {
        Some((end, _)) => format!("{}\n…", &text[..end]),
        None => text.clone(),
    }
}

/// The first of a long paste, and whether that is all of it.
fn cut(paste: &str) -> (String, bool) {
    let body = paste.strip_suffix('\n').unwrap_or(paste);
    let end = body.match_indices('\n').nth(PASTE_LINES - 1);
    let first = end.map_or(body, |(at, _)| &body[..at]);
    match first.char_indices().nth(PASTE_LETTERS) {
        Some((at, _)) => (format!("{}…", &first[..at]), false),
        None => (first.to_owned(), first.len() == body.len()),
    }
}

fn paste(text: &str, message: &Message<'_>) -> El<Do> {
    let (first, whole) = cut(text);
    let all = message.open && message.toggle.is_some();
    let said = match all {
        true => text.strip_suffix('\n').unwrap_or(text).to_owned(),
        false => first,
    };
    let one = |line: &str| words(span(line.to_owned(), SMALL_CODE, SECONDARY)).leading(2.0);
    // Cut short each line keeps to one, so that a log's long ones leave as
    // much of it to see as any other's.
    let said = match all || (whole && message.toggle.is_some()) || !said.contains('\n') {
        true => one(&said),
        false => column(said.lines().map(|line| one(line).lines(1))).gap(2.0),
    };
    let toggle = message.toggle.clone().filter(|_| !whole);
    let more = maybe(toggle, |toggle| {
        let lines = text.lines().count();
        let name = match (all, lines > PASTE_LINES) {
            (true, _) => "Show less".to_owned(),
            (false, true) => format!("Show all {lines} lines"),
            (false, false) => "Show all".to_owned(),
        };
        words(span(name, SMALL, TEXT))
            .aside()
            .side(Align::Start)
            .press(Offer::Ready(toggle))
    });
    column([said, more])
        .gap(6.0)
        .pad_xy(12.0, 9.0)
        .fill(INSET)
        .border(1.0, LINE)
        .round(CONTROL)
}

/// A command run in a terminal: how it went, and the last it printed.
fn terminal(card: &TerminalCard, message: &Message<'_>) -> El<Do> {
    let title = match card.command.as_str() {
        "" => card.name.clone(),
        command => format!("$ {command}"),
    };
    let went = says::outcome(card);
    let failed = card.exit_code.is_some_and(|code| code != 0);
    let went_ink = if failed { ansi::FAILED } else { ansi::QUIET };
    let more = card.text.as_ref();
    let more = more.filter(|text| text.lines().count() > card.tail.len() + 1);
    let all = more.filter(|_| message.open && message.toggle.is_some());
    let last = match all {
        Some(text) => {
            let text = text.trim_matches('\n').to_owned();
            words(span(text, SMALL_CODE, ansi::INK))
        }
        None => column(card.tail.iter().map(|line| ansi::line(line, SMALL_CODE))),
    };
    let does = match &card.file {
        Some(file) => Some(message.feed(FeedAct::Open(file.clone()))),
        None => message.toggle.clone().filter(|_| more.is_some()),
    };
    const BESIDE: f32 = 14.0;
    let shown = column([
        // How it went stands under the command where the two do not fit on
        // one line.
        by_hand_wide(
            [
                words(span(title, SMALL_CODE.weight(SEMIBOLD), ansi::INK)).lines(1),
                words(span(went, SMALL_CODE, went_ink)).lines(1),
            ],
            |room| {
                let natural = room.natural(0) + BESIDE + room.natural(1);
                (room.least(0).max(room.least(1)), natural)
            },
            |room| {
                let [title, went] = [room.natural(0), room.natural(1)];
                let beside = title + BESIDE + went <= room.width;
                let [first, second] = [title, went].map(|wide| wide.min(room.width));
                let tall = [room.height_at(0, first), room.height_at(1, second)];
                room.put(0, rect(0.0, 0.0, first, tall[0]));
                let (x, y) = match beside {
                    true => (title + BESIDE, 0.0),
                    false => (0.0, tall[0]),
                };
                room.put(1, rect(x, y, second, tall[1]));
                y + tall[1]
            },
        ),
        last,
    ])
    .gap(6.0)
    .pad_xy(12.0, 10.0)
    .fill(ansi::GROUND)
    .border(1.0, LINE)
    .round(CONTROL)
    .clip();
    match does {
        Some(does) => shown.press(Offer::Ready(does)),
        None => shown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str) -> ProsePart {
        ProsePart::Text(ui_format::Markdown::parse(source, false))
    }

    fn image(name: &str) -> ProsePart {
        ProsePart::Attachment(AttachmentView::Image(BlobRef {
            name: name.to_owned(),
            size: 1000,
            width: 200,
            height: 100,
            ..BlobRef::default()
        }))
    }

    fn told(parts: &[ProsePart]) -> Vec<String> {
        let told = pieces(parts).into_iter().map(|piece| match piece {
            Piece::Words(line) => {
                let line = line.iter().map(|one| match one {
                    InLine::Space(space) => (*space).to_owned(),
                    InLine::Words(runs) => runs.iter().map(|run| &*run.text).collect(),
                    InLine::Chip(_) => "[chip]".to_owned(),
                    InLine::Picture(file) => format!("[{}]", file.name),
                });
                line.collect()
            }
            Piece::Block(_) => "block".to_owned(),
            Piece::Paste(_) => "paste".to_owned(),
            Piece::Terminal(_) => "terminal".to_owned(),
            Piece::Pictures(files) => format!("{} pictures", files.len()),
        });
        told.collect()
    }

    #[test]
    fn pictures_stand_where_they_were_put_and_in_the_line_words_go_on_in() {
        let below = [text("Look at these\n"), image("a"), image("b")];
        assert_eq!(told(&below), ["Look at these", "2 pictures"]);
        let within = [text("Make "), image("a"), text(" look like "), image("b")];
        assert_eq!(told(&within), ["Make [a] look like [b]"]);
    }

    #[test]
    fn a_paste_shows_its_first_lines_until_all_is_asked_for() {
        assert_eq!(cut("a\nb\n"), ("a\nb".to_owned(), true));
        let long: String = (0..20).map(|at| format!("{at}\n")).collect();
        assert_eq!(cut(&long), ("0\n1\n2\n3\n4\n5\n6\n7".to_owned(), false));
        assert_eq!(cut(&"é".repeat(1000)).0.chars().count(), 901);
    }
}
