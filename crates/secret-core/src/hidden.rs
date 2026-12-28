use std::sync::Arc;

use zeroize::Zeroizing;

/// What a key is replaced by wherever it comes back.
const MASK: &str = "••••";

/// The most bytes one byte of a key takes where it is written another way.
const LONGEST_FORM: usize = 6;

/// How many bytes at the start of `text` say `letter`, for each way they may:
/// as it is, and as JSON, an address or a form writes it, which whoever says a
/// key back may do to any part of it.
fn forms(text: &[u8], letter: char) -> impl Iterator<Item = usize> {
    let mut utf8 = [0; 4];
    let utf8 = letter.encode_utf8(&mut utf8).as_bytes();
    let hex = |digits: Option<&[u8]>| {
        let digits = digits.and_then(|digits| std::str::from_utf8(digits).ok())?;
        u32::from_str_radix(digits, 16).ok()
    };
    let short = match letter {
        '/' | '"' | '\\' => Some(letter as u8),
        '\n' => Some(b'n'),
        '\r' => Some(b'r'),
        '\t' => Some(b't'),
        '\u{8}' => Some(b'b'),
        '\u{c}' => Some(b'f'),
        _ => None,
    };
    let itself = text.starts_with(utf8);
    let as_plus = letter == ' ' && text.first() == Some(&b'+');
    let escaped = short.is_some_and(|short| text.starts_with(&[b'\\', short]));
    let in_address = (0..utf8.len()).all(|at| {
        text.get(at * 3) == Some(&b'%')
            && hex(text.get(at * 3 + 1..at * 3 + 3)) == Some(utf8[at].into())
    });
    let mut units = [0; 2];
    let units = letter.encode_utf16(&mut units);
    let as_numbers = (0..units.len()).all(|at| {
        let text = text.get(at * 6..at * 6 + 6).unwrap_or_default();
        text.starts_with(b"\\u") && hex(text.get(2..)) == Some(units[at].into())
    });
    let all = [
        (itself, utf8.len()),
        (as_plus, 1),
        (escaped, 2),
        (in_address, utf8.len() * 3),
        (as_numbers, units.len() * 6),
    ];
    all.into_iter().filter_map(|(is, len)| is.then_some(len))
}

/// How much of the start of `text` is `key`, written in any of those ways.
fn starts_with(text: &[u8], key: &str) -> Option<usize> {
    let mut ends = vec![0];
    for letter in key.chars() {
        let next = ends.iter().flat_map(|end| {
            let rest = &text[*end..];
            forms(rest, letter).map(move |len| end + len)
        });
        ends = next.collect();
        ends.sort_unstable();
        ends.dedup();
        if ends.is_empty() {
            return None;
        }
    }
    ends.last().copied()
}

/// Whether `text`, which was cut off, may be the start of `key`.
fn begins(text: &[u8], key: &str) -> bool {
    let mut ends = vec![0];
    for letter in key.chars() {
        let mut next = Vec::new();
        for end in ends {
            let rest = &text[end..];
            if rest.is_empty() || begins_a_form(rest, letter) {
                return true;
            }
            next.extend(forms(rest, letter).map(|len| end + len));
        }
        next.sort_unstable();
        next.dedup();
        ends = next;
    }
    false
}

/// Whether more could make `text` one of the [`forms`] of `letter`. Looks at
/// no digits, so it may say so of what turns out to be another's.
fn begins_a_form(text: &[u8], letter: char) -> bool {
    let mut utf8 = [0; 4];
    let utf8 = letter.encode_utf8(&mut utf8).as_bytes();
    (text.len() < utf8.len() && utf8.starts_with(text))
        || text == b"\\"
        || (text.starts_with(b"\\u") && text.len() < letter.len_utf16() * 6)
        || (text[0] == b'%' && text.len() < utf8.len() * 3)
}

/// A key as its person gave it: wiped with its last copy, and never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(Arc<Zeroizing<String>>);

impl Key {
    /// None where `bytes` is empty or no text. A line break at the end was
    /// pasted along with it.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(bytes)
            .ok()?
            .trim_end_matches(['\r', '\n']);
        (!text.is_empty()).then(|| Self::from(Zeroizing::new(text.to_owned())))
    }

    pub fn text(&self) -> &str {
        &self.0
    }
}

impl From<Zeroizing<String>> for Key {
    fn from(text: Zeroizing<String>) -> Self {
        Self(Arc::new(text))
    }
}

/// What amux filled in for one call, and hides wherever it comes back.
#[derive(Clone)]
pub struct Hidden(Vec<Key>);

impl Hidden {
    pub fn new(keys: Vec<Key>) -> Self {
        Self(keys)
    }

    /// `text` with none of it left. `cut` says that more followed: a key may
    /// have begun there, so as much as could be one is left out at the end.
    pub fn hide(&self, text: &[u8], cut: bool) -> Vec<u8> {
        let mut hiding = Hiding::new(self.clone());
        let mut shown = hiding.next(text);
        shown.extend(hiding.end(cut));
        shown
    }

    /// The most bytes one of them takes, however it is written.
    fn longest(&self) -> usize {
        let keys = self.0.iter().map(|key| key.text().len());
        keys.max().unwrap_or(0) * LONGEST_FORM
    }
}

/// Hides it in text that comes in pieces, which a key may be cut by.
pub struct Hiding {
    keys: Hidden,
    longest: usize,
    /// What came and isn't shown yet, and which of it is hidden.
    text: Vec<u8>,
    hidden: Vec<bool>,
    /// The last that was shown is a mask.
    masked: bool,
}

impl Hiding {
    pub fn new(keys: Hidden) -> Self {
        Self {
            longest: keys.longest(),
            keys,
            text: Vec::new(),
            hidden: Vec::new(),
            masked: false,
        }
    }

    /// Takes the next piece, and says what can be shown by now: all but what
    /// may still turn out to be the beginning of a key.
    pub fn next(&mut self, piece: &[u8]) -> Vec<u8> {
        self.text.extend_from_slice(piece);
        // What is held back is looked at again each time, so not for every
        // few bytes of a long key.
        if self.text.len() < self.longest * 2 {
            return Vec::new();
        }
        self.look();
        self.show(self.text.len() - self.longest.saturating_sub(1))
    }

    /// The rest of it, less what could be the beginning of a key where the
    /// text was `cut` off.
    pub fn end(mut self, cut: bool) -> Vec<u8> {
        self.look();
        let mut end = self.text.len();
        if cut {
            let from = end.saturating_sub(self.longest.saturating_sub(1));
            let begins = |at: &usize| {
                let mut keys = self.keys.0.iter();
                keys.any(|key| begins(&self.text[*at..], key.text()))
            };
            end = (from..end).find(begins).unwrap_or(end);
        }
        self.show(end)
    }

    /// Finds the keys in what is held. All of them before any is replaced, as
    /// one may be part of another or begin inside it.
    fn look(&mut self) {
        self.hidden.resize(self.text.len(), false);
        for key in self.keys.0.iter().map(Key::text) {
            let first = key.as_bytes()[0];
            for at in 0..self.text.len() {
                // Most of any text is ruled out by one look.
                if ![first, b'\\', b'%', b'+'].contains(&self.text[at]) {
                    continue;
                }
                if let Some(len) = starts_with(&self.text[at..], key) {
                    self.hidden[at..at + len].fill(true);
                }
            }
        }
    }

    fn show(&mut self, end: usize) -> Vec<u8> {
        let mut shown = Vec::with_capacity(end);
        for (byte, hidden) in self.text.drain(..end).zip(self.hidden.drain(..end)) {
            if !hidden {
                shown.push(byte);
            } else if !self.masked {
                shown.extend_from_slice(MASK.as_bytes());
            }
            self.masked = hidden;
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn hidden(keys: &[&str]) -> Hidden {
        Hidden::new(
            keys.iter()
                .map(|key| Key::new(key.as_bytes()).unwrap())
                .collect(),
        )
    }

    #[test]
    fn a_key_is_hidden_wherever_it_is() {
        let hidden = hidden(&["abcabc", "bcx", "abc"]);
        let hide = |text: &str| String::from_utf8(hidden.hide(text.as_bytes(), false)).unwrap();
        assert_eq!(hide("key=abcabc!"), "key=••••!");
        assert_eq!(
            hide("abcabcx"),
            "••••",
            "keys that overlap leave nothing of either"
        );
        assert_eq!(hide("abcabcabc, abc"), "••••, ••••");
        assert_eq!(hide("ab c"), "ab c");
    }

    /// A website may say it back inside JSON or an address, where encoders
    /// differ in what they leave as it is.
    #[test]
    fn a_key_is_hidden_however_it_is_written() {
        let hidden = hidden(&[r#"a/b+c="\\d"#]);
        for written in [
            r#"a/b+c="\\d"#,
            r#"a\/b+c=\"\\\\d"#,
            r#"a/b\u002bc\u003D\"\\\\d"#,
            "a%2Fb%2bc%3D%22%5C%5Cd",
            "a/b%2Bc=%22%5c%5cd",
        ] {
            let text = format!("<{written}>");
            let shown = hidden.hide(text.as_bytes(), false);
            assert_eq!(String::from_utf8(shown).unwrap(), "<••••>", "{written}");
        }
        let other = r#"a%2Eb%"#;
        assert_eq!(hidden.hide(other.as_bytes(), false), other.as_bytes());
    }

    /// Outside ASCII, encoders escape characters and not bytes, and a form
    /// writes a space as a plus.
    #[test]
    fn a_key_is_hidden_with_any_of_its_characters_escaped() {
        let hidden = hidden(&["pässword 1\t\u{1f511}\n2"]);
        for written in [
            "pässword 1\t\u{1f511}\n2",
            r"p\u00e4ssword 1\t\ud83d\udd11\n2",
            r"p\u00E4ssword\u00201\u0009\uD83D\uDD11\u000a2",
            "p%C3%A4ssword+1%09%F0%9F%94%91%0A2",
            "p%c3%a4ssword%201%09\u{1f511}%0a2",
        ] {
            let text = format!("<{written}>");
            let shown = hidden.hide(text.as_bytes(), false);
            assert_eq!(String::from_utf8(shown).unwrap(), "<••••>", "{written}");
        }
        for other in [r"p\u00e5ssword 1", r"p\ud83dssword 1", "p%C3ssword 1"] {
            assert_eq!(hidden.hide(other.as_bytes(), false), other.as_bytes());
        }
    }

    /// Only what could be the start of a key is left out where text ends early.
    #[test]
    fn text_that_was_cut_off_is_shown_but_for_the_start_of_a_key() {
        let hidden = hidden(&["key/ä1"]);
        for (text, shown) in [
            ("started\n", "started\n"),
            ("with key/ä1", "with ••••"),
            ("with key/", "with "),
            ("with key%", "with "),
            ("with key\\u00", "with "),
            ("with key%2F%C3%", "with "),
            ("a kez", "a kez"),
        ] {
            let part = hidden.hide(text.as_bytes(), true);
            assert_eq!(String::from_utf8(part).unwrap(), shown, "{text}");
        }
        let within = &"with key/ä".as_bytes()[..10];
        assert_eq!(hidden.hide(within, true), b"with ");
    }

    #[test]
    fn a_line_break_pasted_with_a_key_is_no_part_of_it() {
        assert_eq!(Key::new(b"abc\r\n").unwrap().text(), "abc");
        assert!(Key::new(b"\n").is_none());
        assert!(Key::new(&[0xff]).is_none());
    }

    proptest! {
        /// However text is cut off, no key and no beginning of one that was
        /// cut is left in it.
        #[test]
        fn nothing_of_a_key_is_left(
            keys in proptest::collection::vec("[ab]{2,5}", 1..4),
            text in "[ab-]{0,40}",
            cut in 0..40_usize,
        ) {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            let hidden = hidden(&keys);
            let whole = String::from_utf8(hidden.hide(text.as_bytes(), false)).unwrap();
            for key in &keys {
                prop_assert!(!whole.contains(key));
            }
            let cut = cut.min(text.len());
            let part = String::from_utf8(hidden.hide(&text.as_bytes()[..cut], true)).unwrap();
            // What is shown of a part is shown of the whole too, so nothing
            // that the whole hides.
            let shown = part.trim_end_matches('•');
            prop_assert!(whole.starts_with(shown), "{part} of {whole}");
        }

        /// However it is cut into pieces.
        #[test]
        fn text_in_pieces_shows_what_the_whole_does(
            keys in proptest::collection::vec("[ab]{1,3}", 0..3),
            pieces in proptest::collection::vec("[ab-]{0,60}", 0..8),
            cut in proptest::bool::ANY,
        ) {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            let hidden = hidden(&keys);
            let whole = hidden.hide(pieces.concat().as_bytes(), cut);
            let mut hiding = Hiding::new(hidden);
            let mut shown = Vec::new();
            for piece in &pieces {
                shown.extend(hiding.next(piece.as_bytes()));
            }
            shown.extend(hiding.end(cut));
            prop_assert_eq!(shown, whole);
        }
    }
}
