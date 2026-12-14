//! The app's own crashes, which the system tells it of once it is opened
//! again: kept until a profile can take them, then sent if the person
//! agrees, or by themselves where they have said so for good.

use prost::Message as _;
use wire::{ReportCrashResponse, SendCrashResponse};

use crate::kit::{Cx, Effect, Failure, Ms, Outcome, ProfileId};
use crate::{Act, News, NotTaken, Offer};

/// Where those not yet handed over are kept on this device.
const KEPT: &str = "crashes";
/// The most that wait, for an app that stops again and again.
const MOST: usize = 10;
/// How long after a daemon could not take one it is tried again.
const AGAIN_MS: Ms = 5_000;
/// How many times one is handed over with no answer: it may be what stops
/// the daemon.
const TRIES: u32 = 3;

/// What a person does to it. Each names the crashes it is about: one that
/// comes as the person answers is not answered with them.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum CrashesAct {
    Send(Vec<String>),
    /// Send these, and from now on send reports without asking.
    AlwaysSend(Vec<String>),
    DontSend(Vec<String>),
}

/// What is asked about the app's last crashes, over whatever is on screen.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum CrashesView {
    MaySend {
        crashes: u32,
        send: Offer,
        always_send: Offer,
        dont_send: Offer,
    },
    /// Some did not go.
    NotSent {
        why: NotTaken,
        try_again: Offer,
        dont_send: Offer,
    },
}

/// As they are kept.
#[derive(Clone, PartialEq, prost::Message)]
struct Waiting {
    /// Each as the system wrote it.
    #[prost(bytes = "vec", repeated, tag = "1")]
    diagnostics: Vec<Vec<u8>>,
}

#[derive(Debug, Default)]
pub struct Crashes {
    kept: Kept,
    waiting: Vec<Vec<u8>>,
    handing: Option<Handing>,
    /// How often the next went unanswered, and when it goes again.
    tries: u32,
    again_at: Ms,
    /// Those to ask about, by where the daemon keeps each.
    asking: Vec<String>,
    /// Those the person agreed to, the one on its way first.
    sending: Vec<String>,
    call: Option<Outcome<SendCrashResponse>>,
    not_sent: Vec<String>,
    why: Option<NotTaken>,
}

/// What this device kept from the last run.
#[derive(Debug, Default)]
enum Kept {
    #[default]
    Unasked,
    Asked,
    Read,
}

#[derive(Debug)]
struct Handing {
    diagnostic: Vec<u8>,
    call: Option<Outcome<ReportCrashResponse>>,
}

impl Crashes {
    pub fn act(&mut self, act: CrashesAct) -> Option<News> {
        let (CrashesAct::Send(named) | CrashesAct::AlwaysSend(named) | CrashesAct::DontSend(named)) =
            &act;
        let asked = self.asking.extract_if(.., |one| named.contains(one));
        let mut answered: Vec<String> = asked.collect();
        answered.extend(self.not_sent.extract_if(.., |one| named.contains(one)));
        if !matches!(act, CrashesAct::DontSend(_)) {
            self.sending.extend(answered);
        }
        matches!(act, CrashesAct::AlwaysSend(_)).then_some(News::AlwaysReport)
    }

    /// `front` is the profile in front. A crash says nothing of any profile,
    /// so whichever is open takes it.
    pub fn settle(&mut self, front: Option<&ProfileId>, cx: &mut Cx<'_>) {
        self.hear(cx);
        if let Some(profile) = front {
            self.hand_over(profile, cx);
            self.send(profile, cx);
        }
    }

    /// Takes in what the system said, and what was kept. What it said now
    /// is written down before anything is done with it.
    fn hear(&mut self, cx: &mut Cx<'_>) {
        let said = cx.crashed();
        if matches!(self.kept, Kept::Unasked) {
            cx.effect(Effect::ReadKept {
                name: KEPT.to_owned(),
            });
            self.kept = Kept::Asked;
        }
        let mut unkept = !said.is_empty();
        self.waiting.extend(said);
        if let Some(bytes) = cx.kept(KEPT) {
            unkept = !self.waiting.is_empty();
            let kept = bytes.and_then(|bytes| Waiting::decode(&*bytes).ok());
            self.waiting
                .splice(0..0, kept.unwrap_or_default().diagnostics);
            self.kept = Kept::Read;
        }
        self.waiting.truncate(MOST);
        if unkept && matches!(self.kept, Kept::Read) {
            self.keep(cx);
        }
    }

    fn keep(&self, cx: &mut Cx<'_>) {
        let waiting = Waiting {
            diagnostics: self.waiting.clone(),
        };
        cx.effect(Effect::Keep {
            name: KEPT.to_owned(),
            bytes: (!self.waiting.is_empty()).then(|| waiting.encode_to_vec()),
        });
    }

    fn hand_over(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if let Some(handing) = &mut self.handing {
            let Some(landed) = cx.landed(&mut handing.call) else {
                return;
            };
            let handed = self.handing.take().expect("it is on its way");
            let again = match landed {
                Ok(answer) => {
                    if answer.ask {
                        self.asking.push(answer.report_path);
                    }
                    false
                }
                Err(Failure::NotSent(_)) => true,
                Err(Failure::Refused(_)) => false,
                Err(Failure::Unsure(_)) => {
                    self.tries += 1;
                    self.tries < TRIES
                }
            };
            if again {
                self.waiting.insert(0, handed.diagnostic);
                self.again_at = cx.now + AGAIN_MS;
                self.keep(cx);
            } else {
                self.tries = 0;
            }
        }
        if self.waiting.is_empty() || !matches!(self.kept, Kept::Read) {
            return;
        }
        if cx.now < self.again_at {
            cx.wake(self.again_at);
            return;
        }
        // Gone from the device before anybody reads it: one that stopped the
        // app again here would otherwise do so each time it is opened.
        let diagnostic = self.waiting.remove(0);
        self.keep(cx);
        let request = wire::ReportCrashRequest {
            diagnostic: diagnostic.clone(),
        };
        self.handing = Some(Handing {
            diagnostic,
            call: Some(cx.profile(profile).change(request)),
        });
    }

    fn send(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if let Some(landed) = cx.landed(&mut self.call) {
            let crash = self.sending.remove(0);
            let why = match landed {
                Ok(sent) if sent.not_sent.is_empty() => None,
                Ok(sent) => Some(NotTaken::Said(sent.not_sent)),
                Err(why) => Some(why.into()),
            };
            if why.is_some() {
                self.not_sent.push(crash);
                self.why = why;
            }
        }
        if self.call.is_none()
            && let Some(crash) = self.sending.first()
        {
            let report_path = crash.clone();
            let request = wire::SendCrashRequest { report_path };
            self.call = Some(cx.profile(profile).change(request));
        }
    }

    pub fn view(&self) -> Option<CrashesView> {
        let of = |act| Offer::Ready(Act::Crashes(act));
        if !self.sending.is_empty() {
            return None;
        }
        if let Some(why) = self.why.clone().filter(|_| !self.not_sent.is_empty()) {
            return Some(CrashesView::NotSent {
                why,
                try_again: of(CrashesAct::Send(self.not_sent.clone())),
                dont_send: of(CrashesAct::DontSend(self.not_sent.clone())),
            });
        }
        (!self.asking.is_empty()).then(|| CrashesView::MaySend {
            crashes: self.asking.len() as u32,
            send: of(CrashesAct::Send(self.asking.clone())),
            always_send: of(CrashesAct::AlwaysSend(self.asking.clone())),
            dont_send: of(CrashesAct::DontSend(self.asking.clone())),
        })
    }
}
