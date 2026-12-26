//! The agents on every device the person has paired, and what is done to
//! one from the list or from its chat.
//!
//! - Whatever is done is done to the agent it was asked for, wherever its
//!   row has gone since.
//! - What cuts work or ends something for good asks first, and says what.
//! - What a device refused, or may not have heard, is said: which agent,
//!   what was asked and why.
//! - A settle an agent's device was too far away to hear waits for the
//!   device, unless the person has wanted something else of the agent since.
//!
//! `rules` is what happens, `list` the rows in their order, `view` what is
//! shown.

mod drafts;
mod list;
pub mod projection;
pub mod repository;
mod rules;
pub mod status;
mod view;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

pub use list::{AgentMenu, AgentRow, AgentRows, AgentsMoved};
use ui_state::{AgentKey, DeleteWarning};
pub use view::{
    AgentListView, AgentParent, AgentQuestion, AgentScope, AgentSection, AgentView, AgentsView,
    NoAgents, NotDone, NoticesView, SandboxGoes, TroubleView,
};

use crate::kit::{Asked, Edit, Field, Memo, Outcome};
use crate::{FleetOnly, SectionKind};

/// What a person does to an agent from a list or from its chat, and to the
/// list itself.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FleetAct {
    /// Opens its chat.
    Open(AgentKey),
    /// They tapped a notification about it, or about a terminal of its.
    Notice {
        agent: AgentKey,
        terminal: Option<String>,
    },
    Pin(AgentKey),
    Unpin(AgentKey),
    /// Puts it away, asking first when that costs something.
    Settle(AgentKey),
    /// Yes, settle it.
    SettleNow(AgentKey),
    /// Not after all: the settle that waits for its device goes.
    CancelSettle(AgentKey),
    /// Back among the others, without starting it.
    PutBack(AgentKey),
    /// Asks for its new name.
    Rename(AgentKey),
    /// The new name as it is typed.
    Name(Edit),
    /// Takes the name that was typed.
    RenameNow(AgentKey),
    /// Asks before deleting it.
    Delete(AgentKey),
    /// Yes, delete it. `discard` is whether the question named uncommitted
    /// changes as it was read: no others are lost.
    DeleteNow {
        agent: AgentKey,
        discard: bool,
    },
    /// No to the question on screen.
    Cancel,
    PutAwayTrouble,
    /// What the list is searched for, as it is typed.
    Search(Edit),
    Narrow(Option<FleetOnly>),
    /// Back to the whole list.
    ShowAll,
    Fold {
        section: SectionKind,
        folded: bool,
    },
    /// Opens its folder, on this device, in the person's app for it.
    OpenFolder(AgentKey),
    /// Shows its folder, on this device, where the system keeps files.
    RevealFolder(AgentKey),
    /// The row the keys act on.
    Highlight(Option<AgentKey>),
    Walk(Walk),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Walk {
    Up,
    Down,
}

/// A change to an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Change {
    Pin,
    Unpin,
    Settle,
    PutBack,
    Rename,
    Delete,
}

#[derive(Debug, Default)]
pub struct Fleet {
    /// At most one change to an agent at a time.
    doing: BTreeMap<AgentKey, Doing>,
    later: BTreeMap<AgentKey, Later>,
    asking: Option<Asking>,
    /// Oldest first, each until the person has read it.
    troubles: VecDeque<Trouble>,
    search: Field,
    only: Option<FleetOnly>,
    /// The sections the person folded or unfolded.
    folds: HashMap<SectionKind, bool>,
    /// And its place in the list, for when it leaves.
    highlight: Option<(AgentKey, usize)>,
    /// How many agents need the person, as of when the list was last told.
    need_you: u32,
    /// The agents whose chats are open.
    open: BTreeSet<AgentKey>,
    drafts: drafts::Drafts,
    lines: RefCell<list::Lines>,
    built: Memo<list::Key, list::List>,
    answered: Memo<u64, Vec<AgentKey>>,
}

/// A change on its way.
#[derive(Debug)]
struct Doing {
    what: Change,
    /// What the agent was called as it was asked for.
    name: String,
    sent: Sent,
    /// What was known of its device as this left.
    word: Word,
}

#[derive(Debug)]
enum Sent {
    Filed(Outcome<wire::SetFilingResponse>),
    Renamed(Outcome<wire::RenameAgentResponse>),
    Deleted(Outcome<wire::DeleteAgentResponse>),
    SandboxDeleted(Outcome<wire::DeleteSandboxResponse>),
}

/// Moves each time this device hears that another one is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Word {
    listings: u64,
    links: u64,
}

/// A settle that never reached its device.
#[derive(Debug)]
struct Later {
    /// It goes once there is newer word of the device than this.
    word: Word,
    /// How the agent stood. A later choice of the person's changes it.
    stood: Stood,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stood {
    filed_at_ms: i64,
    incarnation: u32,
    /// How many messages people have written to it, where that is known.
    written: Option<usize>,
}

/// The question on screen.
#[derive(Debug)]
enum Asking {
    Settle(AgentKey),
    Rename {
        agent: AgentKey,
        name: Field,
        /// Why the last try was refused.
        refused: Option<NotDone>,
    },
    Delete {
        agent: AgentKey,
        /// What goes with it; nothing when its folder stays.
        warning: Option<DeleteWarning>,
        looking: Option<Asked<wire::PreviewDeleteResponse>>,
        /// It is the last agent of a sandbox, which goes with it.
        sandbox: Option<SandboxGoing>,
    },
}

/// What is known of what a sandbox holds, before it is deleted.
#[derive(Debug)]
enum SandboxGoing {
    Looking(Asked<wire::PreviewDeleteSandboxResponse>),
    Holds(Vec<wire::UnpushedWork>),
    /// It could not be looked in, in somebody's words.
    Unknown(String),
    /// Its machine is gone already.
    Gone,
}

impl Asking {
    fn agent(&self) -> &AgentKey {
        match self {
            Asking::Settle(agent) | Asking::Rename { agent, .. } | Asking::Delete { agent, .. } => {
                agent
            }
        }
    }
}

/// A change that was not made, or may not have been.
#[derive(Clone, Debug, PartialEq)]
struct Trouble {
    agent: AgentKey,
    name: String,
    what: Change,
    why: NotDone,
}

impl Fleet {
    /// How many of the profile's agents need the person. Of a profile that
    /// is not in front, as it was when it last was.
    pub fn need_you(&self) -> u32 {
        self.need_you
    }

    /// What a chat this app holds has in its message box.
    pub fn drafted(&mut self, agent: &AgentKey, drafted: bool) {
        match drafted {
            true => self.drafts.of.insert(agent.agent.to_vec()),
            false => self.drafts.of.remove(&agent.agent[..]),
        };
    }

    /// Something typed here that a restart would lose.
    pub fn half_written(&self) -> bool {
        matches!(self.asking, Some(Asking::Rename { .. }))
    }

    /// Ensures the settled (closed) section is unfolded so its rows are built.
    pub fn unfold_closed(&mut self) {
        self.folds.insert(SectionKind::Closed, false);
    }
}
