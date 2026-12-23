//! A field for a screen reader: each line as it stands, letter by letter,
//! and where the caret is, so that what is typed and passed over is said.

use accesskit::{
    Action, ActionData, ActionRequest, Node as Told, NodeId, Rect as Bounds, Role, TextPosition,
    TextSelection,
};

use crate::caret::Caret;
use crate::el::Id;
use crate::geom::{Point, Rect};
use crate::paragraphs::Paragraphs;
use crate::text::HOLE;

/// A line's letters, each with where it starts and what is said for it: a
/// chip is one letter, said by its name.
struct Line {
    id: NodeId,
    signs: Vec<(usize, String)>,
    end: usize,
    at: Rect,
}

/// The lines of the words that are set in paragraphs.
pub(crate) struct Lines(Vec<Line>);

impl Lines {
    pub fn new(
        id: Id,
        paragraphs: &Paragraphs,
        words: &str,
        chip: impl Fn(usize) -> String,
    ) -> Self {
        let lines = paragraphs.lines().enumerate().map(|(at, (range, place))| {
            let said = &words[range.clone()];
            let mut from = 0;
            let signs = crate::edit::letters(said).into_iter().map(|end| {
                let sign = &said[from..end];
                let start = range.start + from;
                from = end;
                let said = match sign.contains(HOLE) {
                    true => chip(start),
                    false => sign.to_owned(),
                };
                (start, short(said))
            });
            Line {
                id: NodeId(id.within(("line", at)).0),
                signs: signs.collect(),
                end: range.end,
                at: place,
            }
        });
        Self(lines.collect())
    }

    fn position(&self, caret: Caret) -> TextPosition {
        let on = self.0.partition_point(|line| match caret.back {
            true => line.end < caret.at,
            false => line.end <= caret.at,
        });
        let line = &self.0[on.min(self.0.len() - 1)];
        TextPosition {
            node: line.id,
            character_index: line.signs.partition_point(|sign| sign.0 < caret.at),
        }
    }

    /// The place in the words that a position is.
    fn place(&self, position: TextPosition) -> Option<usize> {
        let line = self.0.iter().find(|line| line.id == position.node)?;
        let sign = line.signs.get(position.character_index);
        Some(sign.map_or(line.end, |sign| sign.0))
    }

    /// Puts them, and what is selected, in what is told of the field.
    pub fn tell(
        &self,
        field: &mut Told,
        paragraphs: &Paragraphs,
        words: &str,
        [anchor, caret]: [Caret; 2],
        from: Point,
        scale: f32,
    ) -> Vec<(NodeId, Told)> {
        // The lines say it too, but a field of many has no value from them.
        let signs = self.0.iter().flat_map(|line| &line.signs);
        field.set_value(signs.map(|sign| &*sign.1).collect::<String>());
        field.set_text_selection(TextSelection {
            anchor: self.position(anchor),
            focus: self.position(caret),
        });
        for action in [
            Action::SetTextSelection,
            Action::ReplaceSelectedText,
            Action::SetValue,
            Action::Focus,
        ] {
            field.add_action(action);
        }
        let lines = self.0.iter().map(|line| {
            let mut told = Told::new(Role::TextRun);
            told.set_value(line.signs.iter().map(|it| &*it.1).collect::<String>());
            let long: Vec<u8> = line.signs.iter().map(|it| it.1.len() as u8).collect();
            told.set_character_lengths(long);
            let start = line.signs.first().map_or(line.end, |sign| sign.0);
            let starts = crate::edit::word_starts(&words[start..line.end]);
            let starts = starts.into_iter().filter_map(|at| {
                let sign = line.signs.partition_point(|sign| sign.0 < start + at);
                u8::try_from(sign).ok()
            });
            told.set_word_starts(starts.collect::<Vec<u8>>());
            let at = line.at.moved(from) * scale;
            told.set_bounds(Bounds {
                x0: at.x.into(),
                y0: at.y.into(),
                x1: at.right().into(),
                y1: at.bottom().into(),
            });
            let ends = line.signs.iter().skip(1).map(|sign| sign.0);
            let end = Caret {
                at: line.end,
                back: true,
            };
            let last = match words[..line.end].ends_with('\n') {
                true => line.signs.last().map(|sign| Caret::new(sign.0)),
                false => Some(end),
            };
            let starts = line.signs.first().map(|sign| Caret::new(sign.0));
            let edges = starts.into_iter().chain(ends.map(Caret::new)).chain(last);
            let edges: Vec<f32> = edges
                .map(|caret| paragraphs.caret(caret).x * scale)
                .collect();
            // Where directions mix, letters do not follow each other across,
            // which is all there is a way to say.
            if edges.is_sorted() && !line.signs.is_empty() {
                let positions = &edges[..line.signs.len()];
                let left = line.at.x * scale;
                told.set_character_positions(
                    positions.iter().map(|x| x - left).collect::<Vec<_>>(),
                );
                let widths = edges.windows(2).map(|two| two[1] - two[0]);
                told.set_character_widths(widths.collect::<Vec<_>>());
            }
            (line.id, told)
        });
        let lines: Vec<_> = lines.collect();
        field.set_children(lines.iter().map(|line| line.0).collect::<Vec<_>>());
        lines
    }
}

/// How long a letter may be is told in a byte.
fn short(mut sign: String) -> String {
    let most = (0..=255.min(sign.len())).rev();
    let most = most.into_iter().find(|at| sign.is_char_boundary(*at));
    sign.truncate(most.unwrap_or(0));
    sign
}

/// What a screen reader asked of a field.
pub(crate) enum Asked {
    Select(usize, usize),
    Replace(String),
    ReplaceAll(String),
}

impl Asked {
    pub fn of(request: &ActionRequest, lines: &Lines) -> Option<Self> {
        match (request.action, request.data.as_ref()?) {
            (Action::SetTextSelection, ActionData::SetTextSelection(to)) => Some(Self::Select(
                lines.place(to.anchor)?,
                lines.place(to.focus)?,
            )),
            (Action::ReplaceSelectedText, ActionData::Value(words)) => {
                Some(Self::Replace(words.to_string()))
            }
            (Action::SetValue, ActionData::Value(words)) => {
                Some(Self::ReplaceAll(words.to_string()))
            }
            _ => None,
        }
    }
}
