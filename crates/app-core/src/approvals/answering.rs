//! What the person does about a key that is asked for: which it is, one they
//! paste, whether it is kept, and their answer until it is taken.

use std::collections::{BTreeMap, BTreeSet};

use wire::StopApprovalsRequest;

use super::asked::{Asked, Saved, Slot, alike, reads, website};
use super::view::{KeyView, page};
use super::{Answer, Answered, Given, GivenKey, SavesSite, words};
use crate::asks::AsksAct;
use crate::kit::{ChatId, Cx, Edit, Effect, Failure, Field, Outcome, Told, Words};
use crate::secrets::{SecretLine, Typed};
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
    /// The site and the secrets it was entered for, or the command.
    place: String,
    /// The secret picked for each slot.
    pub picked: BTreeMap<u32, Vec<u8>>,
    /// The slots that any saved one is chosen for.
    pub choosing: BTreeSet<u32>,
    pub typed: BTreeMap<(u32, SecretLine), Field>,
    /// Whether to keep it, once the person said.
    pub keeps: Option<bool>,
}

/// An answer to a card, and the pasted keys that are saved before it goes, by
/// their place on the card.
struct Answers {
    saves: Vec<(u32, Typed)>,
    answer: Answer,
    /// The card it is for.
    place: String,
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
    /// Each pasted key is saved before it is used, with the slot it is for.
    Saving(Vec<(u32, Outcome<wire::SaveSecretResponse>)>, Answer),
    Sending(Outcome<wire::AnswerApprovalResponse>),
    /// It counts, or another did first: the card goes as soon as the agent's
    /// host says so to everybody.
    Taken,
    NotTaken(String),
}

fn place(asked: &Asked<'_>) -> String {
    if asked.command().is_some() {
        return asked.key();
    }
    let names = asked
        .slots
        .iter()
        .map(|slot| format!("{} {}", slot.wanted.new.is_some(), slot.wanted.name));
    let site = asked.site().map_or("", |at| &at.shown);
    std::iter::once(site.to_owned())
        .chain(names)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The person did not say who they are when asked: nothing more is said.
fn said_no(why: &Failure) -> bool {
    matches!(why, Failure::Refused(why) if why.code() == wire::ErrorCode::Cancelled)
}

/// What a key is to be, as the card stands.
pub(super) enum Comes<'a> {
    /// The key of this saved one.
    Saved(&'a Saved<'a>),
    /// Of a saved one, and the person has not said which.
    Unchosen,
    /// What the person pastes.
    Pasted,
}

impl Answering {
    /// The answer to this card, while it is on its way or taken.
    pub(super) fn sending(&self, ask: &str) -> Option<&Sent> {
        let sent = self.sent.as_ref().filter(|sent| sent.ask == ask);
        sent.filter(|sent| !matches!(sent.came, Came::NotTaken(_)))
    }

    /// Whether an answer is on its way.
    pub(crate) fn under_way(&self) -> bool {
        let came = self.sent.as_ref().map(|sent| &sent.came);
        matches!(came, Some(Came::Saving(..) | Came::Sending(_)))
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
        let mut typed = self.written.iter().flat_map(|written| &written.typed);
        typed.any(|((_, line), field)| *line == SecretLine::Key && !field.words().is_blank())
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

    pub(crate) fn typed(&mut self, chat: &ChatId, at: (u32, SecretLine), edit: Edit, cx: &Cx<'_>) {
        if let Some(asked) = Asked::first(chat, self.guards, cx.told()) {
            let typed = &mut self.entered(&asked).typed;
            if let Some(field) = typed.get_mut(&at) {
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
                AsksAct::ChooseKey { slot, .. } => {
                    let written = self.entered(&asked);
                    written.picked.remove(slot);
                    if !written.choosing.remove(slot) {
                        written.choosing.insert(*slot);
                    }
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
        let saves = self.saves(&asked);
        let mut slots = (0..).zip(&asked.slots);
        slots.find_map(|(at, slot)| match self.comes(at, slot) {
            Comes::Saved(_) => None,
            Comes::Unchosen => Some(Why::NoKeyChosen),
            Comes::Pasted if self.written(at, SecretLine::Key).is_empty() => Some(Why::NotFilledIn),
            Comes::Pasted if saves && slot.is_missing() => {
                let name = self.written(at, SecretLine::Name);
                (name.is_empty() || asked.is_taken(&name, slot)).then_some(Why::NotFilledIn)
            }
            Comes::Pasted => None,
        })
    }

    /// Whether what is pasted is kept.
    pub(super) fn saves(&self, asked: &Asked<'_>) -> bool {
        self.any_missing(asked) && self.tick(asked).is_some_and(|(_, on)| on)
    }

    /// The saved one of exactly the name that is asked for is used unless the
    /// person picks another. Of two they say which, and nothing else is ever
    /// chosen before they do.
    pub(super) fn comes<'a>(&self, at: u32, slot: &'a Slot<'a>) -> Comes<'a> {
        let written = self.written.as_ref();
        let picked = written.and_then(|written| written.picked.get(&at));
        if let Some(picked) = picked {
            let picked = slot.here.iter().find(|one| one.held.id == *picked);
            return picked.map_or(Comes::Unchosen, Comes::Saved);
        }
        match (slot.named, slot.elsewhere.is_empty()) {
            (1, true) => Comes::Saved(&slot.here[0]),
            (0, _) if !self.is_choosing(at) => Comes::Pasted,
            _ => Comes::Unchosen,
        }
    }

    pub(super) fn is_choosing(&self, at: u32) -> bool {
        let written = self.written.as_ref();
        written.is_some_and(|written| written.choosing.contains(&at))
    }

    /// What is written in a line of what is pasted.
    fn written(&self, at: u32, line: SecretLine) -> String {
        let written = self.written.as_ref();
        let field = written.and_then(|written| written.typed.get(&(at, line)));
        field.map_or_else(String::new, |field| field.words().text.trim().to_owned())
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
                    script: None,
                    slots: Vec::new(),
                    tick: None,
                }),
            )
        else {
            return;
        };
        let Some(answers) = self.written_out(chat, outcome, cx.told()) else {
            return;
        };
        let Answers {
            saves,
            answer,
            place,
        } = answers;
        let came = match saves.is_empty() {
            true => Came::Sending(cx.host(&chat.profile, &chat.agent.host).change(answer)),
            false => {
                let save = |(at, typed)| (at, cx.profile(&chat.profile).change(typed));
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
    fn written_out(&self, chat: &ChatId, outcome: &ChoiceOutcome, told: &Told) -> Option<Answers> {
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
            return Some(Answers {
                saves: Vec::new(),
                answer,
                place,
            });
        }
        let site = asked.site();
        let to = asked.to.as_ref()?;
        let keeps = self.tick(&asked).is_some_and(|(_, on)| on);
        let save_to = told.secrets(&chat.profile).newest();
        let save_to = save_to.and_then(|said| said.save_to.clone());
        let (mut keys, mut names, mut saves) = (Vec::new(), Vec::new(), Vec::new());
        for (at, slot) in (0..).zip(&asked.slots) {
            match self.comes(at, slot) {
                Comes::Saved(one) => {
                    names.push(one.about.name.clone());
                    keys.push((slot.wanted, GivenKey::Saved(one.held.id.clone())));
                }
                Comes::Unchosen => return None,
                Comes::Pasted => {
                    let key = self.written(at, SecretLine::Key);
                    let kept = keeps && slot.is_missing();
                    let (name, description) = match kept {
                        true => (
                            self.written(at, SecretLine::Name),
                            self.written(at, SecretLine::Description),
                        ),
                        false => (slot.wanted.name.clone(), slot.wanted.description.clone()),
                    };
                    if kept {
                        let typed = Typed {
                            name: name.clone(),
                            description: description.clone(),
                            websites: site.iter().map(|site| site.host.clone()).collect(),
                            key: Some(key.clone()),
                            vault: save_to.clone(),
                            replaces: slot.lost.map(<[u8]>::to_vec),
                            why: String::new(),
                        };
                        saves.push((at, typed));
                    }
                    let typed = GivenKey::Typed {
                        name,
                        description,
                        key,
                        saved: kept || !slot.is_missing(),
                    };
                    keys.push((slot.wanted, typed));
                }
            }
        }
        let adds = match &keys[..] {
            [(_, GivenKey::Saved(id))] if keeps && self.new_site(&asked) => {
                site.map(|site| SavesSite {
                    secret: id.clone(),
                    website: site.host.clone(),
                })
            }
            _ => None,
        };
        let only_reads = *outcome == ChoiceOutcome::AllowKeyToRead;
        let requests = asked.requests.iter();
        let requests = requests.filter(|one| !only_reads || website(one).is_some_and(reads));
        let requests = requests.map(|request| {
            let given = request.secrets.iter().filter_map(|secret| {
                let is_it = |(wanted, _): &&(&wire::WantedSecret, _)| alike(wanted, secret);
                Some(Given {
                    placeholder: secret.placeholder.clone(),
                    key: keys.iter().find(is_it)?.1.clone(),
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
            why: words::allows(&names, to),
        };
        Some(Answers {
            saves,
            answer,
            place,
        })
    }

    pub(crate) fn settle(&mut self, chat: &ChatId, guards: bool, cx: &mut Cx<'_>) {
        self.guards = guards;
        // Whether it stopped is on the agent's row.
        cx.landed(&mut self.stopping);
        self.hear(chat, cx);
        let asked = Asked::first(chat, guards, cx.told());
        for (at, slot) in (0..).zip(asked.iter().flat_map(|asked| &asked.slots)) {
            if let Some(asked) = &asked {
                // What is typed first belongs to the field that is shown.
                let typed = &mut self.entered(asked).typed;
                typed.entry((at, SecretLine::Key)).or_default();
                let suggested = [
                    (SecretLine::Name, &slot.wanted.name),
                    (SecretLine::Description, &slot.wanted.description),
                ];
                for (line, words) in suggested {
                    typed.entry((at, line)).or_insert_with(|| {
                        let mut field = Field::default();
                        field.give(Words::plain(words.trim()));
                        field
                    });
                }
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
            let written = &mut self.written;
            saves.retain_mut(|(at, save)| match cx.heard(save) {
                None => true,
                Some(Ok(saved)) => {
                    // Should the answer not arrive, the next one gives what is
                    // saved by then.
                    if let Some(written) = written {
                        written.picked.insert(*at, saved.secret_id);
                        written.choosing.insert(*at);
                    }
                    false
                }
                Some(Err(why)) => {
                    wrong.get_or_insert(why);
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
