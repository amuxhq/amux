use app_core::card::CardAct;
use app_core::feed::FeedAct;
use app_core::files::{FileAct, FilesAct};
use app_core::kit::KeysTarget;
use app_core::review::ReviewAct;
use app_core::terminals::TerminalsAct;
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
    /// The app is to put up what the person picks one of those from, over the
    /// message's box, and says so while it is up ([`FromApp::attaching`]).
    ///
    /// [`FromApp::attaching`]: crate::FromApp::attaching
    Attach(FieldId),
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
    /// What is on the clipboard is typed where the page has the app's
    /// keyboard ([`Hosts::Keys`](crate::Hosts::Keys)).
    Paste,
    /// The keyboard has come to this, or gone from everywhere: the core is told.
    KeysAt(Option<KeysTarget>),
    /// The person is to look for an agent ([`FromApp::searching`]).
    ///
    /// [`FromApp::searching`]: crate::FromApp::searching
    Search,
    /// The person is done looking for an agent. The app no longer says that
    /// they are, and does this where the list is still narrowed.
    EndSearch(Option<Box<Do>>),
}

impl Do {
    /// Whether what is half written is to be taken as it is first: the person
    /// pressed something, and what that does may go by the words in a field.
    /// A page says some things with nothing pressed, as while an answer runs
    /// on, and a word being put together is left alone by those.
    pub fn finishes_words(&self) -> bool {
        let Do::Core(PhoneIntent::Act(act)) = self else {
            return matches!(self, Do::Core(_));
        };
        !matches!(
            act,
            Act::Feed(
                _,
                FeedAct::Reading { .. }
                    | FeedAct::Shows { .. }
                    | FeedAct::Older
                    | FeedAct::Fetch(_)
            ) | Act::Card(_, CardAct::GoneOn)
                | Act::Review(_, ReviewAct::Reading { .. } | ReviewAct::Passing(_))
                | Act::Files(_, FilesAct::File(_, FileAct::At(_)))
                | Act::Terminals(
                    _,
                    TerminalsAct::Sized { .. }
                        | TerminalsAct::Appearance { .. }
                        | TerminalsAct::Focus { .. }
                )
        )
    }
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

#[cfg(test)]
mod tests {
    use app_core::AgentKey;
    use app_core::kit::ChatId;

    use super::*;

    #[test]
    fn saving_a_comment_takes_its_last_word_and_reading_on_leaves_it_be() {
        let chat = ChatId {
            profile: vec![1],
            agent: AgentKey {
                host: vec![2],
                agent: vec![3],
            },
        };
        let review = |act| Do::from(Act::Review(chat.clone(), act)).finishes_words();
        assert!(review(ReviewAct::Save));
        assert!(!review(ReviewAct::Passing("a row".to_owned())));
    }
}
