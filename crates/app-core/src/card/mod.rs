//! What stands beside a chat: where its agent works, how it runs, and what
//! it has under way.
//!
//! - A setting shows what the agent says is in force. A pick is asked for
//!   once, and the mark moves when the agent reports it; one that did not
//!   take says why and is not tried again.
//! - A stopped job cannot be had back, so stopping one asks first, and so
//!   does stopping the agent itself where it runs inside another.
//! - The parts of the card under headings stay folded as the person left
//!   them, also in the next run: see [`Overview`] for how far that goes.

mod kept;
pub mod overview;
mod rules;
mod view;

pub use kept::Cards;
use ui_state::{AgentKey, InputId, Refusal};
pub(crate) use view::stop_agent;
pub use view::{
    CardView, EffortLine, JobLine, LiveWork, ModeLine, ModelLine, NotDoneView, PermissionLine,
    RelatedAgent, RunsOn, SectionLine, StopQuestion, Urgent, WorksIn,
};

use crate::ClientCommand;
use crate::kit::Ms;
pub use crate::{
    EffortChoice, ModeChoice, ModelChoice, PermissionChoice, SettingChange, SettingsView,
    next_setting,
};

/// Where an app has its card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overview {
    /// In sight beside every chat with room for it. What is folded is
    /// folded in all of them.
    #[default]
    Beside,
    /// A pane the person opens. Each chat keeps its own, open or not, with
    /// its own folds.
    Pane,
    /// Pulled in over the chat, whole, from an edge which says when there is
    /// something to see. A person is shown how, the first few times.
    PulledIn,
}

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum CardAct {
    Open,
    Close,
    /// They scroll the chat, or have its edge under a finger: what that says
    /// in words has been seen.
    GoneOn,
    Fold(Section),
    /// Opens the list to pick this from, or closes the one that is open.
    PickFrom(AgentSetting),
    StopPicking,
    Set(SettingChange),
    /// One step through how much the agent may do without asking, for a
    /// single key. It never lands where the agent asks nothing.
    NextSetting,
    PutAwayNotice,
    /// Stops the job the provider knows by this key, once it is confirmed.
    AskToStop(String),
    KeepRunning,
    Stop(String),
    /// Opens the chat of an agent the card names.
    GoTo(AgentKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AgentSetting {
    Model,
    Effort,
    Permission,
    Mode,
}

impl AgentSetting {
    /// What a command typed into the composer opens, where it opens a list.
    pub fn named(command: ClientCommand) -> Option<Self> {
        match command {
            ClientCommand::Model => Some(Self::Model),
            ClientCommand::Effort => Some(Self::Effort),
            ClientCommand::Rename => None,
        }
    }
}

/// A part of the card under a heading of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum Section {
    Tasks,
    /// What it runs, and the tool servers it is without.
    Background,
    Subagents,
}

impl Section {
    const ALL: [Self; 3] = [Self::Tasks, Self::Background, Self::Subagents];
}

#[derive(Debug, Default)]
pub struct Card {
    /// Over the chat, where it is pulled in.
    open: bool,
    picking: Option<AgentSetting>,
    /// AskedOfAgent of the agent, with no answer yet.
    asked: Vec<(AskedOfAgent, InputId)>,
    not_done: Option<NotDone>,
    /// The job to stop, once it is confirmed.
    stopping: Option<String>,
    live: Option<view::LiveWork>,
    speaking: Option<Speaking>,
    /// The model and effort it was started with from here.
    pub asked_to_run: crate::ControlsSummary,
    built: view::Built,
}

/// What was asked of the agent.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum AskedOfAgent {
    Set(SettingChange),
    Stop,
}

/// The last thing asked that the agent did not do.
#[derive(Clone, Debug, PartialEq)]
struct NotDone {
    asked: AskedOfAgent,
    /// Absent when nobody knows whether it was done.
    why: Option<Refusal>,
}

/// The card's edge says in words what went live.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Speaking {
    until: Ms,
    teaches: bool,
}
