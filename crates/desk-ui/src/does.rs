//! What a press on a screen does: nearly always the very thing the core
//! offered. The rest is for the app alone, which can reach the clipboard, the
//! person's browser and the system's own dialogs, and tells the core what
//! came of it.

use std::ops::Range;

use app_core::composer::ComposerAct;
use app_core::kit::{ChatId, HostNews, KeysTarget};
use app_core::message::MessageAct;
use app_core::new_agent::NewAgentAct;
use app_core::sandboxes::SandboxesAct;
use app_core::settings::SettingsAct;
use app_core::setup::SetupAct;
use app_core::{Act, ByteKey, FieldId};
use app_desk::{DeskIntent, DeskScreen};
use gui::window::Clip;
use ui_parts::Does;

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
    /// Asks the person which files of the checkout there to share with its
    /// sandboxes.
    PickShared(Shares, String),
    /// Adds the folders among what was let go over somewhere to add them.
    DroppedFolders(Folders, Vec<std::path::PathBuf>),
    /// Has the person asked to let nearby devices through this one's firewall.
    LetNearbyIn,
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
    /// The keyboard has come here, or gone from everywhere: the core is told
    /// ([`keys_news`]).
    KeysAt(Option<KeysTarget>),
}

/// What the core is told as the keyboard comes to this. Where it is what the
/// core wanted it at, that was done.
pub fn keys_news(desk: &DeskScreen, at: Option<KeysTarget>) -> HostNews {
    let wanted = desk.pages.keys.as_ref();
    let done = wanted.filter(|wanted| Some(&wanted.target) == at.as_ref());
    HostNews::Keys {
        asked: done.map(|wanted| wanted.asked),
        at,
    }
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

/// Where files of a checkout the person picks are to be ticked.
#[derive(Clone, Debug, PartialEq)]
pub enum Shares {
    Sheet(ByteKey),
    NewAgent(ByteKey),
}

impl Shares {
    pub fn add(self, paths: Vec<String>) -> DeskIntent {
        DeskIntent::Act(match self {
            Shares::Sheet(profile) => Act::Sandboxes(profile, SandboxesAct::AddFiles(paths)),
            Shares::NewAgent(profile) => Act::NewAgent(profile, NewAgentAct::AddFiles(paths)),
        })
    }
}

impl From<DeskIntent> for Do {
    fn from(intent: DeskIntent) -> Self {
        Do::Core(intent)
    }
}

impl Does for Do {
    fn open(url: String) -> Self {
        Do::Open(url)
    }

    fn copy(words: String) -> Self {
        Do::Copy(words)
    }
}

impl From<Act> for Do {
    fn from(act: Act) -> Self {
        Do::Core(act.into())
    }
}
