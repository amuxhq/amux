//! One stream the kit keeps open for as long as somebody needs it.

use super::app::Ms;
use super::failure::Failure;
use super::flight::{Flight, Listening};

/// The first wait before a broken stream is opened again.
const FIRST_MS: Ms = 250;
/// The longest: a daemon update takes a few seconds, and an app should be
/// back soon after.
const LONGEST_MS: Ms = 5_000;

/// A stream, reopened when it breaks: after a wait that doubles, and back to
/// the first wait once it has caught up.
#[derive(Debug)]
pub(super) struct Line<T> {
    stream: Option<Listening<T>>,
    /// The next wait.
    wait: Ms,
    /// When it may open again, after it broke.
    again_at: Ms,
    /// The host will not serve it: it is not asked again.
    refused: Option<Failure>,
}

impl<T> Default for Line<T> {
    fn default() -> Self {
        Self {
            stream: None,
            wait: FIRST_MS,
            again_at: Ms::MIN,
            refused: None,
        }
    }
}

/// How a line stopped.
#[derive(Debug, PartialEq)]
pub(super) enum Stopped {
    /// It broke, and opens again on its own.
    Broke,
    /// The host refused to serve it.
    Refused,
}

impl<T> Line<T> {
    pub(super) fn next(&mut self, flight: &mut Flight) -> Option<T> {
        self.stream.as_mut()?.next(flight)
    }

    /// Whether it stopped since this was last asked. Ask once [`next`] has
    /// nothing more.
    ///
    /// [`next`]: Line::next
    pub(super) fn stopped(&mut self, now: Ms, flight: &Flight) -> Option<Stopped> {
        let why = self.stream.as_ref()?.ended(flight)?;
        self.stream = None;
        match why {
            Some(why) if !why.may_pass() => {
                self.refused = Some(why);
                Some(Stopped::Refused)
            }
            _ => {
                self.again_at = now + self.wait;
                self.wait = (self.wait * 2).min(LONGEST_MS);
                Some(Stopped::Broke)
            }
        }
    }

    /// Caught up: the next break is a new one.
    pub(super) fn steady(&mut self) {
        self.wait = FIRST_MS;
    }

    /// Opens it if it is due, or says when it will be.
    pub(super) fn tend(&mut self, now: Ms, open: impl FnOnce() -> Listening<T>) -> Option<Ms> {
        if self.stream.is_some() || self.refused.is_some() {
            return None;
        }
        if self.again_at > now {
            return Some(self.again_at);
        }
        self.stream = Some(open());
        None
    }

    /// Lets the stream go. The next [`Line::tend`] opens it anew, at once.
    pub(super) fn drop_stream(&mut self) {
        self.stream = None;
        self.again_at = Ms::MIN;
    }

    pub(super) fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    pub(super) fn refused(&self) -> Option<&Failure> {
        self.refused.as_ref()
    }
}
