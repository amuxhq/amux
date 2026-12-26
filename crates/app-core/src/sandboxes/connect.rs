//! Connecting an account or a server sandboxes are to run on.
//!
//! A key is made on the provider's own page, which opens by itself, and is
//! copied there. As the person comes back it is taken from the clipboard and
//! tried: they have nothing to paste. Where a client cannot read the
//! clipboard they paste it in the field.

use wire::connect_sandbox_provider_request::Step;
use wire::connect_sandbox_provider_response::Event;
use wire::{ConnectSandboxProviderRequest as Say, SandboxProviderKind};

use super::ProviderKind;
use crate::kit::{Cx, Edit, Effect, Failure, Field, ProfileId, Talking, Words};

pub(super) struct Connecting {
    pub(super) to: To,
    talk: Option<Talking<Say>>,
    pub(super) key: Field,
    pub(super) page: Option<String>,
    pub(super) stage: Stage,
    /// The person went to make a key, and is not back.
    away: bool,
    /// The clipboard as it was last taken for a key: one refused is not
    /// tried again each time they come back.
    tried: Option<String>,
}

/// Without the key.
impl std::fmt::Debug for Connecting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("Connecting").field("to", &self.to))
            .field("stage", &self.stage)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum To {
    Account(ProviderKind),
    /// A paired device, by its id.
    Server(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Opening,
    /// For a key.
    Waiting,
    Checking,
    Refused(String),
    /// It ended, in somebody's words. It can be begun again.
    Failed(String),
}

impl Connecting {
    pub(super) fn begin(profile: &ProfileId, to: To, cx: &mut Cx<'_>) -> Self {
        let (step, stage) = match &to {
            To::Account(kind) => {
                let kind: SandboxProviderKind = kind.wire();
                (Step::Kind(kind as i32), Stage::Opening)
            }
            To::Server(host) => (Step::ServerHostId(host.clone()), Stage::Checking),
        };
        let first = Say { step: Some(step) };
        Self {
            talk: Some(cx.profile(profile).converse(first)),
            to,
            key: Field::default(),
            page: None,
            stage,
            away: false,
            tried: None,
        }
    }

    pub(super) fn typed(&mut self, edit: Edit) {
        self.key.edit(edit);
    }

    pub(super) fn waits(&self) -> bool {
        matches!(self.stage, Stage::Waiting | Stage::Refused(_)) && self.talk.is_some()
    }

    pub(super) fn copied(&mut self, text: &str, cx: &mut Cx<'_>) {
        let To::Account(kind) = self.to else {
            return;
        };
        let text = text.trim();
        if self.waits() && kind.is_key(text) && self.tried.as_deref() != Some(text) {
            self.key.give(Words::plain(text));
            self.send(cx);
        }
    }

    pub(super) fn send(&mut self, cx: &mut Cx<'_>) {
        let key = self.key.words().text.trim().to_owned();
        if key.is_empty() || !self.waits() {
            return;
        }
        if let Some(talk) = &mut self.talk {
            let step = Some(Step::Key(key.clone()));
            cx.say(talk, Say { step });
            self.tried = Some(key);
            self.stage = Stage::Checking;
        }
    }

    pub(super) fn open_page(&mut self, cx: &mut Cx<'_>) {
        if let Some(page) = &self.page {
            cx.effect(Effect::OpenUrl(page.clone()));
        }
    }

    /// The provider's id, once it is connected.
    pub(super) fn settle(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> Option<Vec<u8>> {
        let active = cx.facts().active && cx.facts().foreground;
        if !active {
            self.away = true;
        } else if std::mem::take(&mut self.away) && self.waits() {
            cx.effect(Effect::ReadClipboard {
                profile: wire::ByteKey(profile.clone()),
            });
        }
        let talk = self.talk.as_mut()?;
        while let Some(said) = cx.next_of(talk) {
            match said.event {
                Some(Event::KeyPage(page)) => {
                    if self.page.is_none() {
                        cx.effect(Effect::OpenUrl(page.clone()));
                    }
                    self.page = Some(page);
                    self.stage = Stage::Waiting;
                }
                Some(Event::ProviderId(id)) => {
                    self.key.clear();
                    return Some(id);
                }
                Some(Event::Refused(words)) => {
                    self.key.clear();
                    self.stage = Stage::Refused(words);
                }
                None => {}
            }
        }
        if let Some(why) = cx.ended_of(talk) {
            self.talk = None;
            self.key.clear();
            self.stage = Stage::Failed(ended(why));
        }
        None
    }
}

/// Why a stream stopped before it was done.
pub(super) fn ended(why: Option<Failure>) -> String {
    match why {
        Some(why) => why.to_string(),
        None => "It stopped before it was done.".to_owned(),
    }
}
