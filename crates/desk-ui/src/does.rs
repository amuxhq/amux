//! What a press on a screen does: nearly always the very thing the core
//! offered. The rest is for the app alone, which can reach the clipboard, the
//! person's browser and the system's own dialogs, and tells the core what
//! came of it.

use std::ops::Range;

use app_core::composer::ComposerAct;
use app_core::kit::{ChatId, KeysTarget};
use app_core::message::MessageAct;
use app_core::new_agent::NewAgentAct;
use app_core::settings::SettingsAct;
use app_core::setup::SetupAct;
use app_core::{Act, ByteKey, FieldId};
use app_desk::DeskIntent;
use gui::window::Clip;

use crate::Widths;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Core(DeskIntent),
    /// Opens a page in the person's browser.
    Open(String),
    Copy(String),
    /// A web page goes back, or on again, by the window's number for it.
    Back(u64),
    Forward(u64),
    /// Puts the files or the picture pasted or dropped into a message, over
    /// these of its words as an edit counts them; where none are named, at its
    /// end.
    Attach {
        to: Message,
        over: Option<Range<u32>>,
        clip: Clip,
    },
    /// Asks the person which files to put there.
    PickFiles(Message),
    /// Asks the person for folders to add.
    PickFolders(Folders),
    /// Adds the folders among what was let go over somewhere to add them.
    DroppedFolders(Folders, Vec<std::path::PathBuf>),
    /// Has folders open in this app from now on, known by its id, and does
    /// this.
    OpenIn(String, Box<Do>),
    /// Keeps the screen as it is now, for a report of a problem.
    Report,
    /// Lists every shortcut over the window it is asked in, or puts the list
    /// away.
    Shortcuts,
    /// Keeps the columns at these widths.
    Widths(Widths),
    /// Nothing to be done: it names what has the keyboard, and the asking
    /// that gave it, for the app to tell the core.
    KeysAt(KeysTarget, Option<u64>),
}

/// A message being written.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Chat(ChatId),
    NewAgent(ByteKey),
}

impl Message {
    /// The field it is written in.
    pub fn field(&self) -> FieldId {
        match self.clone() {
            Message::Chat(chat) => FieldId::Message(chat),
            Message::NewAgent(profile) => FieldId::NewAgent(profile),
        }
    }

    pub fn write(&self, act: MessageAct) -> DeskIntent {
        DeskIntent::Act(match self.clone() {
            Message::Chat(chat) => Act::Composer(chat, ComposerAct::Write(act)),
            Message::NewAgent(profile) => Act::NewAgent(profile, NewAgentAct::Write(act)),
        })
    }
}

/// Where folders the person picks go.
#[derive(Clone, Debug, PartialEq)]
pub enum Folders {
    Settings,
    /// Setting up this profile.
    Setup(ByteKey),
}

impl Folders {
    pub fn add(&self, paths: Vec<String>) -> Vec<DeskIntent> {
        let acts = match self {
            Folders::Settings => vec![Act::Settings(SettingsAct::AddFolders(paths))],
            Folders::Setup(profile) => {
                let add = |path| Act::Setup(profile.clone(), SetupAct::AddFolder(path));
                paths.into_iter().map(add).collect()
            }
        };
        acts.into_iter().map(DeskIntent::Act).collect()
    }
}

impl From<DeskIntent> for Do {
    fn from(intent: DeskIntent) -> Self {
        Do::Core(intent)
    }
}

impl From<Act> for Do {
    fn from(act: Act) -> Self {
        Do::Core(act.into())
    }
}
