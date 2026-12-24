use app_core::{Act, FieldId};
use app_phone::PhoneIntent;
use ui_parts::Does;

/// What a press on a page does: nearly always the very thing the core
/// offered. The rest is for the app alone, which can reach the clipboard, the
/// person's browser and the system's own pickers.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Core(PhoneIntent),
    /// Opens a page in the person's browser.
    Open(String),
    Copy(String),
    /// Freezes what is on screen and begins a report of it.
    Report,
    /// Asks the person which photos, or which files, go with the message
    /// written in this field: a chat's, or a new agent's first.
    PickPhotos(FieldId),
    PickFiles(FieldId),
    /// Empties this field as the person would by hand. The system's field
    /// holds the words, and tells the core of it as of anything typed.
    Clear(FieldId),
    /// Unfolds what a page has folded under this name, or folds it again.
    Fold(String),
    /// The web page on show goes back to the page it was on before, or
    /// forward again.
    Web {
        forward: bool,
    },
    /// The person is to look for an agent ([`FromApp::searching`]).
    ///
    /// [`FromApp::searching`]: crate::FromApp::searching
    Search,
    /// Shows the files of the review on show, to go to one of them.
    ReviewMap,
    /// The person is done looking for an agent. The app no longer says that
    /// they are, and does this where the list is still narrowed.
    EndSearch(Option<Box<Do>>),
}

impl From<PhoneIntent> for Do {
    fn from(intent: PhoneIntent) -> Self {
        Do::Core(intent)
    }
}

impl From<Act> for Do {
    fn from(act: Act) -> Self {
        Do::Core(act.into())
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
