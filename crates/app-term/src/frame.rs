//! What the terminal client shows around the pages and chats every app has:
//! what fills the terminal, who has the keys, and what stands over it.

use app_core::kit::{ChatId, Parts};
use app_core::{Act, FieldId, Gone, Page, Tool};

use crate::TermIntent;

pub type Offer = app_core::kit::Offer<TermIntent, app_core::Why>;

impl From<Act> for TermIntent {
    fn from(act: Act) -> Self {
        Self::Act(act)
    }
}

/// The terminal's frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TermFrame {
    pub at: At,
    /// Who has the keys.
    pub keys: Keys,
    /// The field that takes what is typed once nothing else stands in the
    /// way: the leader waiting does, for every key but Ctrl+C, which always
    /// clears this field first.
    pub field: Option<FieldId>,
    pub leader: Leader,
    /// The keys of this place, over it.
    pub help: Option<HelpOf>,
    /// One Ctrl+C was pressed with nothing to clear: a second leaves.
    pub quitting: bool,
    /// The person left amux.
    pub ended: bool,
    pub notice: Option<Notice>,
    /// Moves each time a problem is to be reported: the next frame drawn is
    /// the one the report is of.
    pub freeze: u64,
    /// Words dragged over go to the clipboard as they are let go.
    pub copy_on_select: bool,
    /// The person has words selected in a chat.
    pub selected: Option<Selected>,
    /// The terminal is too narrow for a tool beside the chat.
    pub narrow: bool,
    /// The answer Enter gives to a question asked before something is
    /// done.
    pub answer: Answer,
    /// The settings flyover, over the box being written in.
    pub flyover: Option<crate::flyover::Flyover>,
    /// What stands over the box or the list with things to press.
    pub needs: crate::needs::Needs,
    /// There is a page about sandboxes to go to.
    pub sandboxes: bool,
    /// Ctrl+S was pressed: these letters name a setting, and any other key
    /// does its own job.
    pub setting_keys: Vec<char>,
}

/// The two answers to a question asked before something is done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Answer {
    #[default]
    Yes,
    No,
}

/// What fills the terminal.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum At {
    /// The list of agents, with what is open over it.
    #[default]
    Home,
    /// The first message to an agent being set up, in an empty chat.
    NewAgent,
    Chat(ChatAt),
    /// A page of its own over everything, such as settings or usage.
    Page(Page),
}

/// A chat and what stands beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatAt {
    pub chat: ChatId,
    /// What stands beside the chat: how its agent runs, its jobs and its
    /// subagents.
    pub overview: bool,
    pub tool: Option<ToolAt>,
    /// The message waiting under the feed that the arrows picked, by its
    /// place among them, oldest first.
    pub waiting_picked: Option<usize>,
    /// What Shift+Tab steps, where it steps anything.
    pub steps: Option<Steps>,
    /// A non-line review row (a gap or comment) walked to with the keyboard.
    pub review_row: Option<String>,
    /// The arrows stretch the lines picked in the review.
    pub review_marking: bool,
    /// The background job the overview's keys are on, by its place among
    /// them.
    pub job_picked: Option<usize>,
}

/// What Shift+Tab steps in a chat, as the agent's own key does: through
/// the permissions that still ask, or the modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Steps {
    Permission,
    Mode,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolAt {
    pub tool: Tool,
    /// It takes the whole width under the chat's header.
    pub full: bool,
}

/// Who has the keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Keys {
    /// The list of agents.
    #[default]
    List,
    /// A text field: what is typed goes into it.
    Field(FieldId),
    /// A question asked before something is done: only its own keys answer
    /// it.
    Question,
    /// The question a chat's agent asks.
    Ask(ChatId),
    /// A chat with nowhere to write.
    Chat(ChatId),
    Overview(ChatId),
    /// A message waiting under the feed is picked: the arrows, Enter,
    /// Backspace and Esc are for it, and typing goes back to the message.
    Waiting(ChatId),
    Tool(ChatId, Tool),
    /// A page of its own.
    Page(Page),
    /// The devices, over the list.
    Devices,
    /// Setting up, which takes the window: it has every key but Ctrl+C.
    Setup,
    Help,
    /// The next key is a command.
    Leader,
    /// The settings flyover's list.
    Flyover,
    /// The things to press over the box or the list.
    Needs,
    /// Something asked about sandboxes, which takes the window: it has
    /// every key but Ctrl+C.
    Sheet,
    /// A chat closed under the person: nothing takes their keys until they
    /// stop for a moment.
    Held,
    /// A report of a problem being written over the frozen screen.
    Report,
}

/// Where the leader key stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Leader {
    #[default]
    Off,
    /// Pressed: the next key is the command.
    Waiting,
    /// Pressed a while ago, so what can follow is shown.
    Panel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpOf {
    Home,
    Chat,
}

/// Something said in the footer for a while.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The agent of the chat was already settled, so it stays.
    AlreadySettled,
    /// What the person asked for elsewhere on screen is done, in words.
    Done(String),
    /// The chat closed: its agent was deleted, or its device unpaired.
    Gone {
        why: Gone,
        /// The agent, by the name it was last known by.
        name: String,
        /// Its device, by name; empty where none is known.
        device: String,
    },
    /// A subagent's changes are its parent's to review.
    ReviewedFromParent,
}

/// Words selected in a chat, and what the keys do with them.
#[derive(Clone, Debug, PartialEq)]
pub struct Selected {
    /// `r`: quoted in the message, where one can be written.
    pub quote: Offer,
    /// `c`: copied, where copying as they are let go is off.
    pub copy: Offer,
}

/// The terminal reads its frame where the core built it. Only `app-test`,
/// which keeps a copy of every app's screen, hands it over, as one part.
impl Parts for TermFrame {
    type Part = TermFrame;

    fn moved(&self, was: &Self) -> Vec<TermFrame> {
        match was == self {
            true => Vec::new(),
            false => vec![self.clone()],
        }
    }

    fn set(&mut self, part: TermFrame) {
        *self = part;
    }
}
