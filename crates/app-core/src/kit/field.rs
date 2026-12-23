//! Words a person writes, held by the core and typed into a client's field.
//!
//! The client's field owns what is being typed: its caret, selection and
//! undo. Each change to it goes to the core as an [`Edit`]: this range of the
//! words I hold became these. When the core itself changes the words (a
//! message went, a refused one came back) it counts up [`Given::rev`], and
//! the field replaces what it holds with [`Given::words`] when it is ready
//! to, which an input method may put off for as long as it composes.
//!
//! Until then the field edits words the core no longer has. The core keeps
//! what the client holds beside what it holds itself, letter by letter, so an
//! edit is made to exactly the letters it was made to on screen, wherever
//! they are by now. Where both changed the same place, what was typed goes
//! after what the core put there; a letter both took out is gone once.
//!
//! Places in words are counted in UTF-16 units, as the text systems of the
//! Mac, iPhone and Android count them, a file as one.

use std::cell::Cell;
use std::ops::Range;

use super::screen::Shared;

/// Stands in the words where a file does, one for each.
pub const FILE: char = '\u{FFFC}';

/// A file among the words of one field, told from its others. A file taken
/// out keeps its id, so undo puts the same one back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(pub u32);

/// Words with files among them.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct Words {
    /// [`FILE`] marks each file's place.
    pub text: String,
    /// One for each [`FILE`] in the text, in order.
    pub files: Vec<FileId>,
}

/// A change a client made to the words it holds: `start..end` of them, in
/// UTF-16 units, became `words`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Edit {
    /// The [`Given::rev`] the client last took. Edits it made since are
    /// counted in the places, whether or not the core has answered them.
    pub rev: u64,
    pub start: u32,
    pub end: u32,
    pub words: Words,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    /// [`FILE`] where a client's words have a mark that stands for no file.
    Char(char),
    File(FileId),
}

impl Unit {
    fn len(self) -> u32 {
        match self {
            Self::Char(c) => c.len_utf16() as u32,
            Self::File(_) => 1,
        }
    }
}

/// The one place `was` and `now` differ, as narrow as it can be: the range
/// of `was`, and what took its place.
fn difference(was: &[Unit], now: &[Unit]) -> (Range<usize>, Vec<Unit>) {
    let start = was.iter().zip(now).take_while(|(a, b)| a == b).count();
    let tail = was[start..]
        .iter()
        .rev()
        .zip(now[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (
        start..was.len() - tail,
        now[start..now.len() - tail].to_vec(),
    )
}

impl Words {
    pub fn plain(text: impl Into<String>) -> Self {
        let text: String = text.into();
        Self {
            text: text.replace(FILE, ""),
            files: Vec::new(),
        }
    }

    /// Words as they are written somewhere else, each [`FILE`] the next of
    /// `files`; one over is left out, and a file with no place goes last.
    pub fn placed(text: &str, files: impl IntoIterator<Item = FileId>) -> Self {
        let mut files = files.into_iter();
        let mut units: Vec<Unit> = Vec::new();
        for c in text.chars() {
            match c {
                FILE => units.extend(files.next().map(Unit::File)),
                c => units.push(Unit::Char(c)),
            }
        }
        units.extend(files.map(Unit::File));
        Self::of(units)
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Nothing but spaces, and no file.
    pub fn is_blank(&self) -> bool {
        self.files.is_empty() && self.text.trim().is_empty()
    }

    fn units(&self) -> Vec<Unit> {
        let mut files = self.files.iter();
        self.text
            .chars()
            .map(|c| match c {
                FILE => files
                    .next()
                    .map_or(Unit::Char(FILE), |file| Unit::File(*file)),
                c => Unit::Char(c),
            })
            .collect()
    }

    fn of(units: impl IntoIterator<Item = Unit>) -> Self {
        let mut words = Self::default();
        for unit in units {
            match unit {
                Unit::Char(c) => words.text.push(c),
                Unit::File(file) => {
                    words.text.push(FILE);
                    words.files.push(file);
                }
            }
        }
        words
    }

    /// Without the spaces and empty lines around it.
    pub fn trimmed(&self) -> Self {
        Self {
            text: self.text.trim().to_owned(),
            files: self.files.clone(),
        }
    }

    /// Without the files `drop` picks.
    pub fn without(&self, drop: impl Fn(FileId) -> bool) -> Self {
        Self::of(self.units().into_iter().filter(|unit| match unit {
            Unit::File(file) => !drop(*file),
            Unit::Char(_) => true,
        }))
    }

    /// With other words where a file was.
    pub fn with(&self, file: FileId, instead: &Words) -> Self {
        let mut units = Vec::new();
        for unit in self.units() {
            match unit == Unit::File(file) {
                true => units.extend(instead.units()),
                false => units.push(unit),
            }
        }
        Self::of(units)
    }

    /// Up to `at`, at the end for none.
    pub fn before(&self, at: Option<u32>) -> String {
        let mut left = at.map_or(usize::MAX, |at| at as usize);
        self.text
            .chars()
            .take_while(|c| {
                let here = left > 0;
                left = left.saturating_sub(c.len_utf16());
                here
            })
            .collect()
    }
}

/// What a client's field shows. It takes `words` when it comes on screen and
/// when `rev` moves, and at no other time: until then they are the ones
/// typed into it, perhaps an instant late.
#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    pub rev: u64,
    pub words: Shared<Words>,
}

impl Given {
    /// Which of the core's fields it is, for a client that tells its own
    /// apart by it: a form left and opened again has another.
    pub fn field(&self) -> u64 {
        self.rev >> 32
    }

    /// The edit that made these words, as a client holds them, into `now`.
    pub fn edit(&self, now: &Words) -> Edit {
        let was = self.words.units();
        let (range, words) = difference(&was, &now.units());
        let place = |at: usize| was[..at].iter().map(|unit| unit.len()).sum();
        Edit {
            rev: self.rev,
            start: place(range.start),
            end: place(range.end),
            words: Words::of(words),
        }
    }
}

/// One letter or file the core has, or the client may still have.
#[derive(Clone, Copy, Debug)]
struct Placed {
    unit: Unit,
    /// The client had it when it last edited.
    held: bool,
    /// The words have it from this count on,
    since: u64,
    /// and no more from this one.
    until: u64,
}

const STAYS: u64 = u64::MAX;

impl Placed {
    fn stays(&self) -> bool {
        self.until == STAYS
    }
}

/// One field's words.
#[derive(Clone, Debug)]
pub struct Field {
    /// The units that stay.
    words: Shared<Words>,
    rev: u64,
    /// The count of the words the client last edited.
    heard: u64,
    /// Every unit of the words at `rev` and of those at each count since
    /// `heard`, in one order.
    units: Vec<Placed>,
}

thread_local! {
    /// How many fields the core being stepped has made, while one is.
    static MADE: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Runs `make` for a core that has made `made` fields so far, counting the
/// fields made meanwhile. A client's field keeps its own words until the
/// count it was given moves, and a feature may drop a field and make
/// another under the same name (a form left and opened again) before the
/// client looks: each field a core makes starts its count past every
/// count an earlier one could reach, so the client's field takes the new
/// one's words. The tally is the core's own, so its counts depend on
/// nothing but what it was told.
pub fn making<R>(made: &mut u64, make: impl FnOnce() -> R) -> R {
    let outer = MADE.replace(Some(*made));
    let out = make();
    *made = MADE.replace(outer).expect("set while making");
    out
}

impl Default for Field {
    fn default() -> Self {
        let made = MADE.get();
        if let Some(made) = made {
            MADE.set(Some(made + 1));
        }
        let rev = made.unwrap_or(0) << 32;
        Self {
            words: Shared::new(Words::default()),
            rev,
            heard: rev,
            units: Vec::new(),
        }
    }
}

impl Field {
    pub fn words(&self) -> &Words {
        &self.words
    }

    pub fn given(&self) -> Given {
        Given {
            rev: self.rev,
            words: self.words.clone(),
        }
    }

    /// The person edited it.
    pub fn edit(&mut self, edit: Edit) {
        // Made to words of another field, one that had this one's name
        // before it: its letters went with that field.
        if edit.rev < self.heard || edit.rev > self.rev {
            return;
        }
        if edit.rev > self.heard {
            self.heard = edit.rev;
            for placed in &mut self.units {
                placed.held = placed.since <= edit.rev && edit.rev < placed.until;
            }
        }
        // A client that is behind has to take what becomes of this edit too.
        if edit.rev < self.rev {
            self.rev += 1;
        }
        let start = self.held(edit.start);
        let end = self.held(edit.end).max(start);
        for placed in &mut self.units[start..end] {
            if placed.held {
                placed.held = false;
                placed.until = placed.until.min(self.rev);
            }
        }
        let typed = edit.words.units();
        let stray = typed.contains(&Unit::Char(FILE));
        self.put(end, typed, true);
        if stray {
            self.rev += 1;
            for placed in &mut self.units {
                if placed.stays() && placed.unit == Unit::Char(FILE) {
                    placed.until = self.rev;
                }
            }
        }
        self.settle();
    }

    /// The core changes the words, and the client's field with them.
    pub fn give(&mut self, words: Words) {
        let was: Vec<Unit> = self.staying().collect();
        let (range, now) = difference(&was, &words.units());
        self.change(range, now);
    }

    pub fn clear(&mut self) {
        self.give(Words::default());
    }

    /// Puts words back ahead of what is written, on lines of their own.
    pub fn put_back(&mut self, words: &Words) {
        let mut units = words.units();
        if !units.is_empty() && !self.words.is_empty() {
            units.push(Unit::Char('\n'));
        }
        self.change(0..0, units);
    }

    /// Puts words in at a place, at the end for none.
    pub fn insert(&mut self, words: &Words, at: Option<u32>) {
        self.replace(words, at, 0);
    }

    /// The same, in place of so many units from there on, which it answers.
    pub fn replace(&mut self, words: &Words, at: Option<u32>, over: u32) -> Words {
        let count = |mut left: u32| {
            let before = self.staying().take_while(|unit| {
                let here = left > 0;
                left = left.saturating_sub(unit.len());
                here
            });
            before.count()
        };
        let start = at.unwrap_or(u32::MAX);
        let range = count(start)..count(start.saturating_add(over));
        let taken = Words::of(self.staying().skip(range.start).take(range.len()));
        self.change(range, words.units());
        taken
    }

    fn staying(&self) -> impl Iterator<Item = Unit> {
        let stay = self.units.iter().filter(|placed| placed.stays());
        stay.map(|placed| placed.unit)
    }

    /// Where the unit at `place` of the client's words is.
    fn held(&self, place: u32) -> usize {
        let mut left = place;
        self.units
            .iter()
            .position(|placed| {
                let here = placed.held && left == 0;
                if placed.held {
                    left = left.saturating_sub(placed.unit.len());
                }
                here
            })
            .unwrap_or(self.units.len())
    }

    /// The core makes `range` of its own words into `now`. That goes ahead
    /// of what it takes out, and so of what is typed in its place.
    fn change(&mut self, range: Range<usize>, now: Vec<Unit>) {
        if range.is_empty() && now.is_empty() {
            return;
        }
        self.rev += 1;
        let rev = self.rev;
        let after = |count: usize| {
            let mut stay = self.units.iter().enumerate().filter(|(_, at)| at.stays());
            count
                .checked_sub(1)
                .and_then(|last| stay.nth(last))
                .map_or(0, |(at, _)| at + 1)
        };
        let (start, end) = (after(range.start), after(range.end));
        for placed in &mut self.units[start..end] {
            placed.until = placed.until.min(rev);
        }
        self.put(start, now, false);
        self.settle();
    }

    fn put(&mut self, at: usize, units: Vec<Unit>, held: bool) {
        let since = self.rev;
        let placed = units.into_iter().map(|unit| Placed {
            unit,
            held,
            since,
            until: STAYS,
        });
        self.units.splice(at..at, placed);
    }

    /// Lets go of what nobody has any more.
    fn settle(&mut self) {
        let heard = self.heard;
        self.units
            .retain(|placed| placed.held || placed.until > heard);
        self.words = Shared::new(Words::of(self.staying()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client's field: what it holds, and the count it took it under.
    struct Client(Given);

    impl Client {
        fn of(field: &Field) -> Self {
            Self(field.given())
        }

        /// What the field sends as its text becomes `now`.
        fn typed(&mut self, now: impl Into<String>) -> Edit {
            let now = Words::placed(&now.into(), self.0.words.files.iter().copied());
            let edit = self.0.edit(&now);
            self.0.words = Shared::new(now);
            edit
        }
    }

    fn draft(text: &str) -> (Field, Client) {
        let mut field = Field::default();
        field.give(Words::plain(text));
        let client = Client::of(&field);
        (field, client)
    }

    #[test]
    fn typing_is_never_sent_back() {
        let (mut field, mut client) = draft("hel");
        field.edit(client.typed("hello"));
        field.edit(client.typed("jello"));
        assert_eq!(field.given(), client.0);
    }

    #[test]
    fn words_put_back_above_a_restored_draft_do_not_repeat_it() {
        let (mut field, mut client) = draft("draft");
        field.put_back(&Words::plain("old"));
        field.edit(client.typed("draft!"));
        assert_eq!(field.words().text, "old\ndraft!");
        assert!(field.given().rev > client.0.rev, "the client is told");
    }

    #[test]
    fn edits_sent_before_either_is_answered_are_each_made_where_they_were_typed() {
        let (mut field, mut client) = draft("fix the test");
        let first = client.typed("fix all the test");
        let second = client.typed("fix all the tests");
        let third = client.typed("all the tests");
        field.put_back(&Words::plain("old"));
        field.edit(first);
        field.insert(&Words::plain(", please"), None);
        field.edit(second);
        field.edit(third);
        assert_eq!(field.words().text, "old\nall the test, pleases");

        let mut client = Client::of(&field);
        field.edit(client.typed("old\nall the tests, please"));
        assert_eq!(field.given(), client.0);
    }

    /// The core changed the words twice, the client took the first change
    /// after an edit of its own was sent, and edits that.
    #[test]
    fn a_client_a_change_behind_edits_the_words_it_was_given() {
        let (mut field, mut client) = draft("b");
        let late = client.typed("bc");
        field.put_back(&Words::plain("a"));
        let mut client = Client::of(&field);
        field.edit(late);
        field.put_back(&Words::plain("0"));
        field.edit(client.typed("a\n-b"));
        assert_eq!(field.words().text, "0\na\n-bc");
        field.edit(client.typed("\n-b"));
        assert_eq!(field.words().text, "0\n\n-bc");
    }

    /// Every letter is written once, by either side, and edits arrive late.
    /// Whatever the order, the words are the letters neither took out.
    #[test]
    fn late_edits_and_the_cores_own_lose_and_double_nothing() {
        for seed in 0..300u64 {
            let mut state = seed + 1;
            let mut roll = |below: usize| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                (state >> 33) as usize % below
            };
            let mut letters = ('\u{4e00}'..).filter(|c| *c != FILE);
            let (mut field, mut client) = draft("");
            let mut late = std::collections::VecDeque::new();
            let mut left = std::collections::BTreeSet::new();
            for _ in 0..40 {
                let mine = roll(5);
                let was: Vec<char> = match mine {
                    0 | 1 => client.0.words.text.chars().collect(),
                    _ => field.words().text.chars().collect(),
                };
                let start = roll(was.len() + 1);
                let end = (start + roll(3)).min(was.len());
                let new: Vec<char> = letters.by_ref().take(roll(3)).collect();
                let mut now = was.clone();
                now.splice(start..end, new.iter().copied());
                let now: String = now.into_iter().collect();
                match mine {
                    0 | 1 => late.push_back(client.typed(now)),
                    2 => field.give(Words::plain(now)),
                    3 => {
                        late.pop_front().into_iter().for_each(|it| field.edit(it));
                        continue;
                    }
                    _ => {
                        if field.given().rev != client.0.rev {
                            client = Client::of(&field);
                        }
                        continue;
                    }
                }
                was[start..end].iter().for_each(|c| {
                    left.remove(c);
                });
                left.extend(new);
            }
            late.into_iter().for_each(|it| field.edit(it));
            let mut words: Vec<char> = field.words().text.chars().collect();
            words.sort_unstable();
            assert!(words.iter().eq(&left), "seed {seed}: {words:?} {left:?}");
        }
    }

    #[test]
    fn a_letter_typed_as_the_message_goes_starts_the_next_one() {
        let (mut field, mut client) = draft("fix the build");
        field.clear();
        field.edit(client.typed("fix the build!"));
        assert_eq!(field.words().text, "!");
        field.put_back(&Words::plain("fix the build"));
        field.edit(client.typed("fix the build!!"));
        assert_eq!(field.words().text, "fix the build\n!!");
    }

    #[test]
    fn where_both_changed_the_same_words_nothing_written_is_lost_or_doubled() {
        // The person writes over a word the core has written over.
        let (mut field, mut client) = draft("ask @re now");
        field.give(Words::plain("ask @reviewer now"));
        field.edit(client.typed("ask him now"));
        assert_eq!(field.words().text, "ask viewerhim now");
        // The person takes out words with a file the core put among them.
        let (mut field, mut client) = draft("see this one");
        field.insert(&Words::placed("", [FileId(1)]), Some(8));
        field.edit(client.typed("see one"));
        assert_eq!(field.words().text, format!("see {FILE}one"));
        // Both take out the same words.
        let (mut field, mut client) = draft("one two three");
        field.give(Words::plain("one three"));
        field.edit(client.typed("one"));
        assert_eq!(field.words().text, "one");
        // Words put back stay above what is typed at the start.
        let (mut field, mut client) = draft("end");
        field.put_back(&Words::plain("old"));
        field.edit(client.typed("the end"));
        assert_eq!(field.words().text, "old\nthe end");
    }

    #[test]
    fn a_file_stands_where_the_caret_was() {
        let (mut field, mut client) = draft("see 😀 there");
        field.insert(&Words::placed("", [FileId(3)]), Some(6));
        assert_eq!(field.words().text, format!("see 😀{FILE} there"));
        // Typed at the caret before the file is seen, it goes after it.
        field.edit(client.typed("see 😀! there"));
        assert_eq!(field.words().text, format!("see 😀{FILE}! there"));
        field.put_back(&Words::placed(&format!("a{FILE}b"), [FileId(1)]));
        assert_eq!(field.words().files, [FileId(1), FileId(3)]);
        assert_eq!(
            field.words().without(|file| file == FileId(1)).text,
            format!("ab\nsee 😀{FILE}! there")
        );
    }

    #[test]
    fn an_edit_takes_out_the_file_it_covers_and_undo_puts_the_same_one_back() {
        let mut field = Field::default();
        let both = format!("{FILE}a😀{FILE}");
        field.give(Words::placed(&both, [FileId(1), FileId(2)]));
        let mut client = Client::of(&field);
        let edit = Edit {
            rev: client.0.rev,
            start: 0,
            end: 1,
            words: Words::default(),
        };
        client.0.words = Shared::new(client.0.words.without(|file| file == FileId(1)));
        field.put_back(&Words::placed("", [FileId(7)]));
        field.edit(edit);
        assert_eq!(field.words().files, [FileId(7), FileId(2)]);
        let undone = Words::placed(&both, [FileId(1), FileId(2)]);
        field.edit(client.0.edit(&undone));
        assert_eq!(field.words().text, format!("{FILE}\n{both}"));
        assert_eq!(field.words().files, [FileId(7), FileId(1), FileId(2)]);
    }

    #[test]
    fn a_stray_file_mark_pasted_from_elsewhere_is_taken_out() {
        let (mut field, client) = draft("");
        let now = Words {
            text: format!("a{FILE}b"),
            files: vec![],
        };
        field.edit(client.0.edit(&now));
        assert_eq!(field.words().text, "ab");
        assert!(field.given().rev > client.0.rev, "the client is told");
        // It still holds the mark as it goes on typing.
        let held = Given {
            words: Shared::new(now),
            ..client.0
        };
        field.edit(held.edit(&Words {
            text: format!("a{FILE}bc"),
            files: vec![],
        }));
        assert_eq!(field.words().text, "abc");
    }

    #[test]
    fn an_edit_to_a_field_that_had_this_ones_name_is_not_made_to_it() {
        let mut made = 1;
        let (mut old, mut client) = making(&mut made, || draft("the form left"));
        old.edit(client.typed("the form left,"));
        let mut new = making(&mut made, Field::default);
        new.edit(client.typed("the form left, late"));
        assert_eq!(new.words().text, "");
    }
}
