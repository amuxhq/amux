//! A code another device scans to pair with this one, with no number to
//! compare. It works while it is on screen, and once.

use wire::invite_response::News as Said;
use wire::{Invitation, InviteResponse};

use super::DevicesAct;
use super::asking::others;
use super::view::{CodeView, offer};
use crate::body::News;
use crate::kit::{Cx, Failure, Have, Listening, ProfileId, Told};

#[derive(Debug)]
pub(crate) struct Code {
    /// Whether whoever pairs by it is paired with the others too.
    introduce: bool,
    stream: Option<Listening<InviteResponse>>,
    open: Option<Invitation>,
    joining: Option<String>,
    paired: Option<wire::Peer>,
    /// The daemon will not make one, so asking again would only be told
    /// the same.
    refused: bool,
}

impl Code {
    pub fn new(profile: &ProfileId, introduce: bool, cx: &mut Cx<'_>) -> Self {
        Code {
            stream: Some(listen(profile, introduce, cx)),
            introduce,
            open: None,
            joining: None,
            paired: None,
            refused: false,
        }
    }

    /// What a code does is fixed when it is made, so another replaces it,
    /// and the old one stops working.
    pub fn others(&mut self, profile: &ProfileId, on: bool, cx: &mut Cx<'_>) {
        if on != self.introduce && self.paired.is_none() {
            *self = Code::new(profile, on, cx);
        }
    }

    pub fn settle(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> Option<News> {
        let mut news = None;
        if let Some(stream) = &mut self.stream {
            while let Some(said) = cx.next(stream) {
                match said.news {
                    // Again when the one joining left: the code works still.
                    Some(Said::Open(open)) => {
                        self.open = Some(open);
                        self.joining = None;
                    }
                    Some(Said::Joining(peer)) => self.joining = Some(peer.name),
                    Some(Said::Paired(peer)) => {
                        news = Some(News::Paired {
                            profile: profile.clone(),
                            host: peer.host_id.clone(),
                        });
                        self.paired = Some(peer);
                    }
                    None => {}
                }
            }
            if let Some(ended) = cx.ended(stream) {
                self.refused = matches!(ended, Some(Failure::Refused(_)));
                self.stream = None;
                self.open = None;
                self.joining = None;
            }
        }
        // A code that went with its daemon is replaced once the daemon is
        // back, without a press.
        let back = matches!(cx.told().profiles(), Have::Have(_));
        if self.stream.is_none() && self.paired.is_none() && !self.refused && back {
            self.stream = Some(listen(profile, self.introduce, cx));
        }
        news
    }

    /// What a device scans, once the daemon made it.
    pub fn link(&self) -> Option<String> {
        self.open.as_ref().map(|open| open.link.clone())
    }

    /// The device that scanned it and is not paired yet.
    pub fn joining(&self) -> Option<String> {
        self.joining.clone()
    }

    /// A device that scanned it is pairing, and has not been said to have
    /// paired yet.
    pub fn finishing(&self) -> bool {
        self.joining.is_some() && self.paired.is_none()
    }

    /// The device that paired by it.
    pub fn paired(&self) -> Option<&[u8]> {
        self.paired.as_ref().map(|peer| &*peer.host_id)
    }

    pub fn view(&self, profile: &ProfileId, told: &Told) -> CodeView {
        let offered = self.open.as_ref().and_then(|open| open.others.as_ref());
        let turn = |on| match self.paired {
            None => offer(DevicesAct::CodeOthers(on), profile),
            Some(_) => crate::Offer::Hidden,
        };
        CodeView {
            link: self.link(),
            joining: self.joining(),
            paired: self.paired.as_ref().map(|peer| peer.name.clone()),
            name_taken: (self.paired.as_ref())
                .zip(told.fleet(profile).newest())
                .is_some_and(|(peer, fleet)| crate::name_taken(fleet, &peer.host_id, &peer.name)),
            others: others(offered, self.introduce, turn),
            close: offer(DevicesAct::CloseCode, profile),
        }
    }
}

fn listen(profile: &ProfileId, introduce: bool, cx: &mut Cx<'_>) -> Listening<InviteResponse> {
    let request = wire::InviteRequest {
        introduce,
        ..wire::InviteRequest::default()
    };
    cx.profile(profile).listen(request)
}
