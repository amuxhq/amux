//! What was read of the files open, as they are drawn from.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use app_core::ByteKey;
use app_core::files::{FileContent, FileShows, FileView};
use app_desk::DeskScreen;
use gui::code::Inks;
use gui::paint::Pixels;
use ui_format::{CodeScope, FoundPlace, HighlightedCode, ProseBlock, TokenKind};

use crate::code::shade;
use crate::pictures::{self, Read};
use crate::theme::LOOK;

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
    Prose(Prose),
    Picture(Arc<Pixels>),
    /// A picture that could not be read after all.
    Not,
}

/// A text that reads as prose: its blocks, and the number of each, from 1.
#[derive(Clone)]
pub struct Prose {
    pub blocks: Arc<Vec<ProseBlock>>,
    pub numbers: Arc<Vec<u32>>,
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
    /// The first of them: the line each is on, from 1, and where in it.
    pub places: Vec<(u32, Range<usize>)>,
    /// How many there are.
    pub count: u32,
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
            What::Prose => {
                let blocks = content.prose().blocks;
                let numbers = Arc::new((1..=blocks.len() as u32).collect());
                MadeOf::Shown(Shown::Prose(Prose { blocks, numbers }), None)
            }
            What::Picture => {
                let shown = match pictures::read(content.bytes(), LONGEST) {
                    Read::Picture(pixels) => Shown::Picture(pixels),
                    Read::Not => Shown::Not,
                };
                MadeOf::Shown(shown, None)
            }
            What::Code => MadeOf::Code(Code::of(&content)),
            What::Find(words) => {
                let found = content.find(&words);
                MadeOf::Found(Found {
                    places: in_bytes(content.text(), &found.places),
                    count: found.count,
                    words,
                })
            }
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
            let ink = shade(&LOOK, TokenKind::from_tag(tag));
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
    /// Whether this is the answer for these words, not for ones before.
    pub fn answers(&self, words: &str) -> bool {
        self.words == words
    }

    /// The match gone to after so many steps from the first, round and round.
    pub fn at(&self, steps: i32) -> Option<usize> {
        let count = self.places.len() as i32;
        (count > 0).then(|| steps.rem_euclid(count) as usize)
    }

    /// Those on a line, in bytes of it, each with its number among all.
    pub fn on(&self, line: u32) -> impl Iterator<Item = (Range<usize>, usize)> {
        let first = self.places.partition_point(|it| it.0 < line);
        let here = self.places[first..].iter().zip(first..);
        here.take_while(move |(it, _)| it.0 == line)
            .map(|((_, place), number)| (place.clone(), number))
    }
}

/// The places on their lines in bytes, from UTF-16 units: gone along once,
/// for the many a long line can have.
fn in_bytes(text: &str, places: &[FoundPlace]) -> Vec<(u32, Range<usize>)> {
    let mut places = places.iter().peekable();
    let mut all = Vec::with_capacity(places.len());
    for (number, line) in (1..).zip(text.split('\n')) {
        if places.peek().is_none() {
            break;
        }
        let (mut units, mut at) = (0, 0);
        let mut goes_to = |wanted: u32| {
            for sign in line[at..].chars() {
                if units >= wanted {
                    break;
                }
                units += sign.len_utf16() as u32;
                at += sign.len_utf8();
            }
            at
        };
        while let Some(place) = places.next_if(|it| it.line == number) {
            all.push((number, goes_to(place.start)..goes_to(place.end)));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, words: &str) -> Found {
        let found = ui_format::find_in_text(text, words);
        Found {
            words: words.to_owned(),
            places: in_bytes(text, &found.places),
            count: found.count,
        }
    }

    #[test]
    fn matches_are_where_they_are_after_signs_of_two_units_and_of_several_bytes() {
        let text = "find\nnothing\n🦀 é find, 🦀find\nfind";
        let found = found(text, "find");
        let line = text.split('\n').nth(2).unwrap();
        let on: Vec<_> = found.on(3).collect();
        let numbers: Vec<_> = on.iter().map(|(_, number)| *number).collect();
        assert_eq!(numbers, [1, 2]);
        assert!(on.iter().all(|(place, _)| &line[place.clone()] == "find"));
        assert_eq!(on[1].0, line.rfind("find").unwrap()..line.len());
        assert_eq!((found.on(2).count(), found.on(4).count()), (0, 1));
    }

    #[test]
    fn steps_go_round_the_matches_either_way() {
        let at = [-4, -1, 0, 2, 3].map(|steps| found("a a a", "a").at(steps));
        assert_eq!(at, [2, 2, 0, 2, 0].map(Some));
        assert_eq!(found("a", "b").at(0), None);
    }
}
