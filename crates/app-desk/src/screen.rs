use app_core::files::FilesOf;
use app_core::kit::{ChatId, Effect, Shared};
use app_core::new_agent::NotMade;
use app_core::usage::UsageView;
use app_core::{Pages, ScreenMoved, SharedMoved, Tool, parts};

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

/// The window when it opens, its chats following on their own.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeskOpened {
    pub frame: DeskFrame,
    pub pages: Pages,
}

/// Everything the native window does to be level with the core: first its
/// copy of the screen, then what only the platform can do, in order.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct DeskChanges {
    /// In the first alone, which starts the copy.
    pub opened: Option<DeskOpened>,
    /// These and what moved in `shared` never speak of each other.
    pub frame: Vec<DeskPart>,
    pub shared: Vec<SharedMoved>,
    pub effects: Vec<Effect>,
}

impl DeskChanges {
    pub fn new(moved: Vec<ScreenMoved<DeskFrame, DeskPart>>, effects: Vec<Effect>) -> Self {
        let mut changes = Self {
            effects,
            ..Self::default()
        };
        for one in moved {
            match one {
                ScreenMoved::Whole(frame, pages) => {
                    changes.opened = Some(DeskOpened { frame, pages });
                }
                ScreenMoved::Frame(part) => changes.frame.push(part),
                ScreenMoved::Shared(moved) => changes.shared.push(moved),
            }
        }
        changes
    }
}
