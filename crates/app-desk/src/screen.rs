use app_core::files::FilesOf;
use app_core::kit::{ChatId, Effect, Shared};
use app_core::new_agent::NotMade;
use app_core::usage::UsageView;
use app_core::{ScreenMoved, SharedMoved, Tool, parts};

parts! {
    /// The window.
    #[derive(Default)]
    DeskFrame by DeskPart {
        /// The chat in the middle of it.
        chat: Chat(Option<ChatId>),
        /// What is open beside it.
        tools: Tools(Vec<Tool>),
        /// The device whose files are looked through, over the rest.
        device: Device(Option<FilesOf>),
        /// What is left of the provider accounts of the profile in front,
        /// in sight without the page: the one nearest its limit, and the
        /// rest beside it.
        usage: Usage(Option<Shared<UsageView>>),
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
