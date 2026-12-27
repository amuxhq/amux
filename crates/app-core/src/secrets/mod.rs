//! The keys and passwords a person saves for their agents to ask for: what
//! there is, which of their devices can open them, and saving, replacing and
//! deleting one.
//!
//! - Names, notes and websites are shown without asking the person who they
//!   are. A key never is, not even to them.
//! - A key is typed or pasted here, goes once to the client library, which
//!   locks it before the daemon has it, and is let go of with the form it was
//!   typed in.
//! - Two secrets of one name are both shown. Devices that changed one while
//!   apart each made another, and the person says which goes.
//! - What a device the person removed could open is said for as long as they
//!   have not put a new key in place of each, or deleted it.
//! - Where the daemon keeps none, nothing of any of this shows.
//!
//! `view` is what is shown, in `words`; `once` is what a command says of them
//! too.

pub mod once;
mod view;
mod words;

use once::{about, websites};
pub use view::{OpensRow, SecretRow, SecretSheet, SecretsPage, SheetLine};
use wire::shared_secret::About;
use wire::{ByteKey, SavedSecret, SubscribeSecretsResponse as Said};

use crate::kit::{Cx, Edit, Field, Follow, Outcome, ProfileId, Told, Words};

/// One line of the form a secret is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, uniffi::Enum)]
pub enum SecretLine {
    Name,
    /// It is not shown as it is typed.
    Key,
    Note,
    Websites,
}

/// A secret as its person wrote it, for the client library to lock.
#[derive(Clone, Default, PartialEq)]
pub struct Typed {
    pub name: String,
    pub note: String,
    pub websites: Vec<String>,
    pub key: String,
    /// The vault to lock it to.
    pub vault: Vec<u8>,
    /// The secret this takes the place of.
    pub replaces: Option<Vec<u8>>,
}

/// Without the key, nor what is said of it.
impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typed")
    }
}

/// What a person does about their secrets, each named by its id.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SecretsAct {
    Add,
    /// Another key, note or website in place of what this one has.
    Replace(ByteKey),
    Typed {
        line: SecretLine,
        edit: Edit,
    },
    Save,
    /// Asks first.
    Delete(ByteKey),
    Confirm,
    PutAwaySheet,
    PutAwayTrouble,
}

#[derive(Debug, Default)]
pub struct Secrets {
    sheet: Option<Sheet>,
    /// Those being deleted.
    going: Vec<(Vec<u8>, Outcome<wire::DeleteSecretResponse>)>,
    /// What was not deleted, and why.
    trouble: Option<(String, String)>,
}

/// What is asked over the page, one at a time.
#[derive(Debug)]
enum Sheet {
    Write(Box<Writing>),
    Delete(Vec<u8>),
}

struct Writing {
    /// The one this takes the place of.
    replaces: Option<Vec<u8>>,
    /// What that is called.
    was: String,
    name: Field,
    key: Field,
    note: Field,
    websites: Field,
    sent: Option<Outcome<wire::SaveSecretResponse>>,
    problem: Option<String>,
}

/// Without the key.
impl std::fmt::Debug for Writing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("Writing").field("replaces", &self.replaces)).finish_non_exhaustive()
    }
}

impl Writing {
    /// An empty form, or one with everything of `one` but its key.
    fn of(one: Option<(&SavedSecret, About)>) -> Self {
        let given = |text: &str| {
            let mut field = Field::default();
            field.give(Words::plain(text));
            field
        };
        let (replaces, about) = match one {
            Some((held, about)) => (Some(held.id.clone()), about),
            None => (None, About::default()),
        };
        Self {
            replaces,
            was: about.name.clone(),
            name: given(&about.name),
            key: Field::default(),
            note: given(&about.note),
            websites: given(&about.websites.join(" ")),
            sent: None,
            problem: None,
        }
    }

    fn line(&mut self, line: SecretLine) -> &mut Field {
        match line {
            SecretLine::Name => &mut self.name,
            SecretLine::Key => &mut self.key,
            SecretLine::Note => &mut self.note,
            SecretLine::Websites => &mut self.websites,
        }
    }

    fn filled_in(&self) -> bool {
        !self.name.words().is_blank() && !self.key.words().is_blank()
    }

    fn save(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if self.sent.is_some() || !self.filled_in() {
            return;
        }
        let Some((vault, taken)) = said(profile, cx.told()).and_then(|said| {
            let replaced = self.replaces.as_ref();
            let others = said.secrets.iter();
            let mut others = others.filter(|one| Some(&one.id) != replaced);
            let name = self.name.words().text.trim();
            let taken = others.any(|one| about(one).name.eq_ignore_ascii_case(name));
            Some((said.save_to.clone()?, taken))
        }) else {
            return;
        };
        let name = self.name.words().text.trim().to_owned();
        if taken {
            self.problem = Some(words::taken(&name));
            return;
        }
        let websites = match websites(&self.websites.words().text) {
            Ok(websites) => websites,
            Err(wrong) => {
                self.problem = Some(words::no_website(&wrong));
                return;
            }
        };
        self.problem = None;
        let save = Typed {
            name,
            note: self.note.words().text.trim().to_owned(),
            websites,
            key: self.key.words().text.trim().to_owned(),
            vault,
            replaces: self.replaces.clone(),
        };
        self.sent = Some(cx.profile(profile).change(save));
    }
}

fn said<'a>(profile: &ProfileId, told: &'a Told) -> Option<&'a Said> {
    told.secrets(profile).newest()
}

/// What the secret of this id, as the devices' shared list writes it, says of
/// itself.
pub(crate) fn about_of(profile: &ProfileId, id: &str, told: &Told) -> Option<About> {
    let plain = id.replace('-', "").to_lowercase();
    let hex = |id: &[u8]| -> String { id.iter().map(|byte| format!("{byte:02x}")).collect() };
    let mut secrets = said(profile, told)?.secrets.iter();
    let held = secrets.find(|one| hex(&one.id) == plain)?;
    Some(about(held))
}

/// What nothing opens any more without the device `host`.
pub(crate) fn only_on(profile: &ProfileId, host: &[u8], told: &Told) -> Option<String> {
    once::only_it_opens(said(profile, told)?, host)
}

/// Whether this daemon keeps secrets.
pub fn offered(profile: &ProfileId, told: &Told) -> bool {
    said(profile, told).is_some()
}

impl Secrets {
    pub fn act(&mut self, profile: &ProfileId, act: SecretsAct, cx: &mut Cx<'_>) {
        match act {
            SecretsAct::Add => self.sheet = Some(Sheet::Write(Box::new(Writing::of(None)))),
            SecretsAct::Replace(id) => {
                let secrets = said(profile, cx.told()).map(|said| &said.secrets[..]);
                let mut secrets = secrets.unwrap_or_default().iter();
                if let Some(one) = secrets.find(|one| one.id == id.0) {
                    let writing = Writing::of(Some((one, about(one))));
                    self.sheet = Some(Sheet::Write(Box::new(writing)));
                }
            }
            SecretsAct::Typed { line, edit } => {
                if let Some(Sheet::Write(it)) = &mut self.sheet
                    && it.sent.is_none()
                {
                    it.problem = None;
                    it.line(line).edit(edit);
                }
            }
            SecretsAct::Save => {
                if let Some(Sheet::Write(it)) = &mut self.sheet {
                    it.save(profile, cx);
                }
            }
            SecretsAct::Delete(id) => self.sheet = Some(Sheet::Delete(id.0)),
            SecretsAct::Confirm => {
                if let Some(Sheet::Delete(id)) =
                    self.sheet.take_if(|it| matches!(it, Sheet::Delete(_)))
                {
                    let delete = wire::DeleteSecretRequest {
                        secret_id: id.clone(),
                    };
                    self.going.push((id, cx.profile(profile).change(delete)));
                }
            }
            SecretsAct::PutAwaySheet => self.sheet = None,
            SecretsAct::PutAwayTrouble => self.trouble = None,
        }
    }

    /// `current` is whether this is the profile in front, and `shown` whether
    /// its page is on screen. A form left is a key let go of.
    pub fn settle(&mut self, profile: &ProfileId, current: bool, shown: bool, cx: &mut Cx<'_>) {
        if current {
            cx.follow(Follow::Secrets(profile.clone()));
        }
        if !shown {
            self.sheet = None;
        }
        if let Some(Sheet::Write(it)) = &mut self.sheet
            && let Some(landed) = cx.landed(&mut it.sent)
        {
            match landed {
                Ok(_) => self.sheet = None,
                Err(why) => it.problem = Some(why.to_string()),
            }
        }
        let mut still = Vec::new();
        for (id, mut sent) in std::mem::take(&mut self.going) {
            match cx.heard(&mut sent) {
                None => still.push((id, sent)),
                Some(Ok(_)) => {}
                Some(Err(why)) => {
                    let secrets = said(profile, cx.told()).map(|said| &said.secrets[..]);
                    let mut secrets = secrets.unwrap_or_default().iter();
                    let name = secrets.find(|one| one.id == id).map(about);
                    let name = name.unwrap_or_default().name;
                    self.trouble = Some((words::not_deleted(&name), why.to_string()));
                }
            }
        }
        self.going = still;
    }
}
