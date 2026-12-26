//! The list of names and values one person's devices share.
//!
//! The newest change to a name wins, a deletion is a change like any other
//! and is kept, and there is no other merging. What a name or a value means
//! is the caller's business. [`List`] is that rule over a list in memory;
//! [`ListFile`] keeps one on disk.
//!
//! Values are secrets, so nothing here prints one: an [`Entry`] shows its
//! length alone.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

mod file;

pub use file::{ListFile, OpenError, WriteError};

/// The most one value may hold.
pub const MAX_VALUE: usize = 64 << 10;

/// When a change was made, and by which device. The device settles which of
/// two changes made in the same millisecond is the newer, the same way on
/// every device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    pub at_ms: i64,
    pub host: [u8; 16],
}

/// A name's newest change: its value, or none once it was deleted.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Entry {
    pub stamp: Stamp,
    pub value: Option<Vec<u8>>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("stamp", &self.stamp)
            .field("bytes", &self.value.as_ref().map(Vec::len))
            .finish()
    }
}

/// A value over [`MAX_VALUE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{bytes} bytes is more than the {MAX_VALUE} a shared value may hold")]
pub struct TooLarge {
    pub bytes: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct List {
    entries: BTreeMap<String, Entry>,
}

impl List {
    /// The value `name` has now.
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.entries.get(name)?.value.as_deref()
    }

    /// The newest change to `name`, its deletion included.
    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.get(name)
    }

    /// Every name ever set, with its newest change.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &Entry)> {
        self.entries
            .iter()
            .map(|(name, entry)| (name.as_str(), entry))
    }

    /// The values under `prefix`, each by the rest of its name.
    pub fn under<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a str, Stamp, &'a [u8])> {
        self.entries
            .range(prefix.to_owned()..)
            .map_while(move |(name, entry)| Some((name.strip_prefix(prefix)?, entry)))
            .filter_map(|(rest, entry)| Some((rest, entry.stamp, entry.value.as_deref()?)))
    }

    /// The change that makes `name` hold `value`, or deletes it with none;
    /// none when that is how it is already. It is newer than what this list
    /// holds even where the clock is behind the one that wrote that.
    pub fn change(
        &self,
        name: &str,
        value: Option<Vec<u8>>,
        now_ms: i64,
        by: [u8; 16],
    ) -> Result<Option<Entry>, TooLarge> {
        if let Some(value) = &value
            && value.len() > MAX_VALUE
        {
            return Err(TooLarge { bytes: value.len() });
        }
        let held = self.entries.get(name);
        if held.and_then(|held| held.value.as_ref()) == value.as_ref() {
            return Ok(None);
        }
        let at_ms = held.map_or(now_ms, |held| {
            now_ms.max(held.stamp.at_ms.saturating_add(1))
        });
        Ok(Some(Entry {
            stamp: Stamp { at_ms, host: by },
            value,
        }))
    }

    /// Whether `stamp` is newer than what this list holds of `name`.
    pub fn is_news(&self, name: &str, stamp: Stamp) -> bool {
        self.entries.get(name).is_none_or(|held| held.stamp < stamp)
    }

    /// Takes a change, made here or on another device, unless this list
    /// holds one as new; whether it took it.
    pub fn take(&mut self, name: String, entry: Entry) -> bool {
        let news = self.is_news(&name, entry.stamp);
        if news {
            self.entries.insert(name, entry);
        }
        news
    }

    /// What this list holds that is newer than `held`, another device's
    /// stamps by name.
    pub fn newer_than(&self, held: &BTreeMap<String, Stamp>) -> Vec<(String, Entry)> {
        self.entries
            .iter()
            .filter(|(name, entry)| held.get(*name).is_none_or(|held| *held < entry.stamp))
            .map(|(name, entry)| (name.clone(), entry.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: [u8; 16] = [1; 16];
    const PHONE: [u8; 16] = [2; 16];

    fn set(list: &mut List, name: &str, value: Option<&str>, now_ms: i64, by: [u8; 16]) {
        let value = value.map(|value| value.as_bytes().to_vec());
        if let Some(entry) = list.change(name, value, now_ms, by).unwrap() {
            assert!(list.take(name.to_owned(), entry));
        }
    }

    fn stamps(list: &List) -> BTreeMap<String, Stamp> {
        list.entries()
            .map(|(name, entry)| (name.to_owned(), entry.stamp))
            .collect()
    }

    /// Sends `to` what `from` holds newer, as one device's stream does.
    fn send(from: &List, to: &mut List) {
        for (name, entry) in from.newer_than(&stamps(to)) {
            to.take(name, entry);
        }
    }

    /// Two devices that changed the same names apart end with one list,
    /// whichever is heard first, and a deletion is not undone by a device
    /// that still held the value.
    #[test]
    fn devices_that_meet_agree_on_the_newest() {
        let mut mac = List::default();
        set(&mut mac, "sign-in/claude", Some("old"), 10, MAC);
        set(&mut mac, "sign-in/github", Some("gone"), 10, MAC);
        let mut phone = mac.clone();
        set(&mut mac, "sign-in/github", None, 20, MAC);
        set(&mut mac, "sign-in/claude", Some("mac's"), 20, MAC);
        set(&mut phone, "sign-in/claude", Some("phone's"), 20, PHONE);
        set(&mut phone, "file/shop//.env", Some("A=1"), 15, PHONE);

        let (mut mac_first, mut phone_first) = (mac.clone(), phone.clone());
        send(&phone_first, &mut mac_first);
        send(&mac_first, &mut phone_first);
        assert_eq!(mac_first, phone_first);
        let (mut mac_last, mut phone_last) = (mac, phone);
        send(&mac_last, &mut phone_last);
        send(&phone_last, &mut mac_last);
        assert_eq!(mac_last, phone_last);
        assert_eq!(mac_first, mac_last);

        assert_eq!(mac_first.get("sign-in/github"), None);
        assert_eq!(mac_first.get("sign-in/claude"), Some(&b"phone's"[..]));
        assert_eq!(mac_first.get("file/shop//.env"), Some(&b"A=1"[..]));
        assert!(mac_first.newer_than(&stamps(&phone_first)).is_empty());
    }

    /// A device whose clock is behind still has the last word on what its
    /// person sets there.
    #[test]
    fn setting_a_value_wins_over_one_from_a_clock_that_runs_ahead() {
        let mut list = List::default();
        set(&mut list, "sign-in/claude", Some("ahead"), 9_000, MAC);
        set(&mut list, "sign-in/claude", Some("mine"), 100, PHONE);
        assert_eq!(list.get("sign-in/claude"), Some(&b"mine"[..]));
        assert_eq!(list.entry("sign-in/claude").unwrap().stamp.at_ms, 9_001);
    }

    #[test]
    fn a_value_set_to_what_it_holds_is_no_change() {
        let mut list = List::default();
        assert_eq!(list.change("never/set", None, 5, MAC), Ok(None));
        set(&mut list, "a", Some("1"), 5, MAC);
        assert_eq!(list.change("a", Some(b"1".to_vec()), 9, PHONE), Ok(None));
        let bytes = MAX_VALUE + 1;
        assert_eq!(
            list.change("a", Some(vec![0; bytes]), 9, MAC),
            Err(TooLarge { bytes })
        );
    }

    #[test]
    fn names_are_listed_under_their_prefix_alone() {
        let mut list = List::default();
        for name in [
            "file/shop//.env",
            "file/shop//web/.env",
            "envy",
            "sign-in/a",
        ] {
            set(&mut list, name, Some(name), 1, MAC);
        }
        set(&mut list, "file/shop//old", Some("x"), 1, MAC);
        set(&mut list, "file/shop//old", None, 2, MAC);
        let under: Vec<_> = list.under("file/shop//").map(|(rest, ..)| rest).collect();
        assert_eq!(under, [".env", "web/.env"]);
    }

    #[test]
    fn a_printed_entry_shows_no_value() {
        let entry = Entry {
            stamp: Stamp::default(),
            value: Some(b"hunter2".to_vec()),
        };
        let printed = format!("{entry:?}");
        assert!(
            printed.contains("Some(7)") && !printed.contains("104"),
            "{printed}"
        );
    }
}
