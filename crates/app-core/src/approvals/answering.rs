//! What the person does about a key that is asked for: which it is, one they
//! paste, whether it is kept, and their answer until it is taken.

use std::collections::BTreeMap;

use wire::StopApprovalsRequest;

use super::asked::{Asked, reads, website};
use super::view::{KeyView, page};
use super::{Answer, Answered, Given, GivenKey, SavesSite, words};
use crate::asks::AsksAct;
use crate::fleet::repository::Repository;
use crate::kit::{ChatId, Cx, Edit, Effect, Failure, Field, Outcome, Told};
use crate::secrets::Typed;
use crate::{AskCard, ChoiceOutcome, Offer, Why};

#[derive(Debug, Default)]
pub(crate) struct Answering {
    /// This app can keep vaults on its device.
    pub(super) guards: bool,
    pub(super) written: Option<Written>,
    sent: Option<Sent>,
    stopping: Option<Outcome<wire::StopApprovalsResponse>>,
}

/// What was entered on a card. It stays as more requests join the card.
#[derive(Default)]
pub(super) struct Written {
    /// The site and the secrets it was entered for.
    place: String,
    /// The secret picked for each slot.
    pub picked: BTreeMap<u32, Vec<u8>>,
    pub typed: BTreeMap<u32, Field>,
    /// Whether to keep it, once the person said.
    pub keeps: Option<bool>,
}

/// Without the keys.
impl std::fmt::Debug for Written {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Written")
    }
}

/// An answer on its way, with the card as it was answered: saving the key
/// that was pasted would make another card of it meanwhile.
#[derive(Debug)]
pub(super) struct Sent {
    ask: String,
    place: String,
    pub card: AskCard,
    pub view: KeyView,
    /// Said to the agent once the answer is taken.
    then: Option<String>,
    came: Came,
}

#[derive(Debug)]
enum Came {
    /// Each pasted key is saved before it is used.
    Saving(Vec<Outcome<wire::SaveSecretResponse>>, Answer),
    Sending(Outcome<wire::AnswerApprovalResponse>),
    /// It counts, or another did first: the card goes as soon as the agent's
    /// host says so to everybody.
    Taken,
    NotTaken(String),
}

fn place(asked: &Asked<'_>) -> String {
    let names = asked
        .slots
        .iter()
        .map(|slot| slot.wanted.name.to_lowercase());
    let site = asked.at.as_ref().map_or("", |at| &at.shown);
    std::iter::once(site.to_owned())
        .chain(names)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The person did not say who they are when asked: nothing more is said.
fn said_no(why: &Failure) -> bool {
    matches!(why, Failure::Refused(why) if why.code() == wire::ErrorCode::Cancelled)
}

/// What an agent works on, as its person calls it.
fn project(chat: &ChatId, told: &Told) -> String {
    let agent = (told.fleet_so_far(&chat.profile)).and_then(|fleet| fleet.agent(&chat.agent));
    let repository = agent.and_then(|agent| {
        let checkout = agent.git().and_then(|git| git.checkout.as_deref());
        Repository::of_checkout(checkout, &agent.folder)
    });
    repository.map(|it| it.name).unwrap_or_default()
}

impl Answering {
    /// The answer to this card, while it is on its way or taken.
    pub(super) fn sending(&self, ask: &str) -> Option<&Sent> {
        let sent = self.sent.as_ref().filter(|sent| sent.ask == ask);
        sent.filter(|sent| !matches!(sent.came, Came::NotTaken(_)))
    }

    /// Why the last answer to this was not taken.
    pub(super) fn failed(&self, asked: &Asked<'_>) -> Option<&str> {
        match self.sent.as_ref() {
            Some(Sent {
                came: Came::NotTaken(why),
                place: of,
                ..
            }) if *of == place(asked) => Some(why),
            _ => None,
        }
    }

    /// Whether a key was pasted and not used.
    pub(crate) fn begun(&self) -> bool {
        let typed = self
            .written
            .iter()
            .flat_map(|written| written.typed.values());
        typed.into_iter().any(|field| !field.words().is_blank())
    }

    pub(crate) fn stopping(&self) -> bool {
        self.stopping.is_some()
    }

    fn entered(&mut self, asked: &Asked<'_>) -> &mut Written {
        let place = place(asked);
        let written = self.written.take().filter(|it| it.place == place);
        self.written.insert(written.unwrap_or_else(|| Written {
            place,
            ..Written::default()
        }))
    }

    pub(crate) fn stop(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        if self.stopping.is_none() {
            let stop = StopApprovalsRequest::default();
            self.stopping = Some(cx.agent(chat).change(stop));
        }
    }

    pub(crate) fn typed(&mut self, chat: &ChatId, slot: u32, edit: Edit, cx: &Cx<'_>) {
        if let Some(asked) = Asked::first(chat, self.guards, cx.told()) {
            let typed = &mut self.entered(&asked).typed;
            if let Some(field) = typed.get_mut(&slot) {
                field.edit(edit);
                self.sent = None;
            }
        }
    }

    /// What is done to the card that stands, none of which answers it.
    pub(crate) fn act(&mut self, chat: &ChatId, act: &AsksAct, cx: &mut Cx<'_>) {
        let opens = {
            let Some(asked) = Asked::first(chat, self.guards, cx.told()) else {
                return;
            };
            match act {
                AsksAct::PickKey { slot, secret, .. } => {
                    let picked = &mut self.entered(&asked).picked;
                    picked.insert(*slot, secret.0.clone());
                    None
                }
                AsksAct::TickKey { .. } => {
                    if let Some((_, on)) = self.tick(&asked) {
                        self.entered(&asked).keeps = Some(!on);
                    }
                    None
                }
                AsksAct::GetKey { slot, .. } => {
                    let slot = asked.slots.get(*slot as usize);
                    let new = slot.and_then(|slot| slot.wanted.new.as_ref());
                    let url = new.map(|new| new.get_it_at.clone());
                    url.filter(|url| page(url).is_some())
                }
                _ => None,
            }
        };
        if let Some(url) = opens {
            cx.effect(Effect::OpenUrl(url));
        }
    }

    /// Why nothing can be allowed yet.
    pub(crate) fn not_yet(&self, chat: &ChatId, told: &Told) -> Option<Why> {
        let asked = Asked::first(chat, self.guards, told)?;
        if asked.loading {
            return Some(Why::Working);
        }
        let mut slots = asked.slots.iter().enumerate();
        slots.find_map(|(at, slot)| match slot.pastes() {
            true => self.pasted(at).is_none().then_some(Why::NotFilledIn),
            false => (self.picked(at, slot).is_none()).then_some(Why::NoKeyChosen),
        })
    }

    fn pasted(&self, at: usize) -> Option<String> {
        let field = self.written.as_ref()?.typed.get(&(at as u32))?;
        let key = field.words().text.trim().to_owned();
        (!key.is_empty()).then_some(key)
    }

    /// Answers the card that stands. `then` is what the person wrote to the
    /// agent in place of allowing it.
    pub(crate) fn answer(
        &mut self,
        chat: &ChatId,
        card: &AskCard,
        outcome: &ChoiceOutcome,
        then: Option<String>,
        cx: &mut Cx<'_>,
    ) {
        let allows = !outcome.refuses();
        if self.sending(&card.key).is_some() || allows && self.not_yet(chat, cx.told()).is_some() {
            return;
        }
        let Some(view) = self
            .view(chat, cx.told(), |_| Offer::Disabled(Why::Working))
            .or(
                // One that can't be shown can still be refused.
                (!allows).then(|| KeyView {
                    lines: Vec::new(),
                    warning: None,
                    slots: Vec::new(),
                    tick: None,
                }),
            )
        else {
            return;
        };
        let Some((saves, answer, place)) = self.written_out(chat, outcome, cx.told()) else {
            return;
        };
        let came = match saves.is_empty() {
            true => Came::Sending(cx.host(&chat.profile, &chat.agent.host).change(answer)),
            false => {
                let save = |typed| cx.profile(&chat.profile).change(typed);
                Came::Saving(saves.into_iter().map(save).collect(), answer)
            }
        };
        self.sent = Some(Sent {
            ask: card.key.clone(),
            place,
            card: card.clone(),
            view,
            then,
            came,
        });
    }

    /// What is to be saved first, and the answer, for the card that stands.
    fn written_out(
        &self,
        chat: &ChatId,
        outcome: &ChoiceOutcome,
        told: &Told,
    ) -> Option<(Vec<Typed>, Answer, String)> {
        let asked = Asked::first(chat, self.guards, told)?;
        let place = place(&asked);
        if outcome.refuses() {
            let requests = asked.requests.iter().map(|request| Answered {
                request_id: request.request_id.clone(),
                allowed: None,
            });
            let answer = Answer {
                requests: requests.collect(),
                ..Answer::default()
            };
            return Some((Vec::new(), answer, place));
        }
        let site = asked.at.as_ref()?;
        let keeps = self.tick(&asked).is_some_and(|(_, on)| on);
        let save_to = told.secrets(&chat.profile).newest();
        let save_to = save_to.and_then(|said| said.save_to.clone());
        let (mut keys, mut names, mut saves) = (Vec::new(), Vec::new(), Vec::new());
        for (at, slot) in asked.slots.iter().enumerate() {
            let Some(fit) = self.picked(at, slot) else {
                let (name, key) = (slot.wanted.name.trim().to_owned(), self.pasted(at)?);
                if keeps && slot.missing() {
                    saves.push(Typed {
                        name: match name.is_empty() {
                            true => site.host.clone(),
                            false => name.clone(),
                        },
                        description: words::saved_for(&project(chat, told)),
                        websites: vec![site.host.clone()],
                        key: Some(key.clone()),
                        vault: save_to.clone(),
                        replaces: slot.lost.map(<[u8]>::to_vec),
                        why: String::new(),
                    });
                }
                keys.push((slot.wanted, GivenKey::Typed { name, key }));
                continue;
            };
            names.push(fit.about.name.clone());
            keys.push((slot.wanted, GivenKey::Saved(fit.held.id.clone())));
        }
        let adds = match &keys[..] {
            [(_, GivenKey::Saved(id))] if keeps && asked.new_site() => Some(SavesSite {
                secret: id.clone(),
                website: site.host.clone(),
            }),
            _ => None,
        };
        let only_reads = *outcome == ChoiceOutcome::AllowKeyToRead;
        let requests = asked.requests.iter();
        let requests = requests.filter(|one| !only_reads || website(one).is_some_and(reads));
        let requests = requests.map(|request| {
            let given = request.secrets.iter().filter_map(|secret| {
                let named = |(wanted, _): &&(&wire::WantedSecret, _)| {
                    super::asked::same(&wanted.name, &secret.name)
                };
                Some(Given {
                    placeholder: secret.placeholder.clone(),
                    key: keys.iter().find(named)?.1.clone(),
                })
            });
            Answered {
                request_id: request.request_id.clone(),
                allowed: Some(given.collect()),
            }
        });
        let answer = Answer {
            requests: requests.collect(),
            saves: adds,
            why: words::allows(&names, &site.shown),
        };
        Some((saves, answer, place))
    }

    pub(crate) fn settle(&mut self, chat: &ChatId, guards: bool, cx: &mut Cx<'_>) {
        self.guards = guards;
        // Whether it stopped is on the agent's row.
        cx.landed(&mut self.stopping);
        self.hear(chat, cx);
        let asked = Asked::first(chat, guards, cx.told());
        for (at, slot) in (0..).zip(asked.iter().flat_map(|asked| &asked.slots)) {
            if let Some(asked) = asked.as_ref().filter(|_| slot.pastes()) {
                // What is typed first belongs to the field that is shown.
                self.entered(asked).typed.entry(at).or_default();
            }
        }
        let now = asked.map(|asked| (asked.key(), place(&asked)));
        let (ask, at) = now.unzip();
        self.written
            .take_if(|written| Some(&written.place) != at.as_ref());
        self.sent.take_if(|sent| match sent.came {
            Came::Saving(..) | Came::Sending(_) => false,
            Came::Taken => Some(&sent.ask) != ask.as_ref(),
            Came::NotTaken(_) => Some(&sent.place) != at.as_ref(),
        });
    }

    fn hear(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let Some(mut sent) = self.sent.take() else {
            return;
        };
        if let Came::Saving(saves, answer) = &mut sent.came {
            let mut wrong = None;
            saves.retain_mut(|save| match cx.heard(save) {
                None => true,
                Some(came) => {
                    wrong = wrong.take().or(came.err());
                    false
                }
            });
            match wrong {
                Some(why) if said_no(&why) => return,
                Some(why) => sent.came = Came::NotTaken(why.to_string()),
                None if saves.is_empty() => {
                    let answer = std::mem::take(answer);
                    let to = cx.host(&chat.profile, &chat.agent.host);
                    sent.came = Came::Sending(to.change(answer));
                }
                None => {}
            }
        } else if let Came::Sending(call) = &mut sent.came
            && let Some(came) = cx.heard(call)
        {
            sent.came = match came {
                Err(why) if said_no(&why) => return,
                Err(Failure::Unsure(_)) => Came::NotTaken(words::UNSURE.to_owned()),
                Err(Failure::Refused(why)) if why.code() == wire::ErrorCode::NotFound => {
                    Came::Taken
                }
                Err(why) => Came::NotTaken(why.to_string()),
                Ok(_) => {
                    if let Some(text) = sent.then.take() {
                        crate::composer::say(chat, text, cx);
                    }
                    Came::Taken
                }
            };
            if matches!(sent.came, Came::Taken) {
                self.written = None;
            }
        }
        self.sent = Some(sent);
    }
}
