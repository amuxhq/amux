use app_core::files::FilesOf;
use app_core::fleet::AgentMenu;
use app_core::kit::{ChatId, Effect, Offer, Shared};
use app_core::new_agent::NotMade;
use app_core::usage::UsageView;
use app_core::{AgentKey, Pages, ScreenMoved, SharedMoved, Why, parts};

use crate::DeskIntent;
use crate::picker::PickerView;
use crate::place::Rail;
use crate::tools::Shows;

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeviceFilesView {
    pub of: FilesOf,
    /// The name of the device they are on; empty until it is known.
    pub device: String,
    /// The folders stand beside an open file, or were brought up over it, as
    /// [`ToolsView`] says of an agent's.
    pub list_beside: bool,
    pub list_over: bool,
    /// Opens the search of them, which takes the keys.
    pub find: DeskOffer,
    pub close: DeskOffer,
}

/// Something a person can do in the window, or that it cannot be done.
pub type DeskOffer = Offer<DeskIntent, Why>;

/// [`DeskOffer`] as Swift and Kotlin see it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DeskOfferView {
    Hidden,
    Disabled(Why),
    Ready(DeskIntent),
}

uniffi::custom_type!(DeskOffer, DeskOfferView, {
    remote,
    lower: |offer| match offer {
        Offer::Hidden => DeskOfferView::Hidden,
        Offer::Disabled(why) => DeskOfferView::Disabled(why),
        Offer::Ready(intent) => DeskOfferView::Ready(intent),
    },
    try_lift: |view| Ok(match view {
        DeskOfferView::Hidden => Offer::Hidden,
        DeskOfferView::Disabled(why) => Offer::Disabled(why),
        DeskOfferView::Ready(intent) => Offer::Ready(intent),
    }),
});

parts! {
    /// The window.
    #[derive(Default)]
    DeskFrame by DeskPart {
        /// Whether the main window is open, and the settings'.
        windows: Windows(Windows),
        /// The part of the window in front.
        rail: Rail(Rail),
        /// The chat in the middle of it; none is the New Agent page.
        chat: Chat(Option<ChatId>),
        sidebar: Sidebar(SidebarView),
        /// The tool window beside the chat, while the chat is on screen.
        tools: Tools(Option<ToolsView>),
        menu: Menu(MenuView),
        /// The size code is set at in files, reviews and terminals.
        code_size: CodeSize(u32),
        /// The device whose files are looked through, over the Devices part.
        device: Device(Option<DeviceFilesView>),
        /// What is left of the provider accounts of the profile in front,
        /// in sight without the page: the one nearest its limit, and the
        /// rest beside it.
        usage: Usage(Option<Shared<UsageView>>),
        /// Opens Usage at each of those accounts.
        usage_at: UsageAt(Vec<UsageAt>),
        /// The panel an agent's settings are picked from, while it is open.
        picker: Picker(Option<PickerView>),
        /// How the message waiting on the New Agent page begins.
        waiting: Waiting(Option<String>),
        /// An agent that was not started, while the person was busy with
        /// something else.
        not_made: NotMade(Option<NotMadeNotice>),
        /// The devices asking to pair to tell the person outside the app,
        /// each by its ask's token: one that arrived while no window of the
        /// app's was in front, until it is over or opened.
        notices: Notices(Vec<DeskNotice>),
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeskNotice {
    pub ask: app_core::devices::AskView,
    /// Opens the device's page, with its question.
    pub open: DeskOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct UsageAt {
    pub account: app_core::ByteKey,
    pub open: DeskOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NotMadeNotice {
    pub not_made: NotMade,
    /// What was written stays on the New Agent page.
    pub put_away: DeskOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Windows {
    pub main: bool,
    pub settings: bool,
    pub close_settings: DeskOffer,
}

impl Default for Windows {
    fn default() -> Self {
        Self {
            main: false,
            settings: false,
            close_settings: Offer::Hidden,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SidebarView {
    /// The person wants it; the window shows it where it fits.
    pub on: bool,
    /// It has room beside the chat, as the window last said.
    pub fits: bool,
    /// It has the chat's place: there is no room for both, and the person
    /// asked for it.
    pub alone: bool,
    /// It lists the settled agents in place of the others, with no search.
    pub settled: bool,
    /// The search field is drawn in place of its button: while it holds
    /// words, and while it has the keys or is asked to take them, empty or
    /// not.
    pub search: bool,
    /// The row lit: the open chat's agent, or the head of its family where
    /// only that is listed. None with the New Agent page in the middle.
    pub lit: Option<AgentKey>,
    pub show_settled: DeskOffer,
    pub show_others: DeskOffer,
    /// The New Agent row: not among the settled, nor while searching.
    pub new_agent: DeskOffer,
    /// Return in the search: opens the first agent found, and the search is
    /// over.
    pub open_found: DeskOffer,
}

impl Default for SidebarView {
    fn default() -> Self {
        Self {
            on: false,
            fits: true,
            alone: false,
            settled: false,
            search: false,
            lit: None,
            show_settled: Offer::Hidden,
            show_others: Offer::Hidden,
            new_agent: Offer::Hidden,
            open_found: Offer::Hidden,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ToolsView {
    pub chat: ChatId,
    /// The name of the device the agent works on, whose files and
    /// terminals these are; empty until it is known.
    pub device: String,
    pub open: bool,
    /// Over the chat, which is hidden.
    pub wide: bool,
    pub tabs: Vec<TabView>,
    pub new_tab: DeskOffer,
    /// The list of files stands beside a review or an open file, where there
    /// is room.
    pub list_beside: bool,
    /// It was brought up for now: over what is read, or beside it where
    /// there is room.
    pub list_over: bool,
    /// What a tab for choosing offers.
    pub review: DeskOffer,
    pub files: DeskOffer,
    pub previews: DeskOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TabView {
    pub id: u64,
    pub shows: Shows,
    /// What the file, terminal or page in it is called, once that is known;
    /// empty for a tool there is one of. Terminals called the same are
    /// numbered.
    pub name: String,
    pub front: bool,
    /// A page's own text size, in percent; code's is the frame's.
    pub zoom: u32,
    pub show: DeskOffer,
    pub close: DeskOffer,
}

/// What the menus offer, each item about where the person is now. The
/// chat's own items, its stop and its messages, are in its parts.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MenuView {
    pub new_agent: DeskOffer,
    /// Searches the tool in front where it has a search, else the agents.
    pub find: DeskOffer,
    /// A search for a file of the open agent's, over the chat.
    pub go_to_file: DeskOffer,
    /// Closes the tool tab in front, as its own button does, and with none on
    /// screen the main window; agents go on, and so does the app.
    pub close: DeskOffer,
    /// It is a tab that would close.
    pub closes_tab: bool,
    /// To the next or previous change of the review in front.
    pub next_change: DeskOffer,
    pub previous_change: DeskOffer,
    /// To the next or previous file of the review in front.
    pub next_file: DeskOffer,
    pub previous_file: DeskOffer,
    /// The list of the part in front is on screen.
    pub sidebar_shown: bool,
    pub sidebar: DeskOffer,
    pub tools_shown: bool,
    pub tools: DeskOffer,
    pub tools_wide: bool,
    pub wide: DeskOffer,
    pub terminal_shown: bool,
    pub terminal: DeskOffer,
    pub new_terminal: DeskOffer,
    pub larger: DeskOffer,
    pub smaller: DeskOffer,
    pub usual_size: DeskOffer,
    /// Those are of the page in front rather than of code.
    pub sizes_page: bool,
    pub agents: DeskOffer,
    pub devices: DeskOffer,
    pub usage: DeskOffer,
    pub settings: DeskOffer,
    pub back: DeskOffer,
    pub forward: DeskOffer,
    pub next_agent: DeskOffer,
    pub previous_agent: DeskOffer,
    /// The open chat's agent's, the same value as its row's and its
    /// title's.
    pub agent: Option<AgentMenu>,
}

impl Default for MenuView {
    fn default() -> Self {
        let off = || Offer::Hidden;
        Self {
            new_agent: off(),
            find: off(),
            go_to_file: off(),
            close: off(),
            closes_tab: false,
            next_change: off(),
            previous_change: off(),
            next_file: off(),
            previous_file: off(),
            sidebar_shown: false,
            sidebar: off(),
            tools_shown: false,
            tools: off(),
            tools_wide: false,
            wide: off(),
            terminal_shown: false,
            terminal: off(),
            new_terminal: off(),
            larger: off(),
            smaller: off(),
            usual_size: off(),
            sizes_page: false,
            agents: off(),
            devices: off(),
            usage: off(),
            settings: off(),
            back: off(),
            forward: off(),
            next_agent: off(),
            previous_agent: off(),
            agent: None,
        }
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
