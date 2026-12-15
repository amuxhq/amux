//! Adding a machine with nobody at it, over SSH: amux is put there,
//! started, paired with this device and signed in, in turn.

use ui_view::{AddStepState, Device, ssh_offers};
use wire::add_over_ssh_request::Of;
use wire::add_over_ssh_response::News as Said;
use wire::{AddFailure, AddStage, AddedMachine, ListSshMachinesResponse, SshMachine};

use super::DevicesAct;
use super::view::{
    AddEnd, AddFailed, AddStep, AddStepView, AddingView, FoundThere, SshOffer, SshQuestionView,
    offer,
};
use crate::body::News;
use crate::kit::{Asked, Cx, Field, ProfileId, Talking, Words};
use crate::{Offer, Why};

#[derive(Debug, Default)]
pub(super) struct Ssh {
    asking: Option<Asked<ListSshMachinesResponse>>,
    listed: Option<ListSshMachinesResponse>,
    adding: Option<Adding>,
    reply: Field,
}

#[derive(Debug)]
struct Adding {
    machine: SshMachine,
    /// The account it is to be signed in to.
    account: Option<String>,
    talk: Option<Talking<wire::AddOverSshRequest>>,
    now: AddStage,
    found: Option<wire::SshFound>,
    question: Option<wire::SshQuestion>,
    end: Option<End>,
}

#[derive(Debug)]
enum End {
    Added(AddedMachine),
    Failed(wire::AddFailed),
}

const STEPS: [(AddStage, AddStep); 5] = [
    (AddStage::Connect, AddStep::Connect),
    (AddStage::Install, AddStep::Install),
    (AddStage::Start, AddStep::Start),
    (AddStage::Pair, AddStep::Pair),
    (AddStage::SignIn, AddStep::SignIn),
];

impl Ssh {
    /// `account` is the profile's, which the machine is signed in to unless
    /// it has one of its own.
    pub fn add(
        &mut self,
        profile: &ProfileId,
        target: &str,
        account: Option<String>,
        cx: &mut Cx<'_>,
    ) {
        if self
            .adding
            .as_ref()
            .is_some_and(|adding| adding.talk.is_some())
        {
            return;
        }
        let listed = self.listed.as_ref();
        let machines = listed.into_iter().flat_map(|listed| &listed.machines);
        let Some(machine) = machines.into_iter().find(|one| one.target == target) else {
            return;
        };
        let others = listed.is_some_and(|listed| !listed.others.is_empty());
        let first = wire::AddOverSshRequest {
            of: Some(Of::Add(wire::AddMachine {
                target: machine.target.clone(),
                name: machine.name.clone(),
                introduce: others,
                sign_in: account.is_some(),
                start_at_boot: true,
                agent_socket: None,
            })),
        };
        self.reply.clear();
        self.adding = Some(Adding {
            machine: machine.clone(),
            account,
            talk: Some(cx.profile(profile).converse(first)),
            now: AddStage::Connect,
            found: None,
            question: None,
            end: None,
        });
    }

    /// Picks up from the step that failed: the machine keeps what was done.
    pub fn again(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if let Some(adding) = self.adding.take_if(|adding| adding.failed()) {
            let target = adding.machine.target.clone();
            self.add(profile, &target, adding.account, cx);
        }
    }

    pub fn typed(&mut self, words: Words, rev: u64) {
        self.reply.typed(words, rev);
    }

    pub fn reply(&mut self, cx: &mut Cx<'_>) {
        let Some(adding) = &mut self.adding else {
            return;
        };
        let (Some(talk), Some(_)) = (&mut adding.talk, adding.question.take()) else {
            return;
        };
        let reply = Of::Reply(self.reply.words().text.clone());
        cx.say(talk, wire::AddOverSshRequest { of: Some(reply) });
        self.reply.clear();
    }

    /// Letting go of the session stops it after the step under way.
    pub fn stop(&mut self) {
        self.adding = None;
        self.reply.clear();
    }

    pub fn settle(&mut self, profile: &ProfileId, shown: bool, cx: &mut Cx<'_>) -> Option<News> {
        if !shown {
            self.asking = None;
            self.listed = None;
            self.stop();
            return None;
        }
        if self.listed.is_none() && self.asking.is_none() {
            let list = wire::ListSshMachinesRequest::default();
            self.asking = Some(cx.profile(profile).ask(list));
        }
        if let Some(landed) = cx.landed(&mut self.asking) {
            // Where the machines cannot be read, there are none to offer.
            self.listed = Some(landed.unwrap_or_default());
        }
        let adding = self.adding.as_mut()?;
        let talk = adding.talk.as_mut()?;
        let mut news = None;
        while let Some(said) = cx.next_of(talk) {
            match said.news {
                Some(Said::Doing(stage)) => {
                    adding.now = AddStage::try_from(stage).unwrap_or(adding.now);
                    adding.question = None;
                }
                Some(Said::Found(found)) => {
                    if !found.account.is_empty() {
                        adding.account = None;
                    }
                    adding.found = Some(found);
                }
                Some(Said::Question(question)) => adding.question = Some(question),
                Some(Said::Added(added)) => {
                    adding.question = None;
                    let host = added.peer.as_ref().map(|peer| peer.host_id.clone());
                    news = host.map(|host| News::Paired {
                        profile: profile.clone(),
                        host,
                    });
                    adding.end = Some(End::Added(added));
                }
                Some(Said::Failed(failed)) => {
                    adding.question = None;
                    // A daemon that went away said nothing of the step.
                    if failed.stage() != AddStage::Unspecified {
                        adding.now = failed.stage();
                    }
                    adding.end = Some(End::Failed(failed));
                }
                None => {}
            }
        }
        if let Some(ended) = cx.ended_of(talk) {
            adding.talk = None;
            adding.question = None;
            let message = ended.map(|why| why.to_string()).unwrap_or_default();
            adding.end.get_or_insert(End::Failed(wire::AddFailed {
                message,
                ..wire::AddFailed::default()
            }));
        }
        news
    }

    /// The machines to offer beside the devices on the list: one that can
    /// be asked to pair is offered as that, and amux cannot be put on
    /// Windows from here.
    pub fn offers(&self, profile: &ProfileId, devices: &[Device]) -> Vec<SshOffer> {
        let Some(listed) = &self.listed else {
            return Vec::new();
        };
        let busy = self
            .adding
            .as_ref()
            .is_some_and(|adding| adding.talk.is_some());
        let machines = ssh_offers(&listed.machines, devices).into_iter();
        let machines = machines.filter(|machine| machine.platform() != wire::Platform::Windows);
        machines
            .map(|machine| SshOffer {
                add: match busy {
                    true => Offer::Disabled(Why::Working),
                    false => offer(DevicesAct::Add(machine.target.clone()), profile),
                },
                platform: machine.platform(),
                target: machine.target,
                name: machine.name,
                user: machine.user,
                on_tailnet: machine.on_tailnet,
            })
            .collect()
    }

    /// The machine SSH reaches under this name, to offer where asking it to
    /// pair found nobody.
    pub fn reaches(&self, name: &str) -> Option<&str> {
        let machines = self.listed.iter().flat_map(|listed| &listed.machines);
        let mut machines = machines.filter(|machine| machine.platform() != wire::Platform::Windows);
        let machine = machines.find(|machine| machine.name.eq_ignore_ascii_case(name))?;
        Some(&machine.target)
    }

    pub fn view(&self, profile: &ProfileId) -> Option<AddingView> {
        let adding = self.adding.as_ref()?;
        let ready = |act| offer(act, profile);
        Some(AddingView {
            name: adding.machine.name.clone(),
            user: adding.machine.user.clone(),
            steps: adding.steps(),
            found: adding.found.as_ref().map(|found| FoundThere {
                version: found.version.clone(),
                installed: found.installed,
            }),
            own_account: (adding.found.as_ref())
                .map(|found| found.account.clone())
                .filter(|account| !account.is_empty()),
            question: adding.question.as_ref().map(|question| SshQuestionView {
                text: question.text.clone(),
                secret: question.secret,
                reply: self.reply.given(),
                send: ready(DevicesAct::Reply),
            }),
            end: adding.end.as_ref().map(|end| match end {
                End::Added(added) => AddEnd::Added {
                    run_there: added.run_there.clone(),
                    others: added.others.clone(),
                },
                End::Failed(failed) => AddEnd::Failed {
                    step: step_of(adding.now),
                    why: match failed.reason() {
                        AddFailure::TooOld => AddFailed::TooOld,
                        AddFailure::ThisDevice => AddFailed::ThisDevice,
                        AddFailure::Unspecified => AddFailed::Said(failed.message.clone()),
                    },
                },
            }),
            stop: match adding.talk {
                Some(_) => ready(DevicesAct::StopAdding),
                None => Offer::Hidden,
            },
            again: match adding.failed() {
                true => ready(DevicesAct::AddAgain),
                false => Offer::Hidden,
            },
            put_away: match adding.talk {
                Some(_) => Offer::Hidden,
                None => ready(DevicesAct::PutAwayAdding),
            },
        })
    }
}

impl Adding {
    fn failed(&self) -> bool {
        matches!(self.end, Some(End::Failed(_)))
    }

    /// Every step in order, as it stands. Signing in is left out where
    /// there is no account to sign in to.
    fn steps(&self) -> Vec<AddStepView> {
        let steps = STEPS.into_iter();
        let steps = steps.filter(|(stage, _)| *stage != AddStage::SignIn || self.account.is_some());
        steps
            .map(|(stage, step)| AddStepView {
                step,
                state: match &self.end {
                    Some(End::Added(_)) => AddStepState::Done,
                    _ if stage < self.now => AddStepState::Done,
                    _ if stage > self.now => AddStepState::Next,
                    Some(End::Failed(_)) => AddStepState::Failed,
                    None => AddStepState::Now,
                },
            })
            .collect()
    }
}

fn step_of(stage: AddStage) -> AddStep {
    let step = STEPS.into_iter().find(|(one, _)| *one == stage);
    step.map_or(AddStep::Connect, |(_, step)| step)
}
