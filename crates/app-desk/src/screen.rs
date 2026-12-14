use app_core::kit::{ChatId, Shared};
use app_core::parts;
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
