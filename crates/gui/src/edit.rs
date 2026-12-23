//! What is being written: the words, the caret, what is selected, undo, and
//! what an input method has not finished yet. No layout, and no system.
//!
//! The app holds the words; this holds them while they are typed, and says
//! what changed as an [`Edit`]: this range of the words you last gave became
//! these. When the app itself changes them it gives them again under another
//! number, and these take their place. Edits already made to the older ones
//! go out under the older number, and an app that hears one answers with a
//! newer number again.
//!
//! Nothing crosses in either direction while an input method composes: half
//! a word is nobody's words yet, and putting others in its place would throw
//! it away.
//!
//! Places are bytes in here and UTF-16 units outside, which is what both
//! systems count in.

use std::ops::Range;

use icu_segmenter::{GraphemeClusterSegmenter, WordSegmenter};

use crate::caret::Caret;
use crate::text::HOLE;
use crate::window::Selection;

/// Words with chips among them: a file, a long paste, anything that moves
/// and goes as one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    /// [`HOLE`] stands where each chip is.
    pub words: String,
    /// One for each of those, in order.
    pub chips: Vec<u64>,
}

/// A change made to the words a field was last given, and to its own edits
/// since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub rev: u64,
    /// In UTF-16 units, a chip as one.
    pub range: Range<usize>,
    pub with: Text,
}

/// The words an app has for a field. They are taken when `rev` is another,
/// and at no other time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub rev: u64,
    pub text: Text,
}

impl Text {
    /// Words without any chip: marks that would stand for one are left out.
    pub fn plain(words: impl Into<String>) -> Self {
        let mut words: String = words.into();
        words.retain(|sign| sign != HOLE);
        Self {
            words,
            chips: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// For the clipboard, from the field of this number.
    pub(crate) fn to_clip(&self, field: u64) -> Vec<u8> {
        let heads = [this_run(), field, self.chips.len() as u64];
        let heads = heads.into_iter().chain(self.chips.iter().copied());
        let heads = heads.chain([self.words.len() as u64]);
        let mut clip: Vec<u8> = heads.flat_map(u64::to_le_bytes).collect();
        clip.extend(self.words.as_bytes());
        clip
    }

    /// What [`Self::to_clip`] made for this field. A chip is told by its
    /// number only in the field it was in, and while the app runs.
    pub(crate) fn of_clip(clip: &[u8], field: u64) -> Option<Self> {
        let mut rest = clip;
        let mut next = || {
            let (head, after) = rest.split_first_chunk()?;
            rest = after;
            Some(u64::from_le_bytes(*head))
        };
        if (next()?, next()?) != (this_run(), field) {
            return None;
        }
        let chips = (0..next()?).map(|_| next()).collect::<Option<_>>()?;
        let long = usize::try_from(next()?).ok()?;
        // The system may hand out more than it was given.
        let words = String::from_utf8(rest.get(..long)?.to_vec()).ok()?;
        Some(Self { words, chips })
    }

    /// Without these chips.
    pub(crate) fn without(&self, gone: &[u64]) -> Self {
        let mut chips = self.chips.iter().copied();
        let mut left = Self::default();
        for sign in self.words.chars() {
            if sign == HOLE {
                match chips.next() {
                    Some(chip) if !gone.contains(&chip) => left.chips.push(chip),
                    _ => continue,
                }
            }
            left.words.push(sign);
        }
        left
    }

    /// Which chip the mark at a place stands for.
    pub fn chip_at(&self, at: usize) -> Option<u64> {
        let here = self.words.get(at..)?.starts_with(HOLE);
        here.then(|| self.chips.get(marks(&self.words[..at])).copied())?
    }

    fn slice(&self, range: Range<usize>) -> Self {
        let words = &self.words[range.clone()];
        let first = marks(&self.words[..range.start]);
        let last = (first + marks(words)).min(self.chips.len());
        Self {
            words: words.to_owned(),
            chips: self.chips[first.min(last)..last].to_vec(),
        }
    }

    fn splice(&mut self, range: Range<usize>, with: &Self) {
        let first = marks(&self.words[..range.start]).min(self.chips.len());
        let last = first + marks(&self.words[range.clone()]);
        let last = last.min(self.chips.len());
        self.chips.splice(first..last, with.chips.iter().copied());
        self.words.replace_range(range, &with.words);
    }

    /// As it is copied: each chip as what it is called.
    pub fn said(&self, name: impl Fn(u64) -> String) -> String {
        let mut chips = self.chips.iter();
        let mut said = String::new();
        for sign in self.words.chars() {
            match (sign, sign == HOLE) {
                (_, true) => said.extend(chips.next().map(|chip| format!("[{}]", name(*chip)))),
                (sign, _) => said.push(sign),
            }
        }
        said
    }
}

/// A number no other run of the app has.
fn this_run() -> u64 {
    use std::hash::BuildHasher as _;
    static RUN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *RUN.get_or_init(|| std::hash::RandomState::new().hash_one(0))
}

fn marks(words: &str) -> usize {
    words.matches(HOLE).count()
}

/// Words from elsewhere as they go into a field: with one kind of line
/// break, and nothing in them that would not show. Of several lines a field
/// of one line makes one.
pub fn cleaned(words: &str, one_line: bool) -> String {
    let words = words.replace("\r\n", "\n");
    let words = words.replace(['\r', '\u{85}', '\u{2028}', '\u{2029}'], "\n");
    let shows = |sign: &char| matches!(sign, '\n' | '\t') || !(sign.is_control() || *sign == HOLE);
    let words: String = words.chars().filter(shows).collect();
    match one_line {
        true => words.trim_end_matches('\n').replace(['\n', '\t'], " "),
        false => words,
    }
}

/// The one place two texts differ, as narrow as it can be.
fn difference(was: &Text, now: &Text) -> Option<(Range<usize>, Text)> {
    let units = |text: &Text| -> Vec<(char, Option<u64>)> {
        let mut chips = text.chips.iter().copied();
        let signs = text.words.chars();
        signs
            .map(|sign| (sign, (sign == HOLE).then(|| chips.next()).flatten()))
            .collect()
    };
    let (a, b) = (units(was), units(now));
    let long = |units: &[(char, Option<u64>)]| units.iter().map(|it| it.0.len_utf8()).sum();
    let head = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev());
    let tail = tail.take_while(|(a, b)| a == b).count();
    let start: usize = long(&a[..head]);
    let end: usize = long(&a[a.len() - tail..]);
    let range = start..was.words.len() - end;
    let with = now.slice(start..now.words.len() - end);
    (!range.is_empty() || !with.is_empty()).then_some((range, with))
}

/// How a change came about, which says what one undo takes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// A key: joins those before it.
    Typing,
    /// Rubbing out, one at a time.
    Rubbing,
    /// Anything done at once.
    Once,
}

#[derive(Clone, Debug)]
struct Step {
    at: usize,
    was: Text,
    now: Text,
    by: By,
    /// What was selected before it.
    selected: (usize, Caret),
}

#[derive(Clone, Debug)]
struct Composing {
    range: Range<usize>,
    before: Text,
    selected: (usize, Caret),
}

#[derive(Clone, Debug, Default)]
pub struct Writing {
    text: Text,
    rev: u64,
    from: usize,
    to: Caret,
    composing: Option<Composing>,
    /// Given while something was being composed.
    later: Option<Given>,
    done: Vec<Step>,
    undone: Vec<Step>,
    /// The next key starts a step of its own.
    apart: bool,
    /// What Control K took.
    cut_line: String,
    out: Vec<Edit>,
    /// Moves with the words, and with the selection.
    pub words_moved: u64,
    pub caret_moved: u64,
}

impl Writing {
    pub fn new(given: Given) -> Self {
        let end = given.text.words.len();
        Self {
            text: given.text,
            rev: given.rev,
            from: end,
            to: Caret::new(end),
            ..Self::default()
        }
    }

    pub fn text(&self) -> &Text {
        &self.text
    }

    pub fn words(&self) -> &str {
        &self.text.words
    }

    /// What was changed since this was last asked.
    pub fn take_edits(&mut self) -> Vec<Edit> {
        std::mem::take(&mut self.out)
    }

    pub fn has_edits(&self) -> bool {
        !self.out.is_empty()
    }

    // Counting as the systems do.

    pub fn units(&self, at: usize) -> usize {
        self.words()[..at].encode_utf16().count()
    }

    pub fn bytes(&self, units: usize) -> usize {
        let mut left = units;
        for (at, sign) in self.words().char_indices() {
            if left < sign.len_utf16() {
                return at;
            }
            left -= sign.len_utf16();
        }
        self.words().len()
    }

    fn bytes_of(&self, range: Range<usize>) -> Range<usize> {
        let start = self.bytes(range.start);
        start..self.bytes(range.end).max(start)
    }

    // Where the caret is.

    pub fn caret(&self) -> Caret {
        self.to
    }

    pub fn anchor(&self) -> usize {
        self.from
    }

    pub fn selected(&self) -> Range<usize> {
        self.from.min(self.to.at)..self.from.max(self.to.at)
    }

    pub fn selected_text(&self) -> Text {
        self.text.slice(self.selected())
    }

    /// The selection as an input method hears of it.
    pub fn selection(&self) -> Selection {
        Selection {
            from: self.units(self.from),
            to: self.units(self.to.at),
        }
    }

    pub fn composing(&self) -> Option<Range<usize>> {
        self.composing.as_ref().map(|it| it.range.clone())
    }

    fn put_caret(&mut self, from: usize, to: Caret) {
        if (self.from, self.to) != (from, to) {
            (self.from, self.to) = (from, to);
            self.caret_moved += 1;
        }
    }

    /// The caret goes here, ending what is composed; the selection goes with
    /// it unless it `extends`.
    pub fn go(&mut self, to: Caret, extends: bool) {
        self.finish();
        let end = self.words().len();
        let to = Caret {
            at: to.at.min(end),
            ..to
        };
        let from = if extends { self.from } else { to.at };
        self.put_caret(from, to);
        self.apart = true;
    }

    pub fn select(&mut self, from: usize, to: usize) {
        self.go(Caret::new(from), false);
        self.go(Caret::new(to), true);
    }

    /// What an input method selects, which may be within what it composes.
    pub fn select_units(&mut self, selection: Selection) {
        let (from, to) = (self.bytes(selection.from), self.bytes(selection.to));
        self.put_caret(from, Caret::new(to));
        self.apart = true;
    }

    // Changing the words.

    fn splice(&mut self, range: Range<usize>, with: &Text) {
        self.text.splice(range.clone(), with);
        let end = range.start + with.words.len();
        self.words_moved += 1;
        // At the end of what was typed, on its line where that wraps.
        let back = !with.words.is_empty() && !with.words.ends_with('\n');
        self.put_caret(end, Caret { at: end, back });
    }

    fn tell(&mut self, range: Range<usize>, with: &Text) {
        self.out.push(Edit {
            rev: self.rev,
            range: self.units(range.start)..self.units(range.end),
            with: with.clone(),
        });
    }

    fn change(&mut self, range: Range<usize>, with: Text, by: By) {
        let selected = (self.from, self.to);
        let was = self.text.slice(range.clone());
        if was == with {
            self.go(Caret::new(range.end), false);
            return;
        }
        self.tell(range.clone(), &with);
        self.splice(range.clone(), &with);
        self.keep(range.start, was, with, by, selected);
    }

    /// Remembers a change for undo, as part of the last where both are
    /// somebody typing on.
    fn keep(&mut self, at: usize, was: Text, now: Text, by: By, selected: (usize, Caret)) {
        self.undone.clear();
        let apart = std::mem::replace(&mut self.apart, by == By::Once);
        if let Some(last) = self.done.last_mut()
            && !apart
            && last.by == by
        {
            let ends = last.at + last.now.words.len();
            if by == By::Typing && was.is_empty() && at == ends && !last.now.words.ends_with('\n') {
                last.now.words.push_str(&now.words);
                return;
            }
            if by == By::Rubbing && now.is_empty() && last.now.is_empty() {
                if at + was.words.len() == last.at {
                    last.at = at;
                    let after = std::mem::replace(&mut last.was, was);
                    let end = last.was.words.len();
                    last.was.splice(end..end, &after);
                    return;
                }
                if at == last.at {
                    let end = last.was.words.len();
                    last.was.splice(end..end, &was);
                    return;
                }
            }
        }
        self.done.push(Step {
            at,
            was,
            now,
            by,
            selected,
        });
    }

    /// Words typed, in place of a range, or of what is composed, or of the
    /// selection.
    pub fn typed(&mut self, range: Option<Range<usize>>, words: String) {
        let range = range.map(|range| self.bytes_of(range));
        let with = Text::plain(words);
        match self.composing.as_ref().map(|it| it.range.clone()) {
            Some(composed) => {
                self.splice(range.unwrap_or(composed), &with);
                self.finish();
            }
            None => self.change(range.unwrap_or(self.selected()), with, By::Typing),
        }
    }

    /// Words or chips put in at once, over the selection. One undo takes
    /// them out again.
    pub fn put(&mut self, text: Text) {
        self.finish();
        self.change(self.selected(), text, By::Once);
    }

    /// Takes a range out, or the selection if there is one.
    pub fn rub_out(&mut self, range: Range<usize>) {
        self.finish();
        match self.selected() {
            selected if !selected.is_empty() => {
                self.change(selected, Text::default(), By::Once);
            }
            _ if range.is_empty() => {}
            _ => self.change(range, Text::default(), By::Rubbing),
        }
    }

    /// Moves what is selected to a place outside it.
    pub fn carry(&mut self, to: usize) {
        self.finish();
        let was = self.selected();
        if (was.start..=was.end).contains(&to) {
            return;
        }
        let carried = self.text.slice(was.clone());
        // As one change, so that one undo puts it back.
        let whole = was.start.min(to)..was.end.max(to);
        let mut now = self.text.slice(whole.clone());
        let (was, to) = (
            was.start - whole.start..was.end - whole.start,
            to - whole.start,
        );
        now.splice(was.clone(), &Text::default());
        let to = if to > was.start { to - was.len() } else { to };
        now.splice(to..to, &carried);
        self.change(whole.clone(), now, By::Once);
        let at = whole.start + to;
        self.select(at, at + carried.words.len());
    }

    /// Everything from the caret to the end of its paragraph, or the break
    /// there; kept to be put back with [`Self::put_line`].
    pub fn cut_to_end(&mut self) {
        let at = self.selected().end;
        let end = self.paragraph(at).end;
        let end = if end == at { self.after(at) } else { end };
        self.go(Caret::new(at), false);
        self.cut_line = Text::said(&self.text.slice(at..end), |_| String::new());
        self.rub_out(at..end);
    }

    pub fn put_line(&mut self) {
        self.put(Text::plain(self.cut_line.clone()));
    }

    /// Swaps the letters around the caret.
    pub fn swap(&mut self) {
        let caret = self.to.at;
        let line = self.paragraph(caret);
        let end = if caret == line.end {
            caret
        } else {
            self.after(caret)
        };
        let middle = self.before(end);
        let start = self.before(middle);
        if start < line.start || middle == end || start == middle {
            return;
        }
        let mut now = self.text.slice(middle..end);
        let to = now.words.len();
        now.splice(to..to, &self.text.slice(start..middle));
        self.finish();
        self.change(start..end, now, By::Once);
    }

    pub fn undo(&mut self) {
        self.finish();
        let Some(step) = self.done.pop() else { return };
        let range = step.at..step.at + step.now.words.len();
        self.tell(range.clone(), &step.was);
        self.splice(range, &step.was);
        self.put_caret(step.selected.0, step.selected.1);
        self.undone.push(step);
        self.apart = true;
    }

    pub fn redo(&mut self) {
        self.finish();
        let Some(step) = self.undone.pop() else {
            return;
        };
        let range = step.at..step.at + step.was.words.len();
        self.tell(range.clone(), &step.now);
        self.splice(range, &step.now);
        self.done.push(step);
        self.apart = true;
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    // Composing.

    fn begin(&mut self, range: Range<usize>) {
        match &mut self.composing {
            Some(composing) => composing.range = range,
            None => {
                self.composing = Some(Composing {
                    range,
                    before: self.text.clone(),
                    selected: (self.from, self.to),
                });
            }
        }
    }

    /// What an input method has so far, and what is selected within it.
    pub fn compose(&mut self, range: Option<Range<usize>>, words: &str, selected: Range<usize>) {
        let range = range.map(|range| self.bytes_of(range));
        let range = range.or(self.composing()).unwrap_or(self.selected());
        let with = Text::plain(words);
        self.begin(range.clone());
        self.splice(range.clone(), &with);
        let end = range.start + with.words.len();
        self.begin(range.start..end);
        if with.is_empty() {
            self.finish();
            return;
        }
        let start = self.units(range.start);
        let from = self.bytes(start + selected.start).min(end);
        let to = self.bytes(start + selected.end).min(end);
        self.put_caret(from, Caret { at: to, back: true });
    }

    /// Words already there are composed again.
    pub fn recompose(&mut self, range: Range<usize>) {
        let range = self.bytes_of(range);
        self.begin(range);
        self.words_moved += 1;
    }

    /// What is composed stays as it is, and is the person's.
    pub fn finish(&mut self) {
        let Some(composing) = self.composing.take() else {
            return;
        };
        self.words_moved += 1;
        let later = self.later.take();
        let Some((range, with)) = difference(&composing.before, &self.text) else {
            if let Some(later) = later {
                self.give(later);
            }
            return;
        };
        // Counted in the words as they were before it.
        let units = |at: usize| composing.before.words[..at].encode_utf16().count();
        self.out.push(Edit {
            rev: self.rev,
            range: units(range.start)..units(range.end),
            with: with.clone(),
        });
        let was = composing.before.slice(range.clone());
        self.keep(range.start, was, with, By::Typing, composing.selected);
    }

    /// The app has other words for it.
    pub fn give(&mut self, given: Given) {
        if given.rev == self.rev {
            return;
        }
        if self.composing.is_some() {
            self.later = Some(given);
            return;
        }
        self.rev = given.rev;
        // The edits not taken yet were made to the older words, and go out
        // under their number.
        let after = self.text.slice(self.selected().end..self.words().len());
        let selected = (self.from, self.to);
        let Some((range, with)) = difference(&self.text, &given.text) else {
            return;
        };
        let was = self.text.slice(range.clone());
        self.splice(range.clone(), &with);
        // Before what stood after it, as when something is put in there or
        // ahead of everything; or else at the end.
        let words = self.words();
        let at = match words.ends_with(&after.words) {
            true => words.len() - after.words.len(),
            false => words.len(),
        };
        self.put_caret(at, Caret::new(at));
        if self.text.is_empty() {
            // What went with a message does not come back by undo.
            (self.done, self.undone) = (Vec::new(), Vec::new());
        } else {
            self.keep(range.start, was, with, By::Once, selected);
        }
    }

    // Finding the way about in the words.

    /// The paragraph a place is in, without its line break.
    pub fn paragraph(&self, at: usize) -> Range<usize> {
        let words = self.words();
        let start = words[..at].rfind('\n').map_or(0, |it| it + 1);
        let end = words[at..].find('\n').map_or(words.len(), |it| at + it);
        start..end
    }

    /// One letter on, in the order they are written.
    pub fn after(&self, at: usize) -> usize {
        let mut ends = GraphemeClusterSegmenter::new().segment_str(&self.words()[at..]);
        at + ends.find(|end| *end > 0).unwrap_or(0)
    }

    pub fn before(&self, at: usize) -> usize {
        let paragraph = self.paragraph(at);
        let from = if paragraph.start == at {
            at.saturating_sub(1)
        } else {
            paragraph.start
        };
        let ends = GraphemeClusterSegmenter::new().segment_str(&self.words()[from..at]);
        from + ends.take_while(|end| from + end < at).last().unwrap_or(0)
    }

    /// The end of the word here or of the next one.
    pub fn word_end(&self, at: usize) -> usize {
        ends_of(self.words(), at, true)
    }

    /// The start of the word here or of the one before.
    pub fn word_start(&self, at: usize) -> usize {
        ends_of(self.words(), at, false)
    }

    /// The start of the next word or sign, or the end of the line.
    pub fn next_start(&self, at: usize) -> usize {
        let line = self.paragraph(at);
        if at == line.end {
            return self.after(at);
        }
        let starts = self.starts(line.clone());
        let next = starts.into_iter().find(|start| *start > at);
        next.unwrap_or(line.end)
    }

    /// The start of this word or sign, or of the one before.
    pub fn previous_start(&self, at: usize) -> usize {
        let line = self.paragraph(at);
        if at == line.start {
            return self.before(at);
        }
        let starts = self.starts(line.clone());
        let last = starts.into_iter().rfind(|start| *start < at);
        last.unwrap_or(line.start)
    }

    /// Where the words and the runs of signs of a line start.
    fn starts(&self, line: Range<usize>) -> Vec<usize> {
        let mut starts = Vec::new();
        let mut in_signs = false;
        let words = &self.words()[line.clone()];
        for (at, is_word) in segments(words) {
            let is_space = words[at.clone()].chars().all(char::is_whitespace);
            let signs = !is_space && !is_word;
            if !is_space && !(signs && in_signs) {
                starts.push(line.start + at.start);
            }
            in_signs = signs;
        }
        starts
    }
}

/// A line cut into words and what is between them, saying of each whether it
/// is a word. Where a script writes none between them, by a dictionary.
fn segments(line: &str) -> Vec<(Range<usize>, bool)> {
    let segmenter = WordSegmenter::new_dictionary(Default::default());
    let mut start = 0;
    let ends = segmenter.segment_str(line).filter(|end| *end > 0);
    ends.map(|end| {
        let range = std::mem::replace(&mut start, end)..end;
        // The segmenter's own answer is no for a word that ends in an accent
        // written apart from its letter, as in the names of files on a Mac.
        let mut signs = line[range.clone()].chars();
        let is_word = signs.any(|sign| sign.is_alphanumeric() || sign == HOLE);
        (range, is_word)
    })
    .collect()
}

/// Where each letter ends.
pub(crate) fn letters(words: &str) -> Vec<usize> {
    let ends = GraphemeClusterSegmenter::new().segment_str(words);
    ends.filter(|end| *end > 0).collect()
}

/// Where each word starts.
pub(crate) fn word_starts(words: &str) -> Vec<usize> {
    let found = segments(words).into_iter().filter(|it| it.1);
    found.map(|it| it.0.start).collect()
}

/// Where the nearest word on, or back, ends or starts: signs and spaces on
/// the way are passed over.
fn ends_of(words: &str, at: usize, on: bool) -> usize {
    let mut found = words.split('\n').scan(0, |start, line| {
        let here = *start;
        *start += line.len() + 1;
        Some((here, line))
    });
    let bounds = |(start, line): (usize, &str)| -> Vec<Range<usize>> {
        let found = segments(line).into_iter().filter(|it| it.1);
        found
            .map(|(word, _)| start + word.start..start + word.end)
            .collect()
    };
    if on {
        let next = found
            .filter(|(start, line)| start + line.len() > at)
            .find_map(|line| bounds(line).into_iter().find(|word| word.end > at));
        return next.map_or(words.len(), |word| word.end);
    }
    let lines: Vec<_> = found
        .by_ref()
        .take_while(|(start, _)| *start < at)
        .collect();
    let before = lines.into_iter().rev();
    let last = before
        .filter_map(|line| bounds(line).into_iter().rfind(|word| word.start < at))
        .next();
    last.map_or(0, |word| word.start)
}

/// The word or run of signs around a place, as a double click takes it.
pub fn word_around(words: &str, at: usize) -> Range<usize> {
    let at = at.min(words.len());
    let start = words[..at].rfind('\n').map_or(0, |it| it + 1);
    let end = words[at..].find('\n').map_or(words.len(), |it| at + it);
    let mut last = start..start;
    for (word, _) in segments(&words[start..end]) {
        last = start + word.start..start + word.end;
        if last.end > at {
            break;
        }
    }
    last
}

/// The paragraph around a place with the break that ends it, as a triple
/// click takes it.
pub fn paragraph_around(words: &str, at: usize) -> Range<usize> {
    let at = at.min(words.len());
    let start = words[..at].rfind('\n').map_or(0, |it| it + 1);
    let end = words[at..].find('\n').map_or(words.len(), |it| at + it + 1);
    start..end
}
