//! The asks other devices make of a profile here, and the answers to them.

use std::collections::BTreeMap;

use ui_view::{PairEnd, pairing_digits};
use wire::{AnswerAskResponse, ByteKey, WaitingAsk, answer_ask_request};

use super::asking::others;
use super::view::{AskFailed, AskView, offer};
use super::{DevicesAct, end_of};
use crate::Offer;
use crate::body::News;
use crate::kit::{Cx, Outcome, ProfileId, Told};

#[derive(Debug, Default)]
pub(super) struct Asked {
    answering: Vec<Answering>,
    /// The person's choice about the others, by the ask's token.
    others: BTreeMap<Vec<u8>, bool>,
    failed: Vec<AskFailed>,
}

#[derive(Debug)]
struct Answering {
    token: Vec<u8>,
    host: Vec<u8>,
    name: String,
    yes: bool,
    call: Outcome<AnswerAskResponse>,
}

/// The asks waiting in this profile.
pub(super) fn waiting<'a>(
    profile: &'a ProfileId,
    told: &'a Told,
) -> impl Iterator<Item = &'a WaitingAsk> {
    let asks = told.pairing_asks().newest();
    let asks = asks.into_iter().flat_map(|told| told.asks.iter());
    asks.filter(move |ask| ask.profile_id == *profile)
}

impl Asked {
    /// Only a yes pairs, and the first answer counts: one under way, or a
    /// yes somebody said elsewhere, takes no other.
    pub fn answer(
        &mut self,
        profile: &ProfileId,
        token: Vec<u8>,
        answer: answer_ask_request::Answer,
        cx: &mut Cx<'_>,
    ) {
        if self.answering.iter().any(|one| one.token == token) {
            return;
        }
        let Some(ask) = waiting(profile, cx.told()).find(|ask| ask.token == token) else {
            return;
        };
        if ask.answered {
            return;
        }
        let peer = ask.peer.clone().unwrap_or_default();
        let yes = matches!(answer, answer_ask_request::Answer::Pair(_));
        let answer = match answer {
            answer_ask_request::Answer::Pair(_) => {
                answer_ask_request::Answer::Pair(wire::PairYes {
                    introduce: self.introduces(ask),
                })
            }
            no => no,
        };
        let request = wire::AnswerAskRequest {
            profile_id: profile.clone(),
            token: token.clone(),
            answer: Some(answer),
        };
        self.answering.push(Answering {
            token,
            host: peer.host_id,
            name: peer.name,
            yes,
            call: cx.installation().change(request),
        });
    }

    pub fn others(&mut self, token: Vec<u8>, on: bool) {
        self.others.insert(token, on);
    }

    fn introduces(&self, ask: &WaitingAsk) -> bool {
        let offered = ask.others.as_ref();
        let named = offered.is_some_and(|others| !others.names.is_empty());
        let on = offered.is_some_and(|others| others.on);
        named && *self.others.get(&ask.token).unwrap_or(&on)
    }

    pub fn put_away_failed(&mut self) {
        self.failed.clear();
    }

    /// Whether an answer from here to this ask is on its way.
    pub fn answering(&self, token: &[u8]) -> bool {
        self.answering.iter().any(|one| one.token == token)
    }

    pub fn settle(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> Vec<News> {
        let mut news = Vec::new();
        let mut i = 0;
        while i < self.answering.len() {
            let Some(landed) = cx.heard(&mut self.answering[i].call) else {
                i += 1;
                continue;
            };
            let one = self.answering.remove(i);
            match landed {
                Ok(_) if one.yes => news.push(News::Paired {
                    profile: profile.clone(),
                    host: one.host,
                }),
                Err(failure) if one.yes => self.failed.push(AskFailed {
                    name: one.name,
                    why: end_of(failure),
                    put_away: offer(DevicesAct::PutAwayAskFailed, profile),
                }),
                // A no that did not arrive leaves the ask to be answered
                // again, or to end by itself.
                _ => {}
            }
        }
        let told = cx.told();
        let tokens: Vec<Vec<u8>> = waiting(profile, told)
            .map(|ask| ask.token.clone())
            .collect();
        self.others.retain(|token, _| tokens.contains(token));
        news
    }

    pub fn failed(&self) -> &[AskFailed] {
        &self.failed
    }

    pub fn view(&self, ask: &WaitingAsk, other_profile: Option<String>) -> AskView {
        let profile = &ask.profile_id;
        let token = ByteKey(ask.token.clone());
        let peer = ask.peer.clone().unwrap_or_default();
        let open = !ask.answered && !self.answering(&ask.token);
        let answer = |act| match open {
            true => offer(act, profile),
            false => Offer::Hidden,
        };
        AskView {
            token: token.clone(),
            profile: ByteKey(profile.clone()),
            other_profile,
            platform: peer.platform(),
            name: peer.name,
            number: pairing_digits(ask.number),
            others: others(ask.others.as_ref(), self.introduces(ask), |on| {
                answer(DevicesAct::AnswerOthers {
                    token: token.clone(),
                    on,
                })
            }),
            waiting: ask.answered,
            yes: answer(DevicesAct::Answer {
                token: token.clone(),
                yes: true,
            }),
            no: answer(DevicesAct::Answer {
                token: token.clone(),
                yes: false,
            }),
            ignore: answer(DevicesAct::IgnoreAsker(token)),
        }
    }
}

/// How the question a device asked here ended, once it no longer waits.
pub(super) fn ended(asked: &Asked, name: &str, paired: bool) -> Option<PairEnd> {
    let failed = asked.failed.iter().find(|one| one.name == name);
    match (paired, failed) {
        (true, _) => None,
        (false, Some(failed)) => Some(failed.why.clone()),
        (false, None) => Some(PairEnd::Withdrawn),
    }
}
