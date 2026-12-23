//! Words on screen: shaped and broken into lines once, by Parley, for every
//! painter alike.
//!
//! Text is laid out in points and its glyphs scaled as they are painted, so
//! it breaks in the same places at every scale.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use parley::fontique::{Blob, Collection, CollectionOptions, FamilyId, FontInfo};
use parley::{
    Alignment, AlignmentOptions, BreakReason, FontContext, FontFamily, FontFamilyName, FontFeature,
    FontStyle, FontWeight, GenericFamily, IndentOptions, InlineBox, LayoutContext, LineHeight,
    OverflowWrap, PositionedLayoutItem, StyleProperty, TextWrapMode, VerticalAlign,
};

use crate::color::Shade;
use crate::el::Align;
use crate::geom::{Point, Rect, Size, point, rect, size};
use crate::paint::{Font, Glyph, new_id};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Face {
    #[default]
    Words,
    Code,
}

impl Face {
    const fn family(self) -> &'static str {
        match self {
            Self::Words => "Geist",
            Self::Code => "JetBrains Mono",
        }
    }

    /// The file its upright letters come from.
    pub const fn file(self) -> &'static [u8] {
        match self {
            Self::Words => FILES[0],
            Self::Code => FILES[2],
        }
    }
}

const FILES: [&[u8]; 4] = [
    include_bytes!(
        "../../../apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Resources/Fonts/Geist.ttf"
    ),
    include_bytes!(
        "../../../apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Resources/Fonts/Geist-Italic.ttf"
    ),
    include_bytes!(
        "../../../apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Resources/Fonts/JetBrainsMono.ttf"
    ),
    include_bytes!(
        "../../../apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Resources/Fonts/JetBrainsMono-Italic.ttf"
    ),
];

/// How words are set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub face: Face,
    pub size: f32,
    /// 400 is regular, 700 bold.
    pub weight: u16,
    pub italic: bool,
    /// Every digit as wide as the others, so a count can tick without moving
    /// what is beside it.
    pub even_digits: bool,
}

impl Type {
    pub const fn words(size: f32) -> Self {
        Self {
            face: Face::Words,
            size,
            weight: 400,
            italic: false,
            even_digits: false,
        }
    }

    pub const fn code(size: f32) -> Self {
        Self {
            face: Face::Code,
            ..Self::words(size)
        }
    }

    pub const fn sized(self, size: f32) -> Self {
        Self { size, ..self }
    }

    pub const fn weight(self, weight: u16) -> Self {
        Self { weight, ..self }
    }

    pub const fn italic(self) -> Self {
        Self {
            italic: true,
            ..self
        }
    }

    pub const fn even_digits(self) -> Self {
        Self {
            even_digits: true,
            ..self
        }
    }
}

/// Words set one way.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub words: Cow<'static, str>,
    pub set: Type,
    pub color: Shade,
    pub under: Option<Shade>,
    /// The line under them is a row of dots.
    pub dots: bool,
    /// They go on one line where they fit on one.
    pub whole: bool,
    pub through: Option<Shade>,
    /// Drawn behind the words, with rounded ends: a span of code.
    pub behind: Option<Shade>,
    /// Which of its element's links these words are.
    pub link: Option<usize>,
    /// Room for something else that stands among the words, which are then
    /// [`HOLE`] alone.
    pub hole: Option<Size>,
}

/// Stands in the words where something that is not words does.
pub const HOLE: char = '\u{FFFC}';

pub fn span(words: impl Into<Cow<'static, str>>, set: Type, color: Shade) -> Span {
    Span {
        words: words.into(),
        set,
        color,
        under: None,
        dots: false,
        whole: false,
        through: None,
        behind: None,
        link: None,
        hole: None,
    }
}

impl Span {
    /// Room in the words for something this large, its middle on the middle
    /// of the words'.
    pub fn hole(set: Type, room: Size) -> Self {
        Self {
            hole: Some(room),
            ..span("\u{FFFC}", set, Shade::CLEAR)
        }
    }

    pub fn under(self, shade: Shade) -> Self {
        Self {
            under: Some(shade),
            ..self
        }
    }

    pub fn dotted(self, shade: Shade) -> Self {
        Self {
            dots: true,
            ..self.under(shade)
        }
    }

    /// No line ends in these words where one has room for all of them.
    pub fn whole(self) -> Self {
        Self {
            whole: true,
            ..self
        }
    }

    pub fn through(self, shade: Shade) -> Self {
        Self {
            through: Some(shade),
            ..self
        }
    }

    pub fn behind(self, shade: Shade) -> Self {
        Self {
            behind: Some(shade),
            ..self
        }
    }

    pub fn link(self, link: usize) -> Self {
        Self {
            link: Some(link),
            ..self
        }
    }
}

/// What gives way when words have more lines than they may.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cut {
    #[default]
    End,
    /// The start, for a path whose end says which it is. One line only.
    Start,
    /// The middle, for an address whose two ends say which it is. One line
    /// only.
    Middle,
}

/// A run of spans that wraps as one.
#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    pub spans: Vec<Span>,
    /// The most lines it may take; none for as many as it needs.
    pub lines: Option<usize>,
    pub cut: Cut,
    /// Room added between its lines.
    pub leading: f32,
    /// Where lines shorter than the room for them stand.
    pub align: Align,
}

impl Paragraph {
    pub fn of(spans: Vec<Span>) -> Self {
        Self {
            spans,
            lines: None,
            cut: Cut::End,
            leading: 0.0,
            align: Align::Start,
        }
    }

    pub fn said(&self) -> String {
        self.spans.iter().map(|span| &*span.words).collect()
    }
}

/// A font of the system's, for what the ones here have no sign for.
pub struct SystemFont {
    pub file: Arc<dyn AsRef<[u8]> + Send + Sync>,
    /// Which face, in a file that holds several.
    pub face: u32,
}

/// Where the fonts of the system are found. Asked once for each character
/// the bundled fonts lack, so none is read before it is needed.
pub trait SystemFonts {
    /// The font the system would draw this in, beside words in `like`. The
    /// same file is the same [`Arc`] each time.
    fn font_for(&self, sign: char, like: Type) -> Option<SystemFont>;
}

/// The fonts, and what shaping words with them keeps between uses.
pub struct Fonts {
    fonts: FontContext,
    shaping: LayoutContext<u16>,
    /// Each face as it has been used, by its file, its place in it and how it
    /// is varied.
    faces: HashMap<(u64, u32, u16), Arc<Font>>,
    system: Option<Box<dyn SystemFonts>>,
    /// The family each character is drawn in that is not in a bundled face.
    /// None where nothing has a sign for it.
    lacked: HashMap<(Face, char), Option<Arc<str>>>,
    /// The families in each file of the system's read so far, by where its
    /// bytes are, and which faces each has.
    files: HashMap<usize, Vec<(FamilyId, Vec<u32>)>>,
    /// How far apart lines of a face are, by its size.
    heights: HashMap<(Face, u32), f32>,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

/// A paragraph shaped, before it has a width.
pub struct Shaped {
    pub(crate) said: Paragraph,
    pub(crate) layout: parley::Layout<u16>,
    /// On one line, or as many as its own line breaks make.
    pub natural: f32,
    /// Its longest word.
    pub least: f32,
    /// The layout holds pieces of long words together, for the width it was
    /// last broken at.
    held: bool,
    hangs: f32,
}

/// A paragraph at a width.
#[derive(Clone, Debug, PartialEq)]
pub struct Lines {
    pub size: Size,
    pub lines: Vec<Line>,
    pub runs: Vec<Run>,
    /// The room of each [`Span::hole`], in order.
    pub holes: Vec<Rect>,
    /// Some of it does not show.
    pub cut: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub top: f32,
    pub bottom: f32,
    pub baseline: f32,
    pub words: Range<usize>,
}

/// Glyphs drawn alike on one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub font: Arc<Font>,
    pub size: f32,
    pub color: Shade,
    pub under: Option<Shade>,
    pub dots: bool,
    pub through: Option<Shade>,
    pub behind: Option<Shade>,
    /// Where its first glyph stands on the baseline.
    pub at: Point,
    pub width: f32,
    /// How far a line under or through it goes: not under the space the line
    /// was broken at.
    pub lined: f32,
    pub glyphs: Vec<Glyph>,
}

impl Fonts {
    pub fn new() -> Self {
        let mut fonts = FontContext {
            collection: Collection::new(CollectionOptions {
                shared: false,
                system_fonts: false,
            }),
            ..FontContext::default()
        };
        for file in FILES {
            fonts
                .collection
                .register_fonts(Blob::new(Arc::new(file)), None);
        }
        Self {
            fonts,
            shaping: LayoutContext::new(),
            faces: HashMap::new(),
            system: None,
            lacked: HashMap::new(),
            files: HashMap::new(),
            heights: HashMap::new(),
        }
    }

    /// Where to look for what the bundled fonts lack.
    pub fn from_system(&mut self, system: impl SystemFonts + 'static) {
        self.system = Some(Box::new(system));
        self.lacked.clear();
    }

    /// How far apart lines set this way are. Words another font fills in for
    /// do not push them further, so a line keeps its height as they are
    /// typed.
    pub fn line_height(&mut self, set: Type) -> f32 {
        let key = (set.face, set.size.to_bits());
        if let Some(height) = self.heights.get(&key) {
            return *height;
        }
        let mut builder = self.shaping.ranged_builder(&mut self.fonts, "x", 1.0, true);
        builder.push_default(LineHeight::MetricsRelative(1.0));
        builder.push_default(FontFamily::named(set.face.family()));
        builder.push_default(StyleProperty::FontSize(set.size));
        let mut layout = builder.build("x");
        layout.break_all_lines(None);
        let height = layout.height();
        self.heights.insert(key, height);
        height
    }

    /// The families that fill in for what these words' own face lacks.
    fn fill_ins(&mut self, words: &str, set: Type) -> Vec<Arc<str>> {
        let mut families: Vec<Arc<str>> = Vec::new();
        for sign in words.chars().filter(|sign| may_be_lacking(*sign)) {
            let family = match self.lacked.get(&(set.face, sign)) {
                Some(family) => family.clone(),
                None => {
                    let family = self.find(sign, set);
                    self.lacked.insert((set.face, sign), family.clone());
                    family
                }
            };
            families.extend(family.filter(|family| !families.contains(family)));
        }
        families
    }

    fn find(&mut self, sign: char, set: Type) -> Option<Arc<str>> {
        let has = |face: Face| {
            let font = swash::FontRef::from_index(face.file(), 0);
            font.is_some_and(|font| font.charmap().map(sign) != 0)
        };
        if has(set.face) {
            return None;
        }
        let found = self.system.as_ref().and_then(|it| it.font_for(sign, set));
        let Some(found) = found else {
            let other = [Face::Words, Face::Code]
                .into_iter()
                .find(|face| has(*face));
            return other.map(|face| face.family().into());
        };
        let fonts = &mut self.fonts.collection;
        // One file has the signs of a whole script, and is read once.
        let file = Arc::as_ptr(&found.file).cast::<()>() as usize;
        let made = self.files.entry(file).or_insert_with(|| {
            let made = fonts.register_fonts(Blob::new(found.file), None);
            let faces = |faces: Vec<FontInfo>| faces.iter().map(FontInfo::index).collect();
            made.into_iter().map(|(id, its)| (id, faces(its))).collect()
        });
        let (family, _) = made.iter().find(|(_, faces)| faces.contains(&found.face))?;
        if is_picture(sign) {
            fonts.set_generic_families(GenericFamily::Emoji, [*family].into_iter());
        }
        fonts.family_name(*family).map(Into::into)
    }

    pub fn shape(&mut self, said: Paragraph) -> Shaped {
        let layout = self.build(&said, &[]);
        let widths = layout.calculate_content_widths();
        let empty = said.spans.iter().all(|span| span.words.is_empty());
        Shaped {
            said,
            layout,
            natural: if empty { 0.0 } else { widths.max },
            least: if empty { 0.0 } else { widths.min },
            held: false,
            hangs: 0.0,
        }
    }

    /// A line ends inside a `held` stretch only where nothing else fits.
    fn build(&mut self, said: &Paragraph, held: &[Range<usize>]) -> parley::Layout<u16> {
        // No font has a sign for a tab or another control sign. Each is one
        // byte, as a space is, so every place in the words stays.
        let mut words = said.said();
        let mut tabs = Vec::new();
        if words.contains(char::is_control) {
            tabs.extend(words.match_indices('\t').map(|(at, _)| at));
            let blank = |sign: char| sign.is_ascii_control() && sign != '\n';
            words = words.replace(blank, " ");
        }
        // A line nothing is written on is as tall as one that has words.
        if words.is_empty() {
            words.push(' ');
        }
        let only = said.spans.len() == 1;
        let ways: Vec<_> = said
            .spans
            .iter()
            .map(|span| {
                (
                    self.line_height(span.set),
                    self.fill_ins(&span.words, span.set),
                )
            })
            .collect();
        let mut builder = self
            .shaping
            .ranged_builder(&mut self.fonts, &words, 1.0, true);
        builder.push_default(OverflowWrap::Anywhere);
        // A line is at least as tall as the paragraph's own style makes it.
        if let Some((first, (height, _))) = said.spans.first().zip(ways.first()) {
            builder.push_default(LineHeight::Absolute(*height));
            let family = FontFamilyName::named(first.set.face.family());
            builder.push_default(FontFamily::from(family));
            builder.push_default(StyleProperty::FontSize(first.set.size));
        }
        let mut from = 0;
        for (at, (span, (height, fill_ins))) in said.spans.iter().zip(&ways).enumerate() {
            let is_tab = |at: &&usize| (from..from + span.words.len()).contains(*at);
            for &tab in tabs.iter().filter(is_tab) {
                // As wide as four spaces of the face.
                let more = match span.set.face {
                    Face::Words => 0.75,
                    Face::Code => 1.8,
                };
                let more = StyleProperty::LetterSpacing(more * span.set.size);
                builder.push(more, tab..tab + 1);
            }
            let range = match only {
                true => 0..words.len(),
                false => from..from + span.words.len(),
            };
            from = range.end;
            let set = span.set;
            builder.push(StyleProperty::Brush(at as u16), range.clone());
            builder.push(LineHeight::Absolute(*height), range.clone());
            let own = FontFamilyName::named(set.face.family());
            let family = match fill_ins.is_empty() {
                true => FontFamily::from(own),
                false => {
                    let others = fill_ins.iter().map(|name| FontFamilyName::named(name));
                    FontFamily::List([own].into_iter().chain(others).collect())
                }
            };
            builder.push(family, range.clone());
            builder.push(StyleProperty::FontSize(set.size), range.clone());
            builder.push(
                StyleProperty::FontWeight(FontWeight::new(f32::from(set.weight))),
                range.clone(),
            );
            if span.whole {
                builder.push(TextWrapMode::NoWrap, up_to_last(&words, range.clone()));
            }
            if set.italic {
                builder.push(StyleProperty::FontStyle(FontStyle::Italic), range.clone());
            }
            // Code reads as the characters in the file: its face would draw
            // `!=` and `->` as one sign each.
            let features: &[FontFeature] = match (set.face, set.even_digits) {
                (Face::Code, _) => &[FontFeature::new(parley::setting::Tag::new(b"calt"), 0)],
                (Face::Words, true) => &[FontFeature::new(parley::setting::Tag::new(b"tnum"), 1)],
                (Face::Words, false) => &[],
            };
            if let Some(room) = span.hole {
                builder.push_inline_box(InlineBox {
                    id: at as u64,
                    index: range.start,
                    width: room.width,
                    height: room.height,
                    baseline: None,
                    vertical_align: VerticalAlign::MIDDLE,
                });
            }
            if !features.is_empty() {
                builder.push(StyleProperty::FontFeatures(features.into()), range);
            }
        }
        for held in held {
            builder.push(TextWrapMode::NoWrap, up_to_last(&words, held.clone()));
        }
        let mut layout = builder.build(&words);
        let align = match said.align {
            Align::Start | Align::Stretch => Alignment::Start,
            Align::Middle => Alignment::Center,
            Align::End => Alignment::End,
        };
        layout.set_alignment(align, AlignmentOptions::default());
        layout.break_all_lines(None);
        layout
    }

    /// Breaks a paragraph at a width, and cuts what is over its lines.
    pub fn lines(&mut self, shaped: &mut Shaped, width: f32) -> Lines {
        // A paragraph given the width it asked for must not wrap because the
        // sum of its words came out a hair wider.
        let room = width + 0.01;
        if shaped.least > room && shaped.said.spans.iter().any(|span| span.whole) {
            let mut loose = shaped.said.clone();
            loose.spans.iter_mut().for_each(|span| span.whole = false);
            let mut loose = self.shape(loose);
            return self.lines(&mut loose, width);
        }
        if std::mem::take(&mut shaped.held) {
            shaped.lay(self.build(&shaped.said, &[]));
        }
        shaped.layout.break_all_lines(Some(room));
        if shaped.said.lines != Some(1) {
            let held = pieces(shaped, room);
            if !held.is_empty() {
                shaped.lay(self.build(&shaped.said, &held));
                shaped.held = true;
                shaped.layout.break_all_lines(Some(room));
            }
        }
        let over = (shaped.said.lines).is_some_and(|most| {
            shaped.layout.len() > most || (most == 1 && shaped.layout.width() > room)
        });
        if !over {
            return self.read(&shaped.said, &shaped.layout, false);
        }
        let short = self.shorten(shaped, room);
        let mut layout = self.build(&short, &[]);
        layout.break_all_lines(if short.lines == Some(1) {
            None
        } else {
            Some(room)
        });
        let mut lines = self.read(&short, &layout, true);
        if short.cut == Cut::Start && short.align == Align::End {
            // What follows it is read on from its end: the room that was too
            // narrow for one more letter is before it.
            let before = (room - layout.width()).max(0.0);
            for run in &mut lines.runs {
                run.at.x += before;
            }
            lines.size.width += before.floor();
        }
        lines
    }

    /// Breaks a paragraph after so many characters, and so many again.
    pub fn rows(&mut self, shaped: &mut Shaped, long: &[usize]) -> Lines {
        let mut breaker = shaped.layout.break_lines();
        for &long in long {
            breaker.break_next_with_length(long as u32);
        }
        breaker.finish();
        self.read(&shaped.said, &shaped.layout, false)
    }

    /// The paragraph with an ellipsis where it no longer fits.
    fn shorten(&mut self, shaped: &mut Shaped, room: f32) -> Paragraph {
        let said = &shaped.said;
        let most = said.lines.unwrap_or(1).max(1);
        let words = said.said();
        let last = match said.cut {
            Cut::Start => said.spans.last(),
            Cut::End | Cut::Middle => said.spans.first(),
        };
        let Some(sign) = last.map(|like| span("…", like.set, like.color)) else {
            return said.clone();
        };
        let sign = self.build(&Paragraph::of(vec![sign]), &[]).width();
        // The last line it may take starts where the wrapped one does, and
        // takes in as much of the rest as fits beside the ellipsis.
        let (from, first_break) = match most {
            1 => (0, words.find('\n').unwrap_or(words.len())),
            _ => {
                let from = shaped
                    .layout
                    .get(most - 1)
                    .map_or(0, |it| it.text_range().start);
                let rest = words[from..].find('\n').map(|at| from + at);
                (from, rest.unwrap_or(words.len()))
            }
        };
        let mut advances: Vec<(Range<usize>, f32)> = Vec::new();
        for line in shaped.layout.lines() {
            for run in line.runs() {
                for cluster in run.clusters() {
                    advances.push((cluster.text_range(), cluster.advance()));
                }
            }
        }
        advances.sort_by_key(|(range, _)| range.start);
        advances.retain(|(range, _)| range.start >= from && range.end <= first_break);
        let mut used = sign;
        let mut fits = |(_, advance): &&(Range<usize>, f32)| {
            used += advance;
            used <= room
        };
        // Up to where, and from where, it is kept.
        let (end, start) = match said.cut {
            Cut::End => {
                let end = advances.iter().take_while(|it| fits(it)).last();
                let end = end.map_or(from, |(range, _)| range.end);
                (words[..end].trim_end().len(), first_break)
            }
            Cut::Start => {
                let start = advances.iter().rev().take_while(|it| fits(it)).last();
                (0, start.map_or(first_break, |(range, _)| range.start))
            }
            Cut::Middle => {
                let (mut end, mut start) = (0, first_break);
                let mut left = advances.iter();
                // How much wider the start is than the end so far: whichever
                // has less gets the next letter.
                let mut wider = 0.0;
                while let Some(next) = match wider > 0.0 {
                    true => left.next_back(),
                    false => left.next(),
                }
                .filter(|next| fits(next))
                {
                    let (range, advance) = next;
                    match wider > 0.0 {
                        true => (start, wider) = (range.start, wider - advance),
                        false => (end, wider) = (range.end, wider + advance),
                    }
                }
                (end, start)
            }
        };
        let within = |kept: Range<usize>| {
            let mut at = 0;
            let parts = said.spans.iter().filter_map(move |one| {
                let here = at..at + one.words.len();
                at = here.end;
                let (start, end) = (here.start.max(kept.start), here.end.min(kept.end));
                (start < end).then(|| Span {
                    words: one.words[start - here.start..end - here.start]
                        .to_owned()
                        .into(),
                    ..one.clone()
                })
            });
            parts.collect::<Vec<_>>()
        };
        let (mut spans, after) = (within(0..end), within(start..first_break));
        let like = spans.last().or(after.first()).or(said.spans.first());
        if let Some(like) = like {
            let sign = span("…", like.set, like.color);
            spans.push(sign);
        }
        spans.extend(after);
        Paragraph {
            spans,
            ..said.clone()
        }
    }

    fn read(&mut self, said: &Paragraph, layout: &parley::Layout<u16>, cut: bool) -> Lines {
        let mut lines = Vec::new();
        let mut runs = Vec::new();
        let mut holes = Vec::new();
        for (count, line) in layout.lines().enumerate() {
            let down = count as f32 * said.leading;
            let measured = line.metrics();
            // Where the space a line was broken at begins.
            let hangs = match layout.is_rtl() {
                true => 0.0,
                false => measured.hanging_advance,
            };
            let ends = measured.offset + measured.advance - hangs;
            lines.push(Line {
                top: measured.block_min_coord + down,
                bottom: measured.block_max_coord + down,
                baseline: measured.baseline + down,
                words: line.text_range(),
            });
            for item in line.items() {
                let run = match item {
                    PositionedLayoutItem::GlyphRun(run) => run,
                    PositionedLayoutItem::InlineBox(it) => {
                        holes.push((it.id, rect(it.x, it.y + down, it.width, it.height)));
                        continue;
                    }
                };
                let like = &said.spans[usize::from(run.style().brush)];
                let mut x = 0.0;
                let glyphs = run.glyphs().map(|glyph| {
                    let at = x;
                    x += glyph.advance;
                    Glyph {
                        id: glyph.id,
                        x: at + glyph.x,
                        y: glyph.y,
                    }
                });
                runs.push(Run {
                    glyphs: glyphs.collect(),
                    font: self.face(run.run()),
                    size: run.run().font_size(),
                    color: like.color,
                    under: like.under,
                    dots: like.dots,
                    through: like.through,
                    behind: like.behind,
                    at: point(run.offset(), run.baseline() + down),
                    width: run.advance(),
                    lined: (ends - run.offset()).clamp(0.0, run.advance()),
                });
            }
        }
        let height = lines.last().map_or(0.0, |line| line.bottom);
        // Where directions mix they stand in another order than they are said.
        holes.sort_by_key(|(at, _)| *at);
        Lines {
            size: size(layout.width().ceil(), height.ceil()),
            lines,
            runs,
            holes: holes.into_iter().map(|(_, room)| room).collect(),
            cut,
        }
    }

    fn face(&mut self, run: &parley::layout::Run<'_, u16>) -> Arc<Font> {
        let (file, varied) = (run.font(), run.synthesis());
        let axes: Vec<_> = varied
            .variation_settings()
            .map(|(tag, value)| (tag.to_bytes(), value))
            .collect();
        let weight = axes.iter().find(|(tag, _)| tag == b"wght");
        let weight = weight.map_or(0, |(_, value)| *value as u16);
        let key = (file.data.id(), file.index, weight);
        let made = self.faces.entry(key).or_insert_with(|| {
            Arc::new(Font {
                id: new_id(),
                file: file.data.clone().into_raw_parts().0,
                face: file.index,
                axes,
                lean: varied.skew().unwrap_or(0.0),
            })
        });
        made.clone()
    }
}

/// Whether a character is one a font may have no sign for. What only says
/// how its neighbours are drawn never has one.
fn may_be_lacking(sign: char) -> bool {
    !matches!(sign,
        '\0'..='\u{7f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}'
        | HOLE
        | '\u{e0000}'..='\u{e0fff}')
}

/// Drawn as a small picture.
fn is_picture(sign: char) -> bool {
    matches!(sign, '\u{1f000}'..='\u{1faff}' | '\u{2600}'..='\u{27bf}')
}

/// Whether a line may end after a letter goes by that letter, so that to hold
/// a stretch together is to say so of all but its last.
fn up_to_last(words: &str, range: Range<usize>) -> Range<usize> {
    let last = words[range.clone()].chars().next_back();
    range.start..range.end - last.map_or(0, char::len_utf8)
}

/// Where a line had to end inside a word, such as a path, the pieces of that
/// word up to each sign that joins them. One that is wider than the room has
/// to give way itself.
fn pieces(shaped: &Shaped, room: f32) -> Vec<Range<usize>> {
    let lines = shaped.layout.lines();
    let breaks = lines.filter(|line| line.break_reason() == BreakReason::Emergency);
    let breaks: Vec<usize> = breaks.map(|line| line.text_range().end).collect();
    if breaks.is_empty() {
        return Vec::new();
    }
    let words = shaped.said.said();
    let mut found: Vec<Range<usize>> = Vec::new();
    for at in breaks {
        if found.last().is_some_and(|last| at < last.end) {
            continue;
        }
        let blank = char::is_whitespace;
        let start = words[..at].trim_end_matches(|sign| !blank(sign)).len();
        let end = words[at..].find(blank).map_or(words.len(), |to| at + to);
        let joins = |sign: char| matches!(sign, '/' | '\\' | '.' | '-' | '_');
        let mut from = start;
        let mut signs = words[start..end].char_indices().peekable();
        while let Some((at, sign)) = signs.next() {
            let ends = joins(sign) && signs.peek().is_some_and(|(_, next)| !joins(*next));
            if ends || signs.peek().is_none() {
                let to = start + at + sign.len_utf8();
                found.push(from..to);
                from = to;
            }
        }
    }
    let mut wide = vec![0.0; found.len()];
    for run in shaped.layout.lines().flat_map(|line| line.runs()) {
        for cluster in run.clusters() {
            let at = cluster.text_range().start;
            let piece = found.partition_point(|piece| piece.end <= at);
            if found.get(piece).is_some_and(|piece| piece.contains(&at)) {
                wide[piece] += cluster.advance();
            }
        }
    }
    let fits = found.into_iter().zip(wide);
    let fits = fits.filter(|(_, wide)| *wide <= room);
    fits.map(|(piece, _)| piece).collect()
}

impl Shaped {
    /// Lines that go on from the one above start this far in. For the next
    /// time it is broken into lines.
    pub fn hang(&mut self, by: f32) {
        self.hangs = by;
        self.indent();
    }

    /// Takes another layout of the same words.
    fn lay(&mut self, layout: parley::Layout<u16>) {
        self.layout = layout;
        self.indent();
    }

    fn indent(&mut self) {
        let options = IndentOptions {
            hanging: true,
            each_line: false,
        };
        self.layout.set_text_indent(self.hangs, options);
    }

    pub fn said(&self) -> &Paragraph {
        &self.said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caret::Caret;

    const INK: Shade = Shade::hex(0, 0);

    fn paragraph(words: &'static str, lines: Option<usize>) -> Paragraph {
        Paragraph {
            lines,
            ..Paragraph::of(vec![span(words, Type::words(15.0), INK)])
        }
    }

    #[test]
    fn words_wrap_at_the_width_and_take_their_natural_one_on_a_line() {
        let mut fonts = Fonts::new();
        let mut shaped = fonts.shape(paragraph("the quick brown fox jumps", None));
        let natural = shaped.natural;
        let one = fonts.lines(&mut shaped, natural);
        assert_eq!(one.lines.len(), 1);
        let half = natural / 2.0;
        let two = fonts.lines(&mut shaped, half);
        assert!(two.lines.len() >= 2 && two.size.width <= half.ceil());
        assert_eq!(two.lines[0].bottom, two.lines[1].top, "no gap between them");
        // Narrower than any word, it still breaks rather than runs over.
        assert!(fonts.lines(&mut shaped, 16.0).size.width <= 16.0);
    }

    #[test]
    fn centred_words_have_each_line_in_the_middle_and_are_pointed_at_there() {
        let mut fonts = Fonts::new();
        let mut shaped = fonts.shape(Paragraph {
            align: Align::Middle,
            ..paragraph("a longer line\nshort", None)
        });
        let wide = shaped.natural + 100.0;
        let lines = fonts.lines(&mut shaped, wide);
        for run in &lines.runs {
            let after = wide - run.at.x - run.width;
            assert!((run.at.x - after).abs() < 0.5, "{} and {after}", run.at.x);
        }
        let second = shaped.caret(Caret::new(14));
        assert!((second.x - lines.runs[1].at.x).abs() < 0.5);
    }

    #[test]
    fn a_tab_is_room_and_not_a_box_and_moves_no_place_in_the_words() {
        let mut fonts = Fonts::new();
        let mut shaped = fonts.shape(paragraph("a\tb\u{7}", None));
        let lines = fonts.lines(&mut shaped, 500.0);
        let glyphs: Vec<_> = lines
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter())
            .collect();
        // No glyph is the one a font has for what it does not know.
        assert!(glyphs.iter().all(|glyph| glyph.id != 0));
        let [before, after] = [1, 2].map(|at| shaped.caret(Caret::new(at)).x);
        assert!(after - before > 10.0, "{before} {after}");
        assert_eq!(shaped.said().said(), "a\tb\u{7}");
    }

    #[test]
    fn a_line_under_words_ends_with_the_last_of_each_line() {
        let mut fonts = Fonts::new();
        let mut shaped = fonts.shape(paragraph("struck out", None));
        let lines = fonts.lines(&mut shaped, 60.0);
        assert_eq!(lines.lines.len(), 2);
        let mut alone = fonts.shape(paragraph("struck", None));
        let alone = fonts.lines(&mut alone, 60.0).runs[0].width;
        assert!((lines.runs[0].lined - alone).abs() < 0.1);
        assert_eq!(lines.runs[1].lined, lines.runs[1].width);
    }

    #[test]
    fn what_is_over_its_lines_is_cut_where_it_was_asked_to_be() {
        let mut fonts = Fonts::new();
        let glyphs = |lines: &Lines| lines.runs.iter().map(|run| run.glyphs.len()).sum::<usize>();
        for (most, room) in [(1, 90.0), (2, 90.0)] {
            let words = "crates/gui/src/text.rs holds words and\nmore";
            let mut shaped = fonts.shape(paragraph(words, Some(most)));
            let cut = fonts.lines(&mut shaped, room);
            assert!(cut.cut && cut.size.width <= room, "{:?}", cut.size);
            assert_eq!(cut.lines.len(), most);
            assert!(glyphs(&cut) > 5);
        }
        // The same path cut at either end differs in what is left.
        let mut from_start = paragraph("crates/gui/src/text.rs", Some(1));
        from_start.cut = Cut::Start;
        from_start.align = Align::End;
        let mut shaped = fonts.shape(from_start);
        let start = fonts.lines(&mut shaped, 80.0);
        let mut shaped = fonts.shape(paragraph("crates/gui/src/text.rs", Some(1)));
        let end = fonts.lines(&mut shaped, 80.0);
        let first = |lines: &Lines| lines.runs[0].glyphs[0].id;
        let last = |lines: &Lines| lines.runs.last().unwrap().glyphs.last().unwrap().id;
        assert_eq!(first(&start), last(&end), "both have the ellipsis there");
        assert_ne!(last(&start), first(&end));
        let run = start.runs.last().unwrap();
        assert!((run.at.x + run.width - 80.0).abs() < 1.0, "it ends there");
        // An address keeps as much of its start as of its end.
        let mut address = paragraph("ada@example.com · Max", Some(1));
        address.cut = Cut::Middle;
        let mut shaped = fonts.shape(address);
        assert!(!fonts.lines(&mut shaped, 400.0).cut);
        for room in [30.0, 60.0, 90.0, 110.0] {
            let short = fonts.shorten(&mut shaped, room);
            let said = short.said();
            let (before, after) = said.split_once('…').expect("an ellipsis");
            assert!("ada@example.com · Max".starts_with(before));
            assert!("ada@example.com · Max".ends_with(after));
            let mut wide = |words: &str| {
                let one = span(words.to_owned(), Type::words(15.0), INK);
                fonts.build(&Paragraph::of(vec![one]), &[]).width()
            };
            let (before, after, whole) = (wide(before), wide(after), wide(&said));
            assert!((before - after).abs() < 16.0, "{said}: {before} {after}");
            assert!(whole <= room && whole > room - 16.0, "{said}: {whole}");
        }
    }

    #[test]
    fn a_path_wider_than_its_room_breaks_after_its_joining_signs() {
        let mut fonts = Fonts::new();
        let mut broken = |words: &'static str, room: f32| {
            let mut shaped = fonts.shape(paragraph(words, None));
            // At another width first, which leaves nothing behind.
            fonts.lines(&mut shaped, 70.0);
            let lines = fonts.lines(&mut shaped, room);
            assert!(lines.size.width <= room, "{words}: {:?}", lines.size);
            let lines = lines.lines.iter();
            lines.map(|it| &words[it.words.clone()]).collect::<Vec<_>>()
        };
        assert_eq!(
            broken(
                "Open ~/source/old/harbours-map_of.the.north/tides.rs",
                110.0
            ),
            [
                "Open ~/source/",
                "old/harbours-",
                "map_of.the.",
                "north/tides.rs"
            ]
        );
        assert_eq!(
            broken(r"C:\Users\ada\harbours", 90.0),
            [r"C:\Users\", r"ada\", "harbours"]
        );
        // A piece with no room for it gives way, and it alone.
        assert_eq!(
            broken("a/incomprehensibilities/tide", 90.0),
            ["a/", "incomprehen", "sibilities/tide"]
        );
    }

    #[test]
    fn words_held_together_go_to_the_next_line_and_break_only_where_nothing_fits() {
        let mut fonts = Fonts::new();
        let set = Type::words(15.0);
        let said = Paragraph::of(vec![
            span("some words and ", set, INK),
            span("git push", set, INK).whole(),
        ]);
        let starts = |lines: &Lines| {
            lines
                .lines
                .iter()
                .map(|it| it.words.start)
                .collect::<Vec<_>>()
        };
        let mut shaped = fonts.shape(said);
        assert_eq!(starts(&fonts.lines(&mut shaped, 150.0)), [0, 15]);
        assert!(fonts.lines(&mut shaped, 30.0).size.width <= 31.0);
        let said = Paragraph::of(vec![
            span("words (", set, INK),
            span("http://", set, INK).whole(),
            span("localhost", set, INK).whole(),
        ]);
        let mut shaped = fonts.shape(said);
        let parted = starts(&fonts.lines(&mut shaped, 125.0));
        assert_eq!(parted, [0, 14], "between two of them");
    }

    #[test]
    fn words_start_where_the_room_does_or_end_where_it_ends() {
        let mut fonts = Fonts::new();
        let mut first = |align| {
            let mut said = paragraph("a word", None);
            said.align = align;
            let mut shaped = fonts.shape(said);
            let lines = fonts.lines(&mut shaped, 200.0);
            (lines.runs[0].at.x, lines.runs[0].width)
        };
        let (start, wide) = first(Align::Start);
        assert_eq!(start, 0.0);
        assert!((first(Align::End).0 - (200.0 - wide)).abs() < 0.1);
    }

    #[test]
    fn a_weight_and_a_face_are_their_own_fonts_and_code_keeps_its_characters() {
        let mut fonts = Fonts::new();
        let mut said = paragraph("a ", None);
        let bold = Type::words(15.0).weight(600);
        said.spans.push(span("a ", bold, INK));
        said.spans.push(span("!= ->", Type::code(13.0), INK));
        let mut shaped = fonts.shape(said);
        let lines = fonts.lines(&mut shaped, 500.0);
        let [plain, bold, code] = &lines.runs[..] else {
            panic!("three runs, not {}", lines.runs.len());
        };
        assert_ne!(plain.font.id, bold.font.id);
        assert_eq!(bold.font.axes, [(*b"wght", 600.0)]);
        let mut apart = fonts.shape(Paragraph::of(vec![span("!", Type::code(13.0), INK)]));
        let alone = fonts.lines(&mut apart, 500.0);
        assert_eq!(code.glyphs[0].id, alone.runs[0].glyphs[0].id);
    }
}
