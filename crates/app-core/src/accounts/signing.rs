//! Signing in: one at a time, for a profile or to add an account.

use wire::{BindProfileResponse, Profile, SignInCode, SignInResponse, sign_in_event};

use super::view::{SignInCodeView, SignInEnd, SigningInView, Standing, offer};
use super::{AccountsAct, Holder};
use crate::kit::{Cx, Effect, Listening, Outcome, ProfileId, Told};
use crate::{NotTaken, Offer};

/// How signing in through the system's browser went.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SignInWent {
    SignedIn(SignedIn),
    /// They closed the browser without finishing.
    Cancelled,
    /// In the words of whoever said no.
    Failed(String),
}

/// An account the person signed in to in the browser.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SignedIn {
    /// The service's address.
    pub service: String,
    /// The account's identifier there.
    pub subject: String,
    pub email: String,
    /// What the profile signs in with.
    pub session_token: String,
}

#[derive(Debug, Default)]
pub(super) struct Signing {
    /// Whom the last sign-in was for: none when it was to add an account.
    /// Kept once it is over, for a try again and for an answer that comes
    /// after the platform gave up on one.
    whom: Option<ProfileId>,
    /// The person picked a profile since it began, so that one stays in
    /// front.
    behind: bool,
    under: Option<Under>,
    /// Accounts that came back from the browser, to be taken in turn.
    came: Vec<SignedIn>,
    end: Option<End>,
    /// The account service a daemon's sign-in goes to; empty is the
    /// daemon's own.
    pub(super) service: String,
}

#[derive(Debug)]
enum Under {
    ByCode {
        stream: Listening<SignInResponse>,
        code: Option<SignInCode>,
    },
    InBrowser,
    /// Its profile is being signed in to it.
    Binding {
        subject: String,
        call: Option<Outcome<BindProfileResponse>>,
    },
}

#[derive(Debug)]
enum End {
    Failed {
        why: NotTaken,
        /// The account, where it was known which.
        subject: Option<String>,
    },
    SomebodyElse(SignedIn),
}

impl Signing {
    /// A second press starts nothing: two sign-ins would be two tries at
    /// one account.
    pub fn start(&mut self, whom: Option<ProfileId>, holder: Holder, cx: &mut Cx<'_>) {
        if self.under.is_some() {
            return;
        }
        self.put_away(cx);
        self.behind = false;
        self.under = Some(match holder {
            Holder::Daemon => Under::ByCode {
                stream: cx.installation().listen(wire::SignInRequest {
                    profile_id: whom.clone(),
                    cloud_url: self.service.clone(),
                    adopt_non_pristine: true,
                }),
                code: None,
            },
            Holder::App => {
                let profile = whom.as_ref().and_then(|id| super::profile(id, cx.told()));
                let hint = profile.map(|profile| profile.email.clone());
                let hint = hint.filter(|email| !email.is_empty());
                cx.effect(Effect::SignIn { hint });
                Under::InBrowser
            }
        });
        self.whom = whom;
    }

    pub fn again(&mut self, holder: Holder, cx: &mut Cx<'_>) {
        if matches!(self.end, Some(End::Failed { .. })) {
            self.start(self.whom.clone(), holder, cx);
        }
    }

    /// Closing the daemon's stream gives the sign-in up there too.
    pub fn cancel(&mut self) {
        self.under
            .take_if(|under| matches!(under, Under::ByCode { .. }));
    }

    /// Puts away how the last one ended. An account nobody asked for that
    /// came back is let go with it.
    pub fn put_away(&mut self, cx: &mut Cx<'_>) {
        if let Some(End::SomebodyElse(other)) = self.end.take() {
            cx.effect(Effect::EndSession {
                service: other.service,
                session_token: other.session_token,
            });
        }
    }

    pub fn keep_other(&mut self) {
        if let Some(End::SomebodyElse(other)) =
            self.end.take_if(|end| matches!(end, End::SomebodyElse(_)))
        {
            // Nobody is asked for any more, so it is whoever it is.
            self.whom = None;
            self.came.insert(0, other);
        }
    }

    /// The person went to another profile: what is under way goes on for
    /// its own.
    pub fn leave_behind(&mut self) {
        self.behind = true;
    }

    pub fn said(&mut self, went: SignInWent) {
        match went {
            SignInWent::SignedIn(account) => self.came.push(account),
            SignInWent::Cancelled | SignInWent::Failed(_) => {
                let waiting = (self.under)
                    .take_if(|under| matches!(under, Under::InBrowser))
                    .is_some();
                if waiting && let SignInWent::Failed(words) = went {
                    self.end = Some(End::Failed {
                        why: NotTaken::Said(words),
                        subject: None,
                    });
                }
            }
        }
    }

    /// Answers the profile that is to come in front, once signed in.
    pub fn settle(
        &mut self,
        listed: &[Profile],
        front: Option<&ProfileId>,
        cx: &mut Cx<'_>,
    ) -> Option<ProfileId> {
        let came_forward = self.go_on(cx);
        self.take_next(listed, front, cx);
        // Signed in after all, here or by somebody else.
        self.end.take_if(|end| {
            let End::Failed { subject, .. } = end else {
                return false;
            };
            listed.iter().any(|one| {
                let this = self.whom.as_ref() == Some(&one.id)
                    || subject.as_ref() == Some(&one.account_subject);
                this && Standing::of(one).works()
            })
        });
        came_forward
    }

    fn go_on(&mut self, cx: &mut Cx<'_>) -> Option<ProfileId> {
        match &mut self.under {
            Some(Under::ByCode { stream, code }) => {
                while let Some(said) = cx.next(stream) {
                    let said = said.event.and_then(|event| event.of);
                    if let Some(sign_in_event::Of::Code(said)) = said {
                        cx.effect(Effect::OpenUrl(page(&said).to_owned()));
                        *code = Some(said);
                    }
                }
                if let Some(ended) = cx.ended(stream) {
                    self.under = None;
                    self.end = ended.map(|why| End::Failed {
                        why: why.into(),
                        subject: None,
                    });
                }
                None
            }
            Some(Under::Binding { subject, call }) => {
                let landed = cx.landed(call)?;
                let subject = std::mem::take(subject);
                self.under = None;
                match landed {
                    Ok(bound) => bound.profile.filter(|_| !self.behind).map(|one| one.id),
                    Err(why) => {
                        self.end = Some(End::Failed {
                            why: why.into(),
                            subject: Some(subject),
                        });
                        None
                    }
                }
            }
            Some(Under::InBrowser) | None => None,
        }
    }

    /// Takes the next account that came back. It may come when nothing
    /// waits for it any more: the browser was slow, or the app was started
    /// again by it. They are told there that they are signed in, so they
    /// are.
    fn take_next(&mut self, listed: &[Profile], front: Option<&ProfileId>, cx: &mut Cx<'_>) {
        let asking = matches!(self.end, Some(End::SomebodyElse(_)));
        let busy = matches!(self.under, Some(Under::Binding { .. }));
        if self.came.is_empty() || asking || busy {
            return;
        }
        let account = self.came.remove(0);
        let find = |id: Option<&ProfileId>| listed.iter().find(|one| Some(&one.id) == id);
        let whom = find(self.whom.as_ref());
        if whom.is_some_and(|one| tied(one) && one.account_subject != account.subject) {
            self.under = None;
            self.end = Some(End::SomebodyElse(account));
            return;
        }
        let known = listed
            .iter()
            .find(|one| one.account_subject == account.subject);
        // The first account takes over what the device did without one.
        let free = whom.or(find(front)).filter(|one| !tied(one));
        let bind = wire::BindProfileRequest {
            profile_id: known.or(free).map(|one| one.id.clone()),
            cloud_url: account.service,
            session_token: account.session_token,
            adopt_non_pristine: true,
        };
        self.end = None;
        self.under = Some(Under::Binding {
            subject: account.subject,
            call: Some(cx.installation().change(bind)),
        });
    }

    pub fn working(&self) -> bool {
        self.under.is_some()
    }

    pub fn view(&self) -> Option<SigningInView> {
        let under = self.under.as_ref()?;
        Some(SigningInView {
            profile: self.whom.clone().map(wire::ByteKey),
            code: match under {
                Under::ByCode { code, .. } => code.as_ref().map(|code| SignInCodeView {
                    code: code.user_code.clone(),
                    page: page(code).to_owned(),
                }),
                _ => None,
            },
            cancel: match under {
                Under::ByCode { .. } => offer(AccountsAct::CancelSignIn),
                _ => Offer::Hidden,
            },
        })
    }

    pub fn end(&self, told: &Told) -> Option<SignInEnd> {
        Some(match self.end.as_ref()? {
            End::Failed { why, .. } => SignInEnd::Failed {
                why: why.clone(),
                try_again: offer(AccountsAct::TryAgain),
                put_away: offer(AccountsAct::PutAwaySignIn),
            },
            End::SomebodyElse(other) => {
                let whom = self.whom.as_ref();
                let wanted = whom.and_then(|id| super::profile(id, told));
                SignInEnd::SomebodyElse {
                    wanted: wanted.map_or_else(String::new, |one| one.email.clone()),
                    came: other.email.clone(),
                    keep: offer(AccountsAct::KeepOther),
                    let_go: offer(AccountsAct::LetOtherGo),
                }
            }
        })
    }
}

/// Where the code is approved.
fn page(code: &SignInCode) -> &str {
    match code.verification_uri_complete.is_empty() {
        true => &code.verification_uri,
        false => &code.verification_uri_complete,
    }
}

fn tied(profile: &Profile) -> bool {
    !profile.account_subject.is_empty()
}
