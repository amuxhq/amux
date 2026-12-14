use app_core::kit::{ChatId, Effect, Shared};
use app_core::{ScreenMoved, SharedMoved, parts};
use ui_view::UsageView;

parts! {
    /// The window.
    #[derive(Default)]
    DeskFrame by DeskPart {
        /// The chat in the middle of it.
        chat: Chat(Option<ChatId>),
        /// What is left of the provider accounts of the profile in front,
        /// in sight without the page: the one nearest its limit, and the
        /// rest beside it.
        usage: Usage(Option<Shared<UsageView>>),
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
