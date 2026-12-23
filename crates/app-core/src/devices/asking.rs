//! Asking another device to pair: it answers, both people compare a number,
//! and each says whether it matches.

use wire::ask_to_pair_request::Of;
use wire::ask_to_pair_response::News as Said;
use wire::{AnswerAskResponse, AskToPairResponse, PairCompare, answer_ask_request};

use super::view::{Others, PairingStage, PairingView, offer};
use super::{DevicesAct, end_of};
use crate::accounts::AccountsAct;
use crate::body::News;
use crate::kit::{Cx, Listening, Outcome, ProfileId};
use crate::{Act, Offer, PairEnd, pairing_digits};

/// A pairing on screen.
#[derive(Debug)]
pub(super) enum Pairing {
    Asking(Asking),
    /// The question a device asked here, opened from the list.
    Answering {
        token: Vec<u8>,
        host: Vec<u8>,
        name: String,
        platform: wire::Platform,
        /// The number both screens show.
        number: String,
    },
}

#[derive(Debug)]
pub(super) struct Asking {
    of: Of,
    name: String,
    /// What kind of device it is, once known.
    platform: wire::Platform,
    stream: Option<Listening<AskToPairResponse>>,
    compare: Option<PairCompare>,
    /// The person's choice about the others, once they made one.
    others: Option<bool>,
    yes: Option<Outcome<AnswerAskResponse>>,
    said_yes: bool,
    end: Option<End>,
}

#[derive(Debug)]
enum End {
    Paired { with: Vec<u8> },
    Failed(PairEnd),
}

impl Asking {
    pub fn new(
        profile: &ProfileId,
        of: Of,
        name: String,
        platform: wire::Platform,
        cx: &mut Cx<'_>,
    ) -> Self {
        let request = wire::AskToPairRequest {
            of: Some(of.clone()),
        };
        Asking {
            stream: Some(cx.profile(profile).listen(request)),
            of,
            name,
            platform,
            compare: None,
            others: None,
            yes: None,
            said_yes: false,
            end: None,
        }
    }

    /// A fresh ask of the same device, with a new number.
    pub fn again(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if self.retries() {
            let (name, platform) = (self.name.clone(), self.platform);
            let again = Asking::new(profile, self.of.clone(), name, platform, cx);
            let before = std::mem::replace(self, again);
            before.put_away(cx);
        }
    }

    pub fn others(&mut self, on: bool) {
        self.others = Some(on);
    }

    pub fn answer(&mut self, profile: &ProfileId, yes: bool, cx: &mut Cx<'_>) {
        let Some(compare) = self.compare.as_ref().filter(|_| self.end.is_none()) else {
            return;
        };
        if self.said_yes {
            return;
        }
        let answer = match yes {
            true => answer_ask_request::Answer::Pair(wire::PairYes {
                introduce: self.introduces(compare),
            }),
            false => answer_ask_request::Answer::No(wire::PairNo::default()),
        };
        let request = wire::AnswerAskRequest {
            profile_id: profile.clone(),
            token: compare.token.clone(),
            answer: Some(answer),
        };
        let outcome = cx.installation().change(request);
        match yes {
            true => {
                self.said_yes = true;
                self.yes = Some(outcome);
            }
            // Nothing is paired either way, and the person has gone on.
            false => cx.let_go(outcome),
        }
    }

    fn introduces(&self, compare: &PairCompare) -> bool {
        let others = compare.others.as_ref();
        let offered = others.is_some_and(|others| !others.names.is_empty());
        offered
            && self
                .others
                .unwrap_or(others.is_some_and(|others| others.on))
    }

    /// Letting go of the stream withdraws the ask there too.
    pub fn put_away(self, cx: &mut Cx<'_>) {
        if let Some(yes) = self.yes {
            cx.let_go(yes);
        }
    }

    pub fn settle(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> Option<News> {
        let mut news = None;
        if let Some(stream) = &mut self.stream {
            while let Some(said) = cx.next(stream) {
                match said.news {
                    Some(Said::Compare(compare)) => {
                        let name = compare.peer.as_ref().map(|peer| peer.name.clone());
                        if let Some(name) = name.filter(|name| !name.is_empty()) {
                            self.name = name;
                        }
                        let platform = compare.peer.as_ref().map(wire::PairPeer::platform);
                        let platform = platform.filter(|at| *at != wire::Platform::Unspecified);
                        self.platform = platform.unwrap_or(self.platform);
                        self.compare = Some(compare);
                    }
                    Some(Said::Paired(peer)) => {
                        self.end = Some(End::Paired {
                            with: peer.host_id.clone(),
                        });
                        news = Some(News::Paired {
                            profile: profile.clone(),
                            host: peer.host_id,
                        });
                    }
                    None => {}
                }
            }
            if let Some(ended) = cx.ended(stream) {
                self.stream = None;
                let why = ended.map_or(PairEnd::Withdrawn, end_of);
                self.end.get_or_insert(End::Failed(why));
            }
        }
        if let Some(Err(failure)) = cx.landed(&mut self.yes) {
            self.stream = None;
            self.end.get_or_insert(End::Failed(end_of(failure)));
        }
        news
    }

    fn retries(&self) -> bool {
        match &self.end {
            Some(End::Failed(why)) => !matches!(
                why,
                PairEnd::AlreadyPaired { .. }
                    | PairEnd::ThisDevice
                    | PairEnd::NeedsPro
                    | PairEnd::CodeUsed
            ),
            _ => false,
        }
    }

    /// Whether it still waits on the other device or on its person.
    pub fn busy(&self) -> bool {
        self.end.is_none()
    }

    /// The device it ended paired with.
    pub fn paired(&self) -> Option<&[u8]> {
        match &self.end {
            Some(End::Paired { with }) => Some(with),
            _ => None,
        }
    }

    pub fn unanswered(&self) -> bool {
        matches!(&self.end, Some(End::Failed(PairEnd::Unreachable)))
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The device it asks, where it was one on the list.
    pub fn host(&self) -> Option<&[u8]> {
        match &self.of {
            Of::HostId(host) => Some(host),
            Of::Addr(_) | Of::Link(_) => None,
        }
    }

    pub fn view(&self, profile: &ProfileId, add_over_ssh: Offer, name_taken: bool) -> PairingView {
        let ready = |act| offer(act, profile);
        let stage = match (&self.end, &self.compare) {
            (Some(End::Paired { .. }), _) => PairingStage::Paired,
            (Some(End::Failed(why)), _) => PairingStage::Ended {
                why: why.clone(),
                try_again: match self.retries() {
                    true => ready(DevicesAct::TryAgain),
                    false => Offer::Hidden,
                },
                get_pro: match why {
                    PairEnd::NeedsPro => {
                        let pro = AccountsAct::GetPro(wire::ByteKey(profile.clone()));
                        Offer::Ready(Act::Accounts(pro))
                    }
                    _ => Offer::Hidden,
                },
                add_over_ssh,
            },
            (None, None) => PairingStage::Asking,
            (None, Some(compare)) if self.said_yes => PairingStage::Waiting {
                number: compare.number.map(pairing_digits),
            },
            (None, Some(compare)) => PairingStage::Compare {
                number: compare.number.map(pairing_digits),
                others: others(compare.others.as_ref(), self.introduces(compare), |on| {
                    ready(DevicesAct::PairOthers(on))
                }),
                yes: ready(DevicesAct::TheyMatch),
                no: ready(DevicesAct::NotTheSame),
            },
        };
        PairingView {
            name: self.name.clone(),
            platform: self.platform,
            stage,
            name_taken,
            put_away: ready(DevicesAct::PutAwayPairing),
        }
    }
}

/// The others a pairing offers to pair the new device with too.
pub(super) fn others(
    offered: Option<&wire::PairOthers>,
    on: bool,
    turn: impl Fn(bool) -> Offer,
) -> Others {
    let names = offered
        .map(|others| others.names.clone())
        .unwrap_or_default();
    let shown = |to: bool| match !names.is_empty() && on != to {
        true => turn(to),
        false => Offer::Hidden,
    };
    Others {
        turn_on: shown(true),
        turn_off: shown(false),
        on: on && !names.is_empty(),
        names,
    }
}
