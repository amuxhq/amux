//! A text amux keeps for sandboxes, open to be changed: a file of a
//! repository, what the person tells every agent, or what a skill says.

use wire::shared_file_name::Name;

use super::words;
use crate::kit::{Asked, Cx, Edit, Failure, Field, Outcome, ProfileId, Words};

/// Which text. None of a computer's own files is ever one.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SharedText {
    File {
        repository: String,
        path: String,
    },
    Instructions,
    /// A skill by its name: what its `SKILL.md` says, or all of it where it
    /// is taken away.
    Skill(String),
}

impl SharedText {
    fn named(&self, path: &str) -> Option<wire::SharedFileName> {
        let name = match self {
            Self::File { repository, path } => Name::File(wire::RepositoryFile {
                repository: repository.clone(),
                path: path.clone(),
            }),
            Self::Instructions => Name::Instructions(wire::Instructions {}),
            Self::Skill(skill) => Name::Skill(wire::SkillFile {
                skill: skill.clone(),
                path: path.to_owned(),
            }),
        };
        Some(wire::SharedFileName { name: Some(name) })
    }

    pub(super) fn read(&self) -> wire::ReadSharedFileRequest {
        wire::ReadSharedFileRequest {
            name: self.named("SKILL.md"),
        }
    }

    pub(super) fn forget(&self) -> wire::ForgetSharedFileRequest {
        wire::ForgetSharedFileRequest {
            name: self.named(""),
        }
    }

    /// What it goes by where it is said to stay or go.
    pub(super) fn called(&self) -> String {
        match self {
            Self::File { path, .. } => path.clone(),
            Self::Instructions => "Your instructions".to_owned(),
            Self::Skill(name) => name.clone(),
        }
    }

    pub(super) fn title(&self) -> String {
        match self {
            Self::File { repository, path } => {
                format!("{}’s {path}", words::repository(repository))
            }
            of => of.called(),
        }
    }

    /// Where it goes, and what it leaves alone.
    pub(super) fn about(&self) -> String {
        match self {
            Self::File { repository, .. } => words::of_its_sandboxes(repository),
            _ => words::EVERY_NEW_ONE.to_owned(),
        }
    }

    /// Its keys are dots but where the person writes.
    pub(super) fn holds_keys(&self) -> bool {
        matches!(self, Self::File { .. })
    }
}

/// Part of a text, in UTF-16 units, as a phone's own fields count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct KeyPlace {
    pub start: u32,
    pub end: u32,
}

/// Where the keys in `text` are, in order, each within one line: for a field
/// that shows one only on the line the person is on.
#[uniffi::export]
pub fn keys_in(text: String) -> Vec<KeyPlace> {
    let (mut at, mut units) = (0, 0);
    let mut unit = |byte: usize| {
        units += text[at..byte].encode_utf16().count() as u32;
        at = byte;
        units
    };
    let keys = super::keys(&text).into_iter();
    keys.map(|key| KeyPlace {
        start: unit(key.start),
        end: unit(key.end),
    })
    .collect()
}

/// What came of asking for one: its text, and whether it may be run.
type Read = Result<(String, bool), String>;

pub(super) fn read(came: Result<wire::ReadSharedFileResponse, Failure>) -> Read {
    match came {
        Ok(file) => match String::from_utf8(file.contents) {
            Ok(text) => Ok((text, file.executable)),
            Err(_) => Err(words::NOT_TEXT.to_owned()),
        },
        // Nobody has written it yet.
        Err(Failure::Refused(error)) if error.code() == wire::ErrorCode::NotFound => {
            Ok(Default::default())
        }
        Err(why) => Err(why.to_string()),
    }
}

pub(super) struct Writing {
    pub(super) of: SharedText,
    asked: Option<Asked<wire::ReadSharedFileResponse>>,
    was: Option<Read>,
    pub(super) typed: Field,
    /// What was sent to be kept, until it is.
    saving: Option<(String, Saving)>,
    failed: Option<String>,
}

enum Saving {
    Kept(Outcome<wire::SaveSharedFileResponse>),
    /// Nothing was left of it.
    Gone(Outcome<wire::ForgetSharedFileResponse>),
}

/// Without what is in it.
impl std::fmt::Debug for Writing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writing")
            .field("of", &self.of)
            .finish_non_exhaustive()
    }
}

impl Writing {
    pub(super) fn begin(profile: &ProfileId, of: SharedText, cx: &mut Cx<'_>) -> Self {
        let mut it = Self::new(of);
        it.reads(profile, cx);
        it
    }

    pub(super) fn new(of: SharedText) -> Self {
        Self {
            asked: None,
            of,
            was: None,
            typed: Field::default(),
            saving: None,
            failed: None,
        }
    }

    /// Asks how it stands now, which goes over nothing the person wrote.
    pub(super) fn reads(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        self.asked = Some(cx.profile(profile).ask(self.of.read()));
    }

    /// It is no longer as it was read.
    pub(super) fn is_changed(&self) -> bool {
        let was = self.was.as_ref().and_then(|was| was.as_ref().ok());
        was.is_some_and(|(was, _)| *was != self.typed.words().text)
    }

    /// Lets go of what the person wrote.
    pub(super) fn undo(&mut self) {
        if let Some(Ok((was, _))) = &self.was {
            self.typed.give(Words::plain(was.clone()));
            self.failed = None;
        }
    }

    /// It is there to be changed.
    pub(super) fn is_open(&self) -> bool {
        self.is_read() && self.saving.is_none()
    }

    pub(super) fn is_read(&self) -> bool {
        matches!(self.was, Some(Ok(_)))
    }

    pub(super) fn is_loading(&self) -> bool {
        self.was.is_none()
    }

    pub(super) fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    pub(super) fn problem(&self) -> Option<String> {
        let unread = self.was.as_ref().and_then(|was| was.as_ref().err());
        unread.or(self.failed.as_ref()).cloned()
    }

    pub(super) fn typed(&mut self, edit: Edit) {
        self.typed.edit(edit);
    }

    /// Whether there is nothing to wait for: what is there is as it was.
    pub(super) fn save(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> bool {
        let Some(Ok((was, executable))) = self.was.as_ref().filter(|_| self.is_open()) else {
            return false;
        };
        let text = &self.typed.words().text;
        if text == was {
            return true;
        }
        let to = cx.profile(profile);
        let sent = match self.of {
            SharedText::Instructions if text.trim().is_empty() => {
                Saving::Gone(to.change(self.of.forget()))
            }
            _ => Saving::Kept(to.change(wire::SaveSharedFileRequest {
                name: self.of.named("SKILL.md"),
                contents: text.clone().into_bytes(),
                executable: *executable,
            })),
        };
        self.saving = Some((text.clone(), sent));
        self.failed = None;
        false
    }

    /// Whether it was kept.
    pub(super) fn settle(&mut self, cx: &mut Cx<'_>) -> bool {
        if let Some(came) = cx.landed(&mut self.asked) {
            let is_changed = self.is_changed();
            match read(came) {
                Err(why) if self.is_read() => {
                    self.failed = Some(why);
                }
                now => self.was = Some(now),
            }
            // The caret stays where it is in a text that says the same.
            if !is_changed && self.is_changed() {
                self.undo();
            }
        }
        let came = match &mut self.saving {
            None => None,
            Some((_, Saving::Kept(sent))) => cx.heard(sent).map(|came| came.map(drop)),
            Some((_, Saving::Gone(sent))) => cx.heard(sent).map(|came| came.map(drop)),
        };
        match came {
            None => false,
            Some(Ok(())) => {
                if let (Some((text, _)), Some(Ok((was, _)))) = (self.saving.take(), &mut self.was) {
                    *was = text;
                }
                true
            }
            Some(Err(why)) => {
                self.saving = None;
                self.failed = Some(why.to_string());
                false
            }
        }
    }
}
