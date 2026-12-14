use app_core::kit::{ChatId, Effect};
use app_core::new_agent::NotMade;
use app_core::{ScreenMoved, SharedMoved, parts};

parts! {
    /// The window.
    #[derive(Default)]
    DeskFrame by DeskPart {
        /// The chat in the middle of it.
        chat: Chat(Option<ChatId>),
        /// How the message waiting on the New Agent page begins.
        waiting: Waiting(Option<String>),
        /// An agent that was not started, while the person was busy with
        /// something else.
        not_made: NotMade(Option<NotMade>),
    }
}

/// Everything the native window does to be level with the core: first its
/// copy of the screen, then what only the platform can do, in order.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeskChanges {
    pub frame: Vec<DeskPart>,
    pub shared: Vec<SharedMoved>,
    pub effects: Vec<Effect>,
}

impl DeskChanges {
    pub fn new(moved: Vec<ScreenMoved<DeskPart>>, effects: Vec<Effect>) -> Self {
        let (frame, shared) = ScreenMoved::split(moved);
        Self {
            frame,
            shared,
            effects,
        }
    }
}
