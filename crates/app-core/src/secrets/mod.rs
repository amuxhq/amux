//! The keys and passwords a person saves for their agents to ask for: what
//! there is, which of their devices can open them, and saving, replacing and
//! deleting one.
//!
//! - Names, descriptions and websites are shown without asking the person who they
//!   are. A key never is, not even to them.
//! - A key is typed or pasted here, goes once to the client library, which
//!   locks it before the daemon has it, and is let go of with the form it was
//!   typed in.
//! - Two secrets of one name are both shown. Devices that changed one while
//!   apart each made another, and the person says which goes.
//! - A device opens secrets only once the person let it in, from one that
//!   does (`letting`).
//! - What a device the person removed could open is said for as long as they
//!   have not put a new key in place of each, or deleted it.
//! - Where the daemon keeps none, nothing of any of this shows.
//!
//! `view` is what is shown, in `words`; `once` is what a command says of them
//! too.

mod letting;
pub mod once;
mod view;
mod words;

use letting::Letting;
pub(crate) use letting::{allow, opens_here};
use once::{About, about, websites};
pub use view::{OpensRow, SecretRow, SecretSheet, SecretsPage, SheetLine};
use wire::{ByteKey, SavedSecret, SubscribeSecretsResponse as Said};
pub(crate) use words::{COMMANDS, DESCRIPTION as AGENTS_SEE, taken};

use crate::kit::{Cx, Edit, Failure, Field, Follow, Outcome, ProfileId, Told, Words};

/// One line of the form a secret is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, uniffi::Enum)]
pub enum SecretLine {
    Name,
    /// It is not shown as it is typed.
    Key,
    Description,
    Websites,
}

/// A secret as its person wrote it, for the client library to lock.
#[derive(Clone, Default, PartialEq)]
pub struct Typed {
    pub name: String,
    pub description: String,
    pub websites: Vec<String>,
    /// None for the one that the secret this replaces has.
    pub key: Option<String>,
    /// The vault to lock it to, where this app guards none itself. One that
    /// does finds out as it saves which of its own still opens.
    pub vault: Option<Vec<u8>>,
    /// The secret this takes the place of.
    pub replaces: Option<Vec<u8>>,
    /// What the person is asked to allow, where this takes opening a vault.
    pub why: String,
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
    /// Another key, description or website in place of what this one has.
    Replace(ByteKey),
    Typed {
        line: SecretLine,
        edit: Edit,
    },
    Save,
    /// Asks whether this device may open every secret there is.
    AskToLetIn(ByteKey),
    LetIn(ByteKey),
    /// Not to be asked about by itself again.
    NotNow(ByteKey),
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
    letting: Letting,
    /// This app can keep vaults on its device.
    guards: bool,
    /// Its page is on screen.
    shown: bool,
    /// What was not done, and why.
    trouble: Option<(String, String)>,
}

/// What is asked over the page, one at a time.
#[derive(Debug)]
enum Sheet {
    Write(Box<Writing>),
    Delete(Vec<u8>),
    LetIn(Vec<u8>),
}

struct Writing {
    /// The one this takes the place of.
    replaces: Option<Vec<u8>>,
    /// What that says of itself.
    was: About,
    /// This device can go on with its key whatever else changes. Any can where
    /// only the description does.
    keeps_key: bool,
    name: Field,
    key: Field,
    description: Field,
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
    fn of(one: Option<(&SavedSecret, About)>, keeps_key: bool) -> Self {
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
            keeps_key,
            name: given(&about.name),
            key: Field::default(),
            description: given(&about.description),
            websites: given(&about.websites.join(" ")),
            was: about,
            sent: None,
            problem: None,
        }
    }

    fn line(&mut self, line: SecretLine) -> &mut Field {
        match line {
            SecretLine::Name => &mut self.name,
            SecretLine::Key => &mut self.key,
            SecretLine::Description => &mut self.description,
            SecretLine::Websites => &mut self.websites,
        }
    }

    /// Whether the key it has is locked with something else from now on.
    fn moves(&self) -> bool {
        let says = |field: &Field, was: &str| field.words().text.trim() != was;
        says(&self.name, &self.was.name) || says(&self.websites, &self.was.websites.join(" "))
    }

    /// There is nothing to change but what is said of it, which takes no key.
    fn only_describes(&self) -> bool {
        self.replaces.is_some() && self.key.words().is_blank() && !self.moves()
    }

    /// It has a name and a key, or something else to say of the key there is.
    fn filled_in(&self) -> bool {
        let described = self.description.words().text.trim() != self.was.description;
        !self.name.words().is_blank()
            && match self.only_describes() {
                true => described,
                false => !self.key.words().is_blank() || self.keeps_key,
            }
    }

    /// `guards` is whether this app makes a vault where there is none.
    fn save(&mut self, profile: &ProfileId, guards: bool, cx: &mut Cx<'_>) {
        if self.sent.is_some() || !self.filled_in() {
            return;
        }
        if self.only_describes() {
            let description = self.description.words().text.trim().to_owned();
            let secrets = said(profile, cx.told()).map(|said| &said.secrets[..]);
            let mut secrets = secrets.unwrap_or_default().iter();
            let held = secrets.find(|one| Some(&one.id) == self.replaces.as_ref());
            // Another device deleted it meanwhile, and its form goes.
            let Some(SavedSecret { id, secret }) = held.cloned() else {
                return;
            };
            let describes = wire::SaveSecretRequest {
                secret_id: id,
                secret: secret.map(|secret| wire::SharedSecret {
                    description,
                    ..secret
                }),
                replaces: None,
            };
            self.sent = Some(cx.profile(profile).change(describes));
            return;
        }
        let Some((vault, taken)) = said(profile, cx.told()).map(|said| {
            let replaced = self.replaces.as_ref();
            let others = said.secrets.iter();
            let mut others = others.filter(|one| Some(&one.id) != replaced);
            let name = self.name.words().text.trim();
            let taken = others.any(|one| about(one).name.eq_ignore_ascii_case(name));
            (said.save_to.clone(), taken)
        }) else {
            return;
        };
        if vault.is_none() && !guards {
            return;
        }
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
        let key = self.key.words().text.trim().to_owned();
        let save = Typed {
            why: words::changes(&self.was.name),
            name,
            description: self.description.words().text.trim().to_owned(),
            websites,
            key: (!key.is_empty()).then_some(key),
            vault,
            replaces: self.replaces.clone(),
        };
        self.sent = Some(cx.profile(profile).change(save));
    }
}

fn said<'a>(profile: &ProfileId, told: &'a Told) -> Option<&'a Said> {
    told.secrets(profile).newest()
}

/// What nothing opens any more without the device `host`.
pub(crate) fn only_on(profile: &ProfileId, host: &[u8], told: &Told) -> Option<String> {
    once::only_it_opens(said(profile, told)?, host)
}

/// Whether there are any.
pub(crate) fn any(profile: &ProfileId, told: &Told) -> bool {
    said(profile, told).is_some_and(|said| !said.secrets.is_empty())
}

/// Whether this daemon keeps secrets.
pub fn offered(profile: &ProfileId, told: &Told) -> bool {
    said(profile, told).is_some()
}

impl Secrets {
    pub fn act(&mut self, profile: &ProfileId, act: SecretsAct, cx: &mut Cx<'_>) {
        match act {
            SecretsAct::Add => {
                let writing = Writing::of(None, false);
                self.sheet = Some(Sheet::Write(Box::new(writing)));
            }
            SecretsAct::Replace(id) => {
                let secrets = said(profile, cx.told()).map(|said| &said.secrets[..]);
                let mut secrets = secrets.unwrap_or_default().iter();
                if let Some(one) = secrets.find(|one| one.id == id.0) {
                    let keeps_key = self.guards && letting::opens_here(profile, &id.0, cx.told());
                    let writing = Writing::of(Some((one, about(one))), keeps_key);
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
                    it.save(profile, self.guards, cx);
                }
            }
            SecretsAct::AskToLetIn(host) => self.sheet = Some(Sheet::LetIn(host.0)),
            SecretsAct::LetIn(host) => {
                self.sheet = None;
                self.letting.let_in(profile, &host.0, cx);
            }
            SecretsAct::NotNow(host) => {
                self.sheet = None;
                self.letting.not_now(profile, host.0, cx);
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

    /// `guards` is whether this app can keep vaults on its device, `current`
    /// whether this is the profile in front, and `shown` whether its page is on
    /// screen. A form left is a key let go of.
    pub fn settle(
        &mut self,
        profile: &ProfileId,
        guards: bool,
        current: bool,
        shown: bool,
        cx: &mut Cx<'_>,
    ) {
        if current {
            cx.follow(Follow::Secrets(profile.clone()));
        }
        if guards && let Some(trouble) = self.letting.settle(profile, cx) {
            self.trouble = Some(trouble);
        }
        (self.guards, self.shown) = (guards, shown);
        if !shown {
            self.sheet = None;
        }
        if let Some(Sheet::Write(it)) = &mut self.sheet
            && let Some(landed) = cx.landed(&mut it.sent)
        {
            match landed {
                Ok(_) => self.sheet = None,
                // They were asked to allow it, and said no.
                Err(Failure::Refused(why)) if why.code() == wire::ErrorCode::Cancelled => {}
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
