//! Words a person writes, held by the core and typed into a native field.
//!
//! The native field owns what is being typed: its caret, selection and
//! undo. After each edit it sends the whole of what it holds, and takes
//! nothing back. When the core itself changes the words (a message went, a
//! refused one came back) it counts up [`Given::rev`], and the field replaces
//! what it holds with [`Given::words`]. An edit made before the field saw
//! that is made to the new words instead, so neither is lost.

use std::cell::Cell;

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Unit {
    Char(char),
    File(FileId),
}

/// A change in one place: `start..end` of what was, and what took its place.
struct Splice {
    start: usize,
    end: usize,
    now: Vec<Unit>,
}

impl Splice {
    fn between(was: &[Unit], now: &[Unit]) -> Self {
        let same = |pairs: &mut dyn Iterator<Item = (&Unit, &Unit)>| {
            pairs.take_while(|(a, b)| a == b).count()
        };
        let start = same(&mut was.iter().zip(now));
        let tail = same(&mut was[start..].iter().rev().zip(now[start..].iter().rev()));
        Self {
            start,
            end: was.len() - tail,
            now: now[start..now.len() - tail].to_vec(),
        }
    }

    fn is_nothing(&self) -> bool {
        self.start == self.end && self.now.is_empty()
    }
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
            .filter_map(|c| match c {
                FILE => files.next().map(|file| Unit::File(*file)),
                c => Some(Unit::Char(c)),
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

    /// With `words` at `at`, counted in UTF-16 units as the native fields
    /// count; at the end for none.
    fn with(&self, words: &Words, at: Option<u32>) -> Self {
        let mut units = self.units();
        let mut left = at.map_or(usize::MAX, |at| at as usize);
        let at = units
            .iter()
            .position(|unit| {
                let here = left == 0;
                left = left.saturating_sub(match unit {
                    Unit::Char(c) => c.len_utf16(),
                    Unit::File(_) => 1,
                });
                here
            })
            .unwrap_or(units.len());
        units.splice(at..at, words.units());
        Self::of(units)
    }

    /// Up to `at`, counted as [`Words::with`] counts.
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

    /// These and then `after`, on a line of its own.
    fn ahead_of(&self, after: &Words) -> Self {
        let mut units = self.units();
        if !self.is_empty() && !after.is_empty() {
            units.push(Unit::Char('\n'));
        }
        units.extend(after.units());
        Self::of(units)
    }
}

/// The edit that made `was` into `typed`, made to `now` instead. Where both
/// changed the same place, what was typed goes after what is there.
fn merged(was: &Words, typed: &Words, now: &Words) -> Words {
    let (was, typed, now) = (was.units(), typed.units(), now.units());
    let edit = Splice::between(&was, &typed);
    let moved = Splice::between(&was, &now);
    if edit.is_nothing() {
        return Words::of(now);
    }
    let past = |at: usize| at - moved.end + moved.start + moved.now.len();
    // Words put back at the start stay above what is typed there.
    let ahead = edit.end < moved.start || (edit.end == moved.start && moved.start > 0);
    let (start, end) = if ahead {
        (edit.start, edit.end)
    } else if edit.start >= moved.end {
        (past(edit.start), past(edit.end))
    } else {
        let after = moved.start + moved.now.len();
        (after, after)
    };
    let mut units = now;
    units.splice(start..end, edit.now);
    Words::of(units)
}

/// What a native field shows. It takes `words` when it comes on screen and
/// when `rev` moves, and at no other time: until then they are the ones
/// typed into it, perhaps an instant late.
#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    pub rev: u64,
    pub words: Shared<Words>,
}

/// One field's words.
#[derive(Clone, Debug)]
pub struct Field {
    words: Shared<Words>,
    rev: u64,
    /// What the native field held when it last said.
    heard: Words,
}

thread_local! {
    /// How many fields the core being stepped has made, while one is.
    static MADE: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Runs `make` for a core that has made `made` fields so far, counting the
/// fields made meanwhile. A native field keeps its own words until the
/// count it was given moves, and a feature may drop a field and make
/// another under the same name (a form left and opened again) before the
/// native side looks: each field a core makes starts its count past every
/// count an earlier one could reach, so the native field takes the new
/// field's words. The tally is the core's own, so its counts depend on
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
        Self {
            words: Shared::new(Words::default()),
            rev: made.unwrap_or(0) << 32,
            heard: Words::default(),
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

    /// The person edited it: the whole of what the native field holds now,
    /// and the last words it was given.
    pub fn typed(&mut self, words: Words, rev: u64) {
        let typed = Words::placed(&words.text, words.files.iter().copied());
        let level = rev == self.rev;
        let now = if level {
            typed.clone()
        } else {
            merged(&self.heard, &typed, &self.words)
        };
        let sound = typed == words;
        self.heard = words;
        if level && sound {
            self.words = Shared::new(now);
        } else {
            self.give(now);
        }
    }

    /// The core changes the words, and the native field with them.
    pub fn give(&mut self, words: Words) {
        if words == *self.words && self.heard == words {
            return;
        }
        self.words = Shared::new(words);
        self.rev += 1;
    }

    pub fn clear(&mut self) {
        self.give(Words::default());
    }

    /// Puts words back ahead of what is written, on lines of their own.
    pub fn put_back(&mut self, words: &Words) {
        self.give(words.ahead_of(&self.words));
    }

    /// Puts words in at a place, counted in UTF-16 units; at the end for
    /// none.
    pub fn insert(&mut self, words: &Words, at: Option<u32>) {
        self.give(self.words.with(words, at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(text: &str) -> Field {
        let mut field = Field::default();
        field.typed(Words::plain(text), 0);
        field
    }

    #[test]
    fn typing_is_never_sent_back() {
        let mut field = field("hel");
        let given = field.given();
        field.typed(Words::plain("hello"), given.rev);
        assert_eq!(field.words().text, "hello");
        assert_eq!(field.given().rev, given.rev);
    }

    #[test]
    fn a_letter_typed_as_words_come_back_is_kept_where_it_was_typed() {
        let mut field = field("and the test");
        field.put_back(&Words::plain("fix the build"));
        field.typed(Words::plain("and the tests"), 0);
        assert_eq!(field.words().text, "fix the build\nand the tests");
        assert_eq!(field.given().words.text, "fix the build\nand the tests");
        // Two letters may go before the field sees what it was given.
        field.typed(Words::plain("and the tests!"), 0);
        assert_eq!(field.words().text, "fix the build\nand the tests!");
        let rev = field.given().rev;
        field.typed(Words::plain("fix the build\nand the tests"), rev);
        assert_eq!(field.words().text, "fix the build\nand the tests");
    }

    #[test]
    fn a_letter_typed_as_the_message_goes_starts_the_next_one() {
        let mut field = field("fix the build");
        field.clear();
        field.typed(Words::plain("fix the build!"), 0);
        assert_eq!(field.words().text, "!");
    }

    #[test]
    fn a_file_stands_where_the_caret_was() {
        let mut field = field("see 😀 there");
        field.insert(&Words::placed("", [FileId(3)]), Some(6));
        assert_eq!(field.words().text, format!("see 😀{FILE} there"));
        assert_eq!(field.words().files, [FileId(3)]);
        field.put_back(&Words::placed(&format!("a{FILE}b"), [FileId(1)]));
        assert_eq!(field.words().files, [FileId(1), FileId(3)]);
        assert_eq!(
            field.words().without(|file| file == FileId(1)).text,
            format!("ab\nsee 😀{FILE} there")
        );
    }

    #[test]
    fn a_stray_file_mark_pasted_from_elsewhere_is_taken_out() {
        let mut field = field("");
        field.typed(
            Words {
                text: format!("a{FILE}b"),
                files: vec![],
            },
            0,
        );
        assert_eq!(field.words().text, "ab");
        assert_eq!(field.given().words.text, "ab");
    }
}
