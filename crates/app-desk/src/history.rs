//! Back and forward through the chats and the New Agent page, in one
//! profile.

use app_core::kit::ChatId;
use app_core::new_agent::NotMade;

/// How many places Back remembers.
const STEPS: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Way {
    Back,
    Forward,
}

/// Where the person is in one profile, kept while another is in front.
#[derive(Debug, Default)]
pub(crate) struct Walk {
    /// The chat in the middle of the window; none is the New Agent page.
    pub centre: Option<ChatId>,
    back: Vec<Option<ChatId>>,
    forward: Vec<Option<ChatId>>,
    /// The list shows the settled agents in place of the others.
    pub settled: bool,
    /// An agent that was not started while the person was busy elsewhere,
    /// until they are back on the New Agent page.
    pub not_made: Option<NotMade>,
}

impl Walk {
    /// Goes somewhere new: what was in the middle is a step back, and
    /// nothing is ahead any more.
    pub fn visit(&mut self, to: Option<ChatId>) {
        if to == self.centre {
            return;
        }
        let was = std::mem::replace(&mut self.centre, to);
        self.back.push(was);
        if self.back.len() > STEPS {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// Whether going this way would show something: a chat whose agent is
    /// gone is passed over, and so is the place already on screen, which
    /// can stand twice in a row once the agents between are gone.
    pub fn can(&self, way: Way, exists: impl Fn(&ChatId) -> bool) -> bool {
        let steps = match way {
            Way::Back => &self.back,
            Way::Forward => &self.forward,
        };
        steps.iter().any(|to| self.opens(to, &exists))
    }

    pub fn go(&mut self, way: Way, exists: impl Fn(&ChatId) -> bool) {
        loop {
            let next = match way {
                Way::Back => self.back.pop(),
                Way::Forward => self.forward.pop(),
            };
            let Some(next) = next else {
                return;
            };
            if !self.opens(&next, &exists) {
                continue;
            }
            let was = std::mem::replace(&mut self.centre, next);
            match way {
                Way::Back => self.forward.push(was),
                Way::Forward => self.back.push(was),
            }
            return;
        }
    }

    fn opens(&self, to: &Option<ChatId>, exists: &impl Fn(&ChatId) -> bool) -> bool {
        *to != self.centre && to.as_ref().is_none_or(exists)
    }
}
