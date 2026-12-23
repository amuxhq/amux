//! Words on screen: shaped and broken into lines once, by Parley, for every
//! painter alike.
//!
//! Text is laid out in points and its glyphs scaled as they are painted, so
//! it breaks in the same places at every scale.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use parley::fontique::{Blob, Collection, CollectionOptions};
use parley::{
    FontContext, FontFamily, FontFamilyName, FontFeature, FontStyle, FontWeight, LayoutContext,
    LineHeight, OverflowWrap, PositionedLayoutItem, StyleProperty,
};

use crate::color::Shade;
use crate::geom::{Point, Size, point, size};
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
}

pub fn span(words: impl Into<Cow<'static, str>>, set: Type, color: Shade) -> Span {
    Span {
        words: words.into(),
        set,
        color,
        under: None,
    }
}

/// What gives way when words have more lines than they may.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cut {
    #[default]
    End,
    /// The start, for a path whose end says which it is. One line only.
    Start,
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
}

impl Paragraph {
    pub fn said(&self) -> String {
        self.spans.iter().map(|span| &*span.words).collect()
    }
}

/// The fonts, and what shaping words with them keeps between uses.
pub struct Fonts {
    fonts: FontContext,
    shaping: LayoutContext<u16>,
    /// Each face as it has been used, by its file, its place in it and how it
    /// is varied.
    faces: HashMap<(u64, u32, u16), Arc<Font>>,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

/// A paragraph shaped, before it has a width.
pub struct Shaped {
    said: Paragraph,
    layout: parley::Layout<u16>,
    /// On one line, or as many as its own line breaks make.
    pub natural: f32,
    /// Its longest word.
    pub least: f32,
}

/// A paragraph at a width.
#[derive(Clone, Debug, PartialEq)]
pub struct Lines {
    pub size: Size,
    pub lines: Vec<Line>,
    pub runs: Vec<Run>,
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
    /// Where its first glyph stands on the baseline.
    pub at: Point,
    pub width: f32,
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
        }
    }

    pub fn shape(&mut self, said: Paragraph) -> Shaped {
        let layout = self.build(&said);
        let widths = layout.calculate_content_widths();
        Shaped {
            said,
            layout,
            natural: widths.max,
            least: widths.min,
        }
    }

    fn build(&mut self, said: &Paragraph) -> parley::Layout<u16> {
        let words = said.said();
        // Whole points: lines are then as far apart as the systems' own text
        // puts them, and a column of them ends on a pixel.
        let mut builder = self
            .shaping
            .ranged_builder(&mut self.fonts, &words, 1.0, true);
        builder.push_default(LineHeight::MetricsRelative(1.0));
        builder.push_default(OverflowWrap::Anywhere);
        // A line is at least as tall as the paragraph's own style makes it.
        if let Some(first) = said.spans.first() {
            let family = FontFamilyName::named(first.set.face.family());
            builder.push_default(FontFamily::from(family));
            builder.push_default(StyleProperty::FontSize(first.set.size));
        }
        let mut from = 0;
        for (at, span) in said.spans.iter().enumerate() {
            let range = from..from + span.words.len();
            from = range.end;
            let set = span.set;
            builder.push(StyleProperty::Brush(at as u16), range.clone());
            builder.push(
                FontFamily::from(FontFamilyName::named(set.face.family())),
                range.clone(),
            );
            builder.push(StyleProperty::FontSize(set.size), range.clone());
            builder.push(
                StyleProperty::FontWeight(FontWeight::new(f32::from(set.weight))),
                range.clone(),
            );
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
            if !features.is_empty() {
                builder.push(StyleProperty::FontFeatures(features.into()), range);
            }
        }
        let mut layout = builder.build(&words);
        layout.break_all_lines(None);
        layout
    }

    /// Breaks a paragraph at a width, and cuts what is over its lines.
    pub fn lines(&mut self, shaped: &mut Shaped, width: f32) -> Lines {
        // A paragraph given the width it asked for must not wrap because the
        // sum of its words came out a hair wider.
        let room = width + 0.01;
        shaped.layout.break_all_lines(Some(room));
        let over = (shaped.said.lines).is_some_and(|most| {
            shaped.layout.len() > most || (most == 1 && shaped.layout.width() > room)
        });
        if !over {
            return self.read(&shaped.said, &shaped.layout, false);
        }
        let short = self.shorten(shaped, room);
        let mut layout = self.build(&short);
        layout.break_all_lines(if short.lines == Some(1) {
            None
        } else {
            Some(room)
        });
        self.read(&short, &layout, true)
    }

    /// The paragraph with an ellipsis where it no longer fits.
    fn shorten(&mut self, shaped: &mut Shaped, room: f32) -> Paragraph {
        let said = &shaped.said;
        let most = said.lines.unwrap_or(1).max(1);
        let words = said.said();
        let last = match said.cut {
            Cut::Start => said.spans.last(),
            Cut::End => said.spans.first(),
        };
        let Some(sign) = last.map(|like| span("…", like.set, like.color)) else {
            return said.clone();
        };
        let sign = self
            .build(&Paragraph {
                spans: vec![sign],
                lines: None,
                cut: Cut::End,
                leading: 0.0,
            })
            .width();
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
        let kept = match said.cut {
            Cut::End => {
                let end = advances.iter().take_while(|it| fits(it)).last();
                0..end.map_or(from, |(range, _)| range.end)
            }
            Cut::Start => {
                let start = advances.iter().rev().take_while(|it| fits(it)).last();
                start.map_or(first_break, |(range, _)| range.start)..first_break
            }
        };
        let kept = match said.cut {
            Cut::End => 0..words[kept].trim_end().len(),
            Cut::Start => kept,
        };
        let mut spans = Vec::new();
        let mut at = 0;
        for one in &said.spans {
            let here = at..at + one.words.len();
            at = here.end;
            let (start, end) = (here.start.max(kept.start), here.end.min(kept.end));
            if start < end {
                spans.push(Span {
                    words: one.words[start - here.start..end - here.start]
                        .to_owned()
                        .into(),
                    ..one.clone()
                });
            }
        }
        let (like, at) = match said.cut {
            Cut::End => (spans.last().or(said.spans.first()), spans.len()),
            Cut::Start => (spans.first().or(said.spans.last()), 0),
        };
        if let Some(like) = like {
            let sign = span("…", like.set, like.color);
            spans.insert(at, sign);
        }
        Paragraph {
            spans,
            ..said.clone()
        }
    }

    fn read(&mut self, said: &Paragraph, layout: &parley::Layout<u16>, cut: bool) -> Lines {
        let mut lines = Vec::new();
        let mut runs = Vec::new();
        for (count, line) in layout.lines().enumerate() {
            let down = count as f32 * said.leading;
            let measured = line.metrics();
            lines.push(Line {
                top: measured.block_min_coord + down,
                bottom: measured.block_max_coord + down,
                baseline: measured.baseline + down,
                words: line.text_range(),
            });
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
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
                    at: point(run.offset(), run.baseline() + down),
                    width: run.advance(),
                });
            }
        }
        let height = lines.last().map_or(0.0, |line| line.bottom);
        Lines {
            size: size(layout.width().ceil(), height.ceil()),
            lines,
            runs,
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

impl Shaped {
    pub fn said(&self) -> &Paragraph {
        &self.said
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Shade = Shade::hex(0, 0);

    fn paragraph(words: &'static str, lines: Option<usize>) -> Paragraph {
        Paragraph {
            spans: vec![span(words, Type::words(15.0), INK)],
            lines,
            cut: Cut::End,
            leading: 0.0,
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
        let mut shaped = fonts.shape(from_start);
        let start = fonts.lines(&mut shaped, 80.0);
        let mut shaped = fonts.shape(paragraph("crates/gui/src/text.rs", Some(1)));
        let end = fonts.lines(&mut shaped, 80.0);
        let first = |lines: &Lines| lines.runs[0].glyphs[0].id;
        let last = |lines: &Lines| lines.runs.last().unwrap().glyphs.last().unwrap().id;
        assert_eq!(first(&start), last(&end), "both have the ellipsis there");
        assert_ne!(last(&start), first(&end));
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
        let mut apart = fonts.shape(Paragraph {
            spans: vec![span("!", Type::code(13.0), INK)],
            lines: None,
            cut: Cut::End,
            leading: 0.0,
        });
        let alone = fonts.lines(&mut apart, 500.0);
        assert_eq!(code.glyphs[0].id, alone.runs[0].glyphs[0].id);
    }
}
