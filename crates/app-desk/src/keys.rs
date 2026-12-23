//! Which thing should have the keyboard.
//!
//! What the person does says where the keys go next, and they go there once
//! it is on screen: a chat that is still coming has its field or its
//! question take them when it comes. Nothing that arrives by itself moves
//! the keys from where somebody is typing. They move without being asked
//! only when what had them leaves the screen, to what is in its place, or
//! when nothing has them and the chat's field or question comes.

use app_core::asks::AskField;
use app_core::kit::{ChatId, Cx, KeysTarget, Told};
use app_core::{Body, ByteKey, FieldId, Page};

use crate::place::Place;
use crate::tools::Shows;

/// Where the keys are to go once it is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owed {
    /// What is typed in the middle of the window: the chat's message, the
    /// question its agent asks where there is none, or the New Agent page's.
    Words,
    /// The tab in front if it is typed in (a terminal, a blank page's
    /// address, a review), else the words.
    Front,
    /// The list of agents.
    Agents,
    /// The search of the list of agents.
    Search,
}

#[derive(Debug, Default)]
pub(crate) struct Keys {
    /// With how often the person had moved the keys themselves when it was
    /// owed: once they move them again it is not.
    owed: Option<(Owed, u64)>,
    /// What was typed in the middle of the window when last settled.
    words: Option<KeysTarget>,
    /// The lines of the review were last picked with the arrows, which have
    /// the keys back once a comment on them is done with.
    pub(crate) by_arrows: bool,
    /// Whose setting up was naming this computer when last settled.
    naming: Option<ByteKey>,
}

/// Whether what has the keyboard is nothing somebody types in, as a button
/// they came to by Tab.
pub(crate) fn on_no_field(cx: &Cx<'_>) -> bool {
    matches!(cx.keys().at(), None | Some(KeysTarget::Other))
}

impl Place {
    /// The person did something that says where the keys go.
    pub(crate) fn owe(&mut self, owed: Owed, cx: &Cx<'_>) {
        // Whoever goes on to a chat is done with a list in its place.
        self.alone &= matches!(owed, Owed::Agents | Owed::Search);
        self.keys.owed = Some((owed, cx.keys().moved()));
    }

    /// What `owed` names, while it is on screen.
    fn target(&self, owed: Owed, body: &Body, told: &Told) -> Option<KeysTarget> {
        let profile = || self.front.clone().map(ByteKey);
        match owed {
            Owed::Words if self.list_alone() => None,
            Owed::Words if self.new_agent_shown() => {
                Some(KeysTarget::Field(FieldId::NewAgent(profile()?)))
            }
            Owed::Words => {
                let chat = self.chat_shown().filter(|_| !self.covered())?;
                body.chats.get(chat)?.typed_in(chat, told)
            }
            Owed::Front => match self.tools_shown() {
                Some((chat, tools)) => match tools.front().map(|tab| &tab.shows) {
                    Some(Shows::Terminal(terminal)) => {
                        Some(KeysTarget::Terminal(chat.clone(), *terminal))
                    }
                    Some(Shows::Review) => {
                        let writes = body.chats.get(chat).is_some_and(|at| at.review.writes());
                        Some(match writes {
                            true => KeysTarget::Field(FieldId::ReviewComment(chat.clone())),
                            false => KeysTarget::Review(chat.clone()),
                        })
                    }
                    Some(Shows::Page(page))
                        if body
                            .chats
                            .get(chat)
                            .is_some_and(|at| at.previews.blank(*page)) =>
                    {
                        Some(KeysTarget::Address(chat.clone(), *page))
                    }
                    _ => self.target(Owed::Words, body, told),
                },
                None => self.target(Owed::Words, body, told),
            },
            Owed::Agents => self.sidebar_shown().then_some(KeysTarget::Agents),
            Owed::Search => {
                let settled = self.walk().is_some_and(|walk| walk.settled);
                let profile = profile().filter(|_| self.sidebar_shown() && !settled)?;
                Some(KeysTarget::Field(FieldId::AgentSearch(profile)))
            }
        }
    }

    /// Whether what can have the keyboard is on screen.
    pub(crate) fn shows(&self, target: &KeysTarget, body: &Body, told: &Told) -> bool {
        match target {
            KeysTarget::Field(FieldId::Message(_)) => {
                self.target(Owed::Words, body, told).as_ref() == Some(target)
            }
            KeysTarget::Ask(chat) => self.shows_ask(chat, body, told),
            KeysTarget::Field(FieldId::Ask(chat, ask, field)) => {
                let opened = matches!(
                    field,
                    AskField::Note | AskField::Reply | AskField::QuestionNote(_)
                );
                self.shows_ask(chat, body, told)
                    && (body.chats.get(chat)).is_some_and(|at| at.asks.written_in(chat, ask, told))
                    && (!opened || body.opened_on(chat, ask).contains(field))
            }
            KeysTarget::Field(FieldId::NewAgent(profile)) => {
                let shown = self.new_agent_shown() && !self.list_alone();
                shown && self.front.as_ref() == Some(&profile.0)
            }
            KeysTarget::Field(FieldId::AgentSearch(_)) => {
                self.target(Owed::Search, body, told).as_ref() == Some(target)
            }
            KeysTarget::Terminal(..) | KeysTarget::Field(FieldId::ReviewComment(_)) => {
                self.target(Owed::Front, body, told).as_ref() == Some(target)
            }
            KeysTarget::Review(chat) => self.tools_shown().is_some_and(|(at, tools)| {
                at == chat && tools.front().map(|tab| &tab.shows) == Some(&Shows::Review)
            }),
            KeysTarget::Address(chat, page) | KeysTarget::Page(chat, page) => {
                self.tools_shown().is_some_and(|(at, tools)| {
                    at == chat && tools.front().map(|tab| &tab.shows) == Some(&Shows::Page(*page))
                })
            }
            KeysTarget::Field(FieldId::SshConnectsAs(profile) | FieldId::SshName(profile)) => {
                self.ssh_choices_shown(profile, body)
            }
            KeysTarget::Agents => self.sidebar_shown(),
            // Fields over the window, and what the platform keeps, are the
            // platform's to say are gone.
            KeysTarget::Field(_) | KeysTarget::Other => true,
        }
    }

    /// What this chat's agent asks is on screen.
    fn shows_ask(&self, chat: &ChatId, body: &Body, told: &Told) -> bool {
        let shown =
            self.chat_shown() == Some(chat) && !self.new_agent_shown() && !self.middle_hidden();
        shown && (body.chats.get(chat)).is_some_and(|at| at.shows_ask(chat, told))
    }

    /// The choices for a machine to add over SSH, over Devices in front.
    fn ssh_choices_shown(&self, profile: &ByteKey, body: &Body) -> bool {
        let devices = self.pages(body).contains(&Page::Devices) && self.device_shown().is_none();
        let front = self.front.as_ref() == Some(&profile.0);
        let choosing = body.profiles.get(&profile.0);
        devices && front && choosing.is_some_and(|at| at.devices.choosing())
    }

    pub(crate) fn settle_keys(&mut self, body: &Body, cx: &mut Cx<'_>) {
        let moved = cx.keys().moved();
        let mut owed = self.keys.owed.filter(|(_, then)| *then == moved);
        let at = cx.keys().at().cloned();
        let gone = at.filter(|at| !self.shows(at, body, cx.told()));
        if let Some(gone) = &gone {
            // A terminal that goes leaves the keys to the tab after it.
            let heir = match gone {
                KeysTarget::Terminal(..) | KeysTarget::Address(..) | KeysTarget::Page(..) => {
                    Owed::Front
                }
                KeysTarget::Field(FieldId::ReviewComment(_)) if self.keys.by_arrows => Owed::Front,
                _ => Owed::Words,
            };
            cx.keys_lost();
            match gone {
                // Back from a note to the question it was about.
                KeysTarget::Field(FieldId::Ask(chat, ask, _))
                    if self.shows_ask(chat, body, cx.told())
                        && (body.chats.get(chat)).is_some_and(|at| at.asks.stands(ask)) =>
                {
                    cx.give_keys(KeysTarget::Ask(chat.clone()));
                }
                _ => owed = owed.or(Some((heir, moved))),
            }
        }
        // The name is what there is to type on arriving, and only then is it
        // given the keys: they stay wherever the person puts them after.
        let front = self.front.as_ref().filter(|_| self.setting_up(body));
        let naming = front
            .filter(|front| {
                body.profiles
                    .get(*front)
                    .is_some_and(|at| at.setup.naming())
            })
            .map(|front| ByteKey(front.clone()));
        if naming != self.keys.naming {
            if let Some(profile) = naming.clone() {
                cx.give_keys(KeysTarget::Field(FieldId::SetupName(profile)));
            }
            self.keys.naming = naming;
        }
        let words = self.target(Owed::Words, body, cx.told());
        if words != self.keys.words {
            let nowhere = cx.keys().at().is_none() && cx.keys().wanted().is_none();
            if nowhere && words.is_some() {
                owed = owed.or(Some((Owed::Words, moved)));
            }
            self.keys.words = words;
        }
        let wanted = cx.keys().wanted();
        if wanted.is_some_and(|wanted| !self.shows(&wanted.target, body, cx.told())) {
            cx.withdraw_keys();
        }
        self.keys.owed = owed;
        let Some((owed, _)) = owed else {
            return;
        };
        let Some(target) = self.target(owed, body, cx.told()) else {
            return;
        };
        self.keys.owed = None;
        if cx.keys().at() != Some(&target) {
            cx.give_keys(target);
        }
    }
}
