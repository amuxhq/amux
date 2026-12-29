//! What the agents at work in a sandbox are told of it, each thing once: they
//! would find it out only from what fails next.

/// A disk with less left than this is nearly full.
pub const ROOM: u64 = 1 << 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Its repository could not be set up, with what the script said last.
    SetUpFailed(String),
    NearlyFull,
}

/// What they were told.
#[derive(Clone, Debug, Default)]
pub struct Told {
    failed: Option<String>,
    nearly_full: bool,
}

impl Told {
    /// What there is to tell, with the setup `failed` for this reason and
    /// `free` bytes left on the disk, where that is known.
    pub fn next(&mut self, failed: Option<&str>, free: Option<u64>) -> Option<News> {
        // Not at the first byte given back: a build that takes it again and
        // again would have them told each time.
        if free.is_some_and(|free| free >= 2 * ROOM) {
            self.nearly_full = false;
        }
        match failed {
            Some(said) if self.failed.as_deref() != Some(said) => {
                Some(News::SetUpFailed(said.to_owned()))
            }
            _ if !self.nearly_full && free.is_some_and(|free| free < ROOM) => {
                Some(News::NearlyFull)
            }
            _ => None,
        }
    }

    pub fn told(&mut self, news: &News) {
        match news {
            News::SetUpFailed(said) => self.failed = Some(said.clone()),
            News::NearlyFull => self.nearly_full = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_thing_is_told_once_until_it_happens_again() {
        let mut told = Told::default();
        let mut hears = |failed: Option<&str>, free: u64| {
            let news = told.next(failed, Some(free));
            if let Some(news) = &news {
                told.told(news);
            }
            news
        };
        let failed = |said: &str| Some(News::SetUpFailed(said.into()));
        assert_eq!(hears(None, 5 * ROOM), None);
        assert_eq!(hears(Some("no pnpm"), ROOM - 1), failed("no pnpm"));
        assert_eq!(hears(Some("no pnpm"), ROOM - 1), Some(News::NearlyFull));
        for free in [ROOM - 1, ROOM + 1, ROOM - 1] {
            assert_eq!(hears(Some("no pnpm"), free), None);
        }
        assert_eq!(hears(Some("no pnpm"), 2 * ROOM), None);
        assert_eq!(hears(Some("no pnpm"), 0), Some(News::NearlyFull));
        assert_eq!(hears(Some("no database"), 0), failed("no database"));
    }
}
