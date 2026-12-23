//! What was read of the files open, as they are drawn from.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use app_core::ByteKey;
use app_core::files::{FileContent, FileShows, FileView};
use app_desk::DeskScreen;
use gui::code::Inks;
use gui::paint::Pixels;
use ui_format::{CodeScope, FoundInFile, FoundPlace, HighlightedCode, Markdown, TokenKind};

use crate::code::shade;
use crate::pictures::{self, Read};

/// A text shorter than this is coloured before it is first shown, which
/// nobody notices; a longer one is shown plain until its colours come.
const AT_ONCE: usize = 200_000;
/// The longest side a picture is kept at, for the widest it is drawn.
const LONGEST: u32 = 2560;

/// The contents of the files on screen, by the core's name for each.
#[derive(Default)]
pub struct Contents(HashMap<ByteKey, Held>);

struct Held {
    content: Arc<FileContent>,
    shown: Option<Shown>,
    code: Option<Arc<Code>>,
    found: Option<Arc<Found>>,
    /// Something is being made of it. One thing at a time is: words typed
    /// while others are looked for wait, and only the last of them are.
    busy: bool,
}

#[derive(Clone)]
pub enum Shown {
    Lines(Arc<Lines>),
    Prose(Markdown),
    Picture(Arc<Pixels>),
    /// A picture that could not be read after all.
    Not,
}

/// One line of a text: its number, from 1, and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub number: u32,
    start: u32,
    end: u32,
}

/// A text by its lines.
pub struct Lines {
    content: Arc<FileContent>,
    pub all: Arc<Vec<Line>>,
}

#[derive(Default)]
pub struct Code {
    colours: HighlightedCode,
    scopes: Vec<CodeScope>,
}

#[derive(Debug, PartialEq)]
pub struct Found {
    pub words: String,
    pub places: FoundInFile,
}

pub struct Work(ByteKey, Arc<FileContent>, What);

enum What {
    Lines,
    Prose,
    Picture,
    Code,
    Find(String),
}

pub struct Made(ByteKey, MadeOf);

enum MadeOf {
    Shown(Shown, Option<Code>),
    Code(Code),
    Found(Found),
}

impl Work {
    pub fn run(self) -> Made {
        let Work(key, content, what) = self;
        let made = match what {
            What::Lines => {
                let code = (content.text().len() < AT_ONCE).then(|| Code::of(&content));
                MadeOf::Shown(Shown::Lines(Arc::new(Lines::of(content))), code)
            }
            What::Prose => MadeOf::Shown(Shown::Prose(content.prose()), None),
            What::Picture => {
                let shown = match pictures::read(content.bytes(), LONGEST) {
                    Read::Picture(pixels) => Shown::Picture(pixels),
                    Read::Not => Shown::Not,
                };
                MadeOf::Shown(shown, None)
            }
            What::Code => MadeOf::Code(Code::of(&content)),
            What::Find(words) => MadeOf::Found(Found {
                places: content.find(&words),
                words,
            }),
        };
        Made(key, made)
    }
}

impl Contents {
    /// What there is to make for the files on this screen, each thing said
    /// once. What is of files no longer on it is let go.
    pub(crate) fn work(
        &mut self,
        desk: &DeskScreen,
        read: impl Fn(&ByteKey) -> Option<Arc<FileContent>>,
    ) -> Vec<Work> {
        let open = || desk.files.values().flat_map(|pane| &pane.open);
        self.0
            .retain(|key, _| open().any(|file| key_of(file) == Some(key)));
        let mut all = Vec::new();
        for file in open() {
            let Some(key) = key_of(file) else { continue };
            if !self.0.contains_key(key) {
                let Some(content) = read(key) else { continue };
                let held = Held {
                    content,
                    shown: None,
                    code: None,
                    found: None,
                    busy: false,
                };
                self.0.insert(key.clone(), held);
            }
            let held = self.0.get_mut(key).expect("just put there");
            if held.busy {
                continue;
            }
            let words = file.search.as_ref().map(|it| &*it.words.words.text);
            let words = words.unwrap_or_default();
            if words.is_empty() {
                held.found = None;
            }
            let what = match (&file.shows, &held.shown) {
                (FileShows::Lines(_), Some(Shown::Lines(_))) => {
                    let found = held.found.as_ref().map(|it| &*it.words);
                    match &held.code {
                        None => What::Code,
                        Some(_) if !words.is_empty() && found != Some(words) => {
                            What::Find(words.to_owned())
                        }
                        Some(_) => continue,
                    }
                }
                (FileShows::Prose(_), Some(Shown::Prose(_))) => continue,
                (FileShows::Picture { .. }, Some(_)) => continue,
                (FileShows::Prose(_), _) => What::Prose,
                (FileShows::Picture { .. }, None) => What::Picture,
                _ => What::Lines,
            };
            held.busy = true;
            all.push(Work(key.clone(), held.content.clone(), what));
        }
        all
    }

    pub(crate) fn take(&mut self, Made(key, made): Made) {
        // It may have been closed meanwhile.
        let Some(held) = self.0.get_mut(&key) else {
            return;
        };
        held.busy = false;
        match made {
            MadeOf::Shown(shown, code) => {
                held.shown = Some(shown);
                if let Some(code) = code {
                    held.code = Some(Arc::new(code));
                }
            }
            MadeOf::Code(code) => held.code = Some(Arc::new(code)),
            MadeOf::Found(found) => held.found = Some(Arc::new(found)),
        }
    }

    /// What there is to draw of a file, once that is made.
    pub fn shown(&self, key: &ByteKey) -> Option<&Shown> {
        self.0.get(key)?.shown.as_ref()
    }

    pub fn code(&self, key: &ByteKey) -> Option<&Arc<Code>> {
        self.0.get(key)?.code.as_ref()
    }

    /// Where the words last looked for are.
    pub fn found(&self, key: &ByteKey) -> Option<&Arc<Found>> {
        self.0.get(key)?.found.as_ref()
    }
}

fn key_of(file: &FileView) -> Option<&ByteKey> {
    match &file.shows {
        FileShows::Lines(key) | FileShows::Prose(key) | FileShows::Picture { content: key, .. } => {
            Some(key)
        }
        _ => None,
    }
}

impl Lines {
    fn of(content: Arc<FileContent>) -> Self {
        let text = content.text();
        let mut all = Vec::new();
        let mut start = 0;
        // What ends the last line starts none.
        for line in text.split_inclusive('\n') {
            let words = line.strip_suffix('\n').unwrap_or(line);
            let words = words.strip_suffix('\r').unwrap_or(words);
            all.push(Line {
                number: all.len() as u32 + 1,
                start: start as u32,
                end: (start + words.len()) as u32,
            });
            start += line.len();
        }
        let all = Arc::new(all);
        Self { content, all }
    }

    pub fn text(&self, line: Line) -> &str {
        &self.content.text()[line.start as usize..line.end as usize]
    }
}

impl Code {
    fn of(content: &FileContent) -> Self {
        Self {
            colours: content.code(),
            scopes: content.scopes(),
        }
    }

    /// The colours of a line.
    pub fn inks(&self, line: Line) -> Inks {
        let spans = self.colours.lines.get(line.number as usize - 1);
        let spans = spans.map_or(&[][..], |spans| spans.as_chunks::<3>().0);
        let ink = |&[from, to, tag]: &[u32; 3]| {
            let ink = shade(TokenKind::from_tag(tag));
            (from as usize..to as usize, ink)
        };
        Arc::new(spans.iter().map(ink).collect())
    }

    /// The functions and types a line is in, the outermost first.
    pub fn scope(&self, line: u32) -> &[String] {
        ui_format::scope_at(&self.scopes, line)
    }
}

impl Found {
    /// The match gone to after so many steps from the first, round and round.
    pub fn at(&self, steps: i32) -> Option<usize> {
        let count = self.places.places.len() as i32;
        (count > 0).then(|| steps.rem_euclid(count) as usize)
    }

    /// Those on a line, in bytes of it, each with its number among all.
    pub fn on(&self, line: Line, text: &str) -> Vec<(Range<usize>, usize)> {
        let all = &self.places.places;
        let first = all.partition_point(|it| it.line < line.number);
        let here = all[first..]
            .iter()
            .take_while(|it| it.line == line.number)
            .zip(first..);
        here.map(|(place, number)| (bytes(text, place), number))
            .collect()
    }
}

/// Where a match counted in UTF-16 units is.
fn bytes(text: &str, place: &FoundPlace) -> Range<usize> {
    let mut units = 0;
    let mut ends = [text.len(); 2];
    let wanted = [place.start, place.end];
    let signs = text.char_indices().chain([(text.len(), ' ')]);
    for (at, sign) in signs {
        for (end, wanted) in ends.iter_mut().zip(wanted) {
            if units == wanted {
                *end = at;
            }
        }
        units += sign.len_utf16() as u32;
    }
    ends[0]..ends[1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_match_is_where_it_is_after_signs_of_two_units_and_of_several_bytes() {
        let text = "🦀 é find";
        let place = ui_format::find_in_text(text, "find").places[0];
        assert_eq!(&text[bytes(text, &place)], "find");
    }

    #[test]
    fn steps_go_round_the_matches_either_way() {
        let found = Found {
            words: "a".to_owned(),
            places: ui_format::find_in_text("a a a", "a"),
        };
        let at = [-4, -1, 0, 2, 3].map(|steps| found.at(steps));
        assert_eq!(at, [2, 2, 0, 2, 0].map(Some));
        let none = Found {
            words: "b".to_owned(),
            places: ui_format::find_in_text("a", "b"),
        };
        assert_eq!(none.at(1), None);
    }
}
