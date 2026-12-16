//! Signing out, taking an account off this device, and deleting one for
//! good.

use std::collections::BTreeMap;

use wire::{ByteKey, CreateProfileResponse, DeleteProfileResponse, Profile, SignOutResponse};

use super::view::{DeletionFailure, LeavingQuestion, offer};
use super::{AccountChange, AccountsAct, DeletionWent, Problem, Seller};
use crate::kit::{Cx, Effect, Failure, Field, Outcome, ProfileId, Told, Words};
use crate::{Offer, Why};

#[derive(Debug, Default)]
pub(super) struct Leaving {
    /// Profiles being signed out: none while what needs the sign-in is
    /// still being done.
    outs: BTreeMap<ProfileId, Option<Outcome<SignOutResponse>>>,
    /// Accounts being taken off this device.
    removing: BTreeMap<ProfileId, Step>,
    question: Option<Question>,
    /// The email of the account to delete, typed to confirm it.
    typed: Field,
}

#[derive(Debug)]
enum Question {
    Remove(ProfileId),
    Delete(Deletion),
}

#[derive(Debug)]
struct Deletion {
    profile: ProfileId,
    stage: Stage,
    /// An earlier try was never answered, so it may have been done.
    unsure: bool,
}

#[derive(Debug)]
enum Stage {
    Asking(Option<DeletionFailure>),
    /// It cannot be taken back, so the question stays until it is answered.
    Sent,
    Renews {
        at: Seller,
        url: String,
    },
}

/// How far taking an account off this device is.
#[derive(Debug)]
enum Step {
    Begun,
    SigningOut(Option<Outcome<SignOutResponse>>),
    /// A device has one profile at least, so the last to go leaves another
    /// nobody has signed in on.
    MakingAnother(Option<Outcome<CreateProfileResponse>>),
    Deleting(Option<Outcome<DeleteProfileResponse>>),
}

impl Leaving {
    pub fn sign_out(&mut self, profile: ProfileId) {
        if self.leaves(&profile) {
            return;
        }
        self.outs.insert(profile, None);
    }

    /// The accounts being signed out or taken off.
    pub fn leaving(&self) -> impl Iterator<Item = &ProfileId> {
        self.outs.keys().chain(self.removing.keys())
    }

    /// Whether the account is being signed out or taken off.
    pub fn leaves(&self, profile: &ProfileId) -> bool {
        self.outs.contains_key(profile) || self.removing.contains_key(profile)
    }

    /// Whether a deletion the question holds is out.
    fn is_sent(&self) -> bool {
        matches!(&self.question, Some(Question::Delete(one)) if matches!(one.stage, Stage::Sent))
    }

    pub fn ask_to_remove(&mut self, profile: ProfileId) {
        if !self.is_sent() {
            self.question = Some(Question::Remove(profile));
        }
    }

    /// Asks with nothing typed, whoever was asked about before.
    pub fn ask_to_delete(&mut self, profile: ProfileId) {
        if !self.is_sent() {
            self.typed.clear();
            self.question = Some(Question::Delete(Deletion {
                profile,
                stage: Stage::Asking(None),
                unsure: false,
            }));
        }
    }

    pub fn typed(&mut self, words: Words, rev: u64) {
        self.typed.typed(words, rev);
    }

    pub fn put_away(&mut self) {
        if !self.is_sent() {
            self.question = None;
        }
    }

    /// Yes. Answers the profile that is now being taken off.
    pub fn confirm(&mut self, cx: &mut Cx<'_>) -> Option<ProfileId> {
        match &mut self.question {
            Some(Question::Remove(profile)) => {
                let profile = profile.clone();
                self.question = None;
                self.begin(profile.clone());
                Some(profile)
            }
            Some(Question::Delete(deletion)) => {
                if deletion.confirmed(&self.typed, cx.told()) {
                    deletion.stage = Stage::Sent;
                    cx.effect(Effect::DeleteAccount {
                        profile: ByteKey(deletion.profile.clone()),
                        email: self.typed.words().trimmed().text,
                    });
                }
                None
            }
            None => None,
        }
    }

    /// Goes to where the subscription is stopped. Coming back, the question
    /// is as it was with the address still typed.
    pub fn stop_renewal(&mut self, cx: &mut Cx<'_>) {
        if let Some(Question::Delete(deletion)) = &mut self.question
            && let Stage::Renews { url, .. } = &deletion.stage
        {
            cx.effect(Effect::OpenUrl(url.clone()));
            deletion.stage = Stage::Asking(None);
        }
    }

    pub fn deletion_went(&mut self, went: DeletionWent) {
        let Some(Question::Delete(deletion)) = &mut self.question else {
            return;
        };
        let gone = match &went {
            DeletionWent::Deleted => true,
            // Nothing else takes an account away between two tries.
            DeletionWent::Unrecognised => deletion.unsure,
            _ => false,
        };
        if gone {
            let profile = deletion.profile.clone();
            self.question = None;
            self.begin(profile);
            return;
        }
        deletion.stage = match went {
            DeletionWent::Renews { at, url } => Stage::Renews { at, url },
            DeletionWent::Refused(words) => Stage::Asking(Some(DeletionFailure::Refused(words))),
            DeletionWent::Lost => {
                deletion.unsure = true;
                Stage::Asking(Some(DeletionFailure::CouldNotTell))
            }
            DeletionWent::Deleted | DeletionWent::Unrecognised => {
                Stage::Asking(Some(DeletionFailure::Unrecognised))
            }
        };
    }

    fn begin(&mut self, profile: ProfileId) {
        self.removing.entry(profile).or_insert(Step::Begun);
    }

    /// Answers what could not be done.
    /// `holds` says whether what needs an account's sign-in is still being
    /// done, which signing it out waits for.
    pub fn settle(
        &mut self,
        listed: &[Profile],
        holds: &dyn Fn(&ProfileId) -> bool,
        cx: &mut Cx<'_>,
    ) -> Option<Problem> {
        let mut undone = None;
        self.outs.retain(|profile, call| {
            if call.is_none() {
                if !holds(profile) {
                    *call = Some(cx.profile(profile).change(wire::SignOutRequest {}));
                }
                return true;
            }
            let Some(landed) = cx.landed(call) else {
                return true;
            };
            undone = undone.take().or(landed.err().map(|why| Problem {
                profile: profile.clone(),
                what: AccountChange::SignOut,
                why: why.into(),
            }));
            false
        });
        self.removing.retain(|profile, step| {
            loop {
                if matches!(step, Step::Begun) && holds(profile) {
                    return true;
                }
                match step.go_on(profile, listed, cx) {
                    Ok(Some(next)) => *step = next,
                    Ok(None) => {
                        // The daemon has answered, and the list names it no
                        // more.
                        return !matches!(step, Step::Deleting(None))
                            || listed.iter().any(|one| one.id == *profile);
                    }
                    Err(why) => {
                        undone = Some(Problem {
                            profile: profile.clone(),
                            what: AccountChange::Remove,
                            why: why.into(),
                        });
                        return false;
                    }
                }
            }
        });
        // Another client, or the person here, took it off.
        self.question.take_if(|question| {
            let (Question::Remove(profile) | Question::Delete(Deletion { profile, .. })) = question;
            !listed.iter().any(|one| one.id == *profile)
        });
        undone
    }

    pub fn view(&self, told: &Told) -> Option<LeavingQuestion> {
        let email = |id| super::profile(id, told).map_or_else(String::new, |one| one.email.clone());
        Some(match self.question.as_ref()? {
            Question::Remove(profile) => LeavingQuestion::Remove {
                profile: ByteKey(profile.clone()),
                email: email(profile),
                remove: offer(AccountsAct::Confirm),
                cancel: offer(AccountsAct::PutAwayQuestion),
            },
            Question::Delete(deletion) => {
                let profile = ByteKey(deletion.profile.clone());
                let email = email(&deletion.profile);
                let sent = matches!(deletion.stage, Stage::Sent);
                if let Stage::Renews { at, .. } = &deletion.stage {
                    return Some(LeavingQuestion::Renews {
                        profile,
                        email,
                        at: *at,
                        stop: offer(AccountsAct::StopRenewal),
                        cancel: offer(AccountsAct::PutAwayQuestion),
                    });
                }
                LeavingQuestion::Delete {
                    profile,
                    email,
                    typed: self.typed.given(),
                    failed: match &deletion.stage {
                        Stage::Asking(failed) => failed.clone(),
                        _ => None,
                    },
                    delete: match deletion.confirmed(&self.typed, told) {
                        true => offer(AccountsAct::Confirm),
                        false if sent => Offer::Disabled(Why::Working),
                        false => Offer::Disabled(Why::NotFilledIn),
                    },
                    cancel: match sent {
                        true => Offer::Disabled(Why::Working),
                        false => offer(AccountsAct::PutAwayQuestion),
                    },
                }
            }
        })
    }
}

impl Deletion {
    /// Whether the account's own email is typed and it has not been sent. A
    /// phone's keyboard capitalises it and leaves a space after it.
    fn confirmed(&self, typed: &Field, told: &Told) -> bool {
        let typed = typed.words().trimmed().text.to_lowercase();
        let email = super::profile(&self.profile, told).map(|one| one.email.to_lowercase());
        matches!(self.stage, Stage::Asking(_))
            && !typed.is_empty()
            && email.is_some_and(|email| email == typed)
    }
}

impl Step {
    /// The next step, once there is one.
    fn go_on(
        &mut self,
        profile: &ProfileId,
        listed: &[Profile],
        cx: &mut Cx<'_>,
    ) -> Result<Option<Step>, Failure> {
        Ok(Some(match self {
            // Its devices are let go of with it, and the account's sign-in
            // ends at the service.
            Step::Begun => {
                let out = cx.profile(profile).change(wire::SignOutRequest {});
                Step::SigningOut(Some(out))
            }
            Step::SigningOut(call) => {
                let Some(landed) = cx.landed(call) else {
                    return Ok(None);
                };
                landed?;
                if listed.iter().any(|one| one.id != *profile) {
                    delete(profile, cx)
                } else {
                    let another = wire::CreateProfileRequest::default();
                    Step::MakingAnother(Some(cx.installation().change(another)))
                }
            }
            Step::MakingAnother(call) => {
                let Some(landed) = cx.landed(call) else {
                    return Ok(None);
                };
                landed?;
                delete(profile, cx)
            }
            Step::Deleting(call) => {
                if let Some(landed) = cx.landed(call) {
                    landed?;
                }
                return Ok(None);
            }
        }))
    }
}

fn delete(profile: &ProfileId, cx: &mut Cx<'_>) -> Step {
    let delete = wire::DeleteProfileRequest {
        profile_id: profile.clone(),
    };
    Step::Deleting(Some(cx.installation().change(delete)))
}
