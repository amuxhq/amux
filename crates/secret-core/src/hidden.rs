use std::sync::Arc;

use zeroize::Zeroizing;

/// What a key is replaced by wherever it comes back.
const MASK: &str = "••••";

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
        let keys = || self.0.iter().map(|key| key.text().as_bytes());
        // All of it before any is replaced, as one key may be part of another
        // or begin inside it.
        let mut hidden = vec![false; text.len()];
        for key in keys() {
            for (at, there) in text.windows(key.len()).enumerate() {
                if there == key {
                    hidden[at..at + key.len()].fill(true);
                }
            }
        }
        let longest = keys().map(<[u8]>::len).max().unwrap_or(0);
        let end = match cut {
            true => text.len().saturating_sub(longest.saturating_sub(1)),
            false => text.len(),
        };
        let mut shown = Vec::with_capacity(end);
        for at in 0..end {
            if !hidden[at] {
                shown.push(text[at]);
            } else if at == 0 || !hidden[at - 1] {
                shown.extend_from_slice(MASK.as_bytes());
            }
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
    }
}
