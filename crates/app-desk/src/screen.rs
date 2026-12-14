use app_core::kit::ChatId;
use app_core::new_agent::NotMade;
use app_core::parts;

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
