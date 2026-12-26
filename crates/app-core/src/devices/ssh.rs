//! Adding a machine with nobody at it, over SSH: amux is put there,
//! started, paired with this device and signed in, in turn.

use std::collections::BTreeSet;

use wire::add_over_ssh_request::Of;
use wire::add_over_ssh_response::News as Said;
use wire::{AddFailure, AddStage, AddedMachine, ListSshMachinesResponse, SshMachine};

use super::view::{
    AddChoices, AddEnd, AddFailed, AddStep, AddStepView, AddTick, AddingView, FoundThere, SshOffer,
    SshQuestionView, offer,
};
use super::{AddChoice, DevicesAct};
use crate::body::News;
use crate::kit::{Asked, Cx, Edit, Field, Given, Ms, ProfileId, Talking, Told, Words};
use crate::{AddStepState, Device, Offer, Why, ssh_offers};

#[derive(Debug, Default)]
pub(super) struct Ssh {
    /// Whether the list has been asked for since the page came on screen.
    looked: bool,
    /// The devices this one was paired with then.
    paired: BTreeSet<Vec<u8>>,
    asking: Option<Asked<ListSshMachinesResponse>>,
    /// Kept while the page is away, so it comes back with its machines on
    /// it, until a new answer takes its place.
    listed: Option<ListSshMachinesResponse>,
    adding: Option<Adding>,
    reply: Field,
    /// A machine typed by hand, `user@host` or a name ssh knows.
    typed: Field,
    choosing: Option<Choosing>,
}

/// How a machine is to be added, asked before it is.
#[derive(Debug)]
struct Choosing {
    machine: SshMachine,
    /// What ssh is given unless the person changes it: the machine with
    /// who it signs in as, where that is known.
    connects_as: String,
    typed_as: Field,
    name: Field,
    sign_in: bool,
    introduce: bool,
    start_at_boot: bool,
}

#[derive(Debug)]
struct Adding {
    machine: SshMachine,
    /// What was asked, to ask again from the step that failed.
    asked: wire::AddMachine,
    /// The account it is to be signed in to.
    account: Option<String>,
    talk: Option<Talking<wire::AddOverSshRequest>>,
    now: AddStage,
    found: Option<wire::SshFound>,
    question: Option<wire::SshQuestion>,
    /// It was added, and has until then to say whether it can run sandboxes:
    /// what is offered at the end is there as the end is drawn.
    added: Option<(AddedMachine, Ms)>,
    end: Option<End>,
}

/// How long one just paired is given to say what it can do.
const SAYS_MS: Ms = 5_000;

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
    fn busy(&self) -> bool {
        self.adding.as_ref().is_some_and(Adding::goes_on)
    }

    pub fn choosing(&self) -> bool {
        self.choosing.is_some()
    }

    /// Asks how to add the machine SSH reaches by this name: one listed, or
    /// one typed by hand.
    pub fn choose(&mut self, target: &str) {
        let target = target.trim();
        if target.is_empty() || self.busy() {
            return;
        }
        let listed = self.listed.iter().flat_map(|listed| &listed.machines);
        let mut listed = listed.filter(|machine| machine.platform() != wire::Platform::Windows);
        let machine = match listed.find(|machine| machine.target == target) {
            Some(machine) => machine.clone(),
            None => by_hand(target),
        };
        let connects_as = match machine.user.is_empty() || machine.target.contains('@') {
            true => machine.target.clone(),
            false => format!("{}@{}", machine.user, machine.target),
        };
        let mut typed_as = Field::default();
        typed_as.give(Words::plain(connects_as.as_str()));
        let mut name = Field::default();
        name.give(Words::plain(machine.name.as_str()));
        self.choosing = Some(Choosing {
            machine,
            connects_as,
            typed_as,
            name,
            sign_in: true,
            introduce: true,
            start_at_boot: true,
        });
    }

    /// Asks how to add the machine typed by hand.
    pub fn choose_typed(&mut self) {
        let typed = self.typed.words().text.clone();
        if !typed.trim().is_empty() && !self.busy() {
            self.choose(&typed);
            self.typed.clear();
        }
    }

    pub fn target_typed(&mut self, edit: Edit) {
        self.typed.edit(edit);
    }

    pub fn connects_as_typed(&mut self, edit: Edit) {
        if let Some(choosing) = &mut self.choosing {
            choosing.typed_as.edit(edit);
        }
    }

    pub fn name_typed(&mut self, edit: Edit) {
        if let Some(choosing) = &mut self.choosing {
            choosing.name.edit(edit);
        }
    }

    pub fn tick(&mut self, choice: AddChoice, on: bool) {
        if let Some(choosing) = &mut self.choosing {
            match choice {
                AddChoice::SignIn => choosing.sign_in = on,
                AddChoice::Introduce => choosing.introduce = on,
                AddChoice::StartAtBoot => choosing.start_at_boot = on,
            }
        }
    }

    pub fn cancel(&mut self) {
        self.choosing = None;
    }

    /// Adds the machine as chosen. `account` is the profile's, which the
    /// machine is signed in to, if that was ticked, unless it has one of its
    /// own.
    pub fn add(&mut self, profile: &ProfileId, account: Option<String>, cx: &mut Cx<'_>) {
        if self.busy() {
            return;
        }
        let Some(choosing) = self.choosing.take() else {
            return;
        };
        let typed = choosing.typed_as.words().text.trim().to_owned();
        if typed.is_empty() {
            self.choosing = Some(choosing);
            return;
        }
        // Left alone it is the name ssh knows it by, whose own settings say
        // who it signs in as.
        let mut machine = choosing.machine;
        if typed != choosing.connects_as {
            machine.user = match typed.split_once('@') {
                Some((user, _)) => user.to_owned(),
                None => String::new(),
            };
            machine.target = typed;
        }
        let name = choosing.name.words().text.trim().to_owned();
        if !name.is_empty() {
            machine.name = name.clone();
        }
        let others = self.others().is_some();
        let account = account.filter(|_| choosing.sign_in);
        let asked = wire::AddMachine {
            target: machine.target.clone(),
            name,
            introduce: others && choosing.introduce,
            sign_in: account.is_some(),
            start_at_boot: choosing.start_at_boot,
            agent_socket: None,
        };
        self.start(profile, machine, asked, account, cx);
    }

    fn start(
        &mut self,
        profile: &ProfileId,
        machine: SshMachine,
        asked: wire::AddMachine,
        account: Option<String>,
        cx: &mut Cx<'_>,
    ) {
        let first = wire::AddOverSshRequest {
            of: Some(Of::Add(asked.clone())),
        };
        self.reply.clear();
        self.adding = Some(Adding {
            machine,
            asked,
            account,
            talk: Some(cx.profile(profile).converse(first)),
            now: AddStage::Connect,
            found: None,
            question: None,
            added: None,
            end: None,
        });
    }

    /// The other devices a machine added could be paired with too.
    fn others(&self) -> Option<&[String]> {
        let listed = self.listed.as_ref()?;
        Some(listed.others.as_slice()).filter(|others| !others.is_empty())
    }

    /// Picks up from the step that failed: the machine keeps what was done.
    pub fn again(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if let Some(adding) = self.adding.take_if(|adding| adding.failed()) {
            self.start(profile, adding.machine, adding.asked, adding.account, cx);
        }
    }

    pub fn typed(&mut self, edit: Edit) {
        self.reply.edit(edit);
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

    pub fn put_away_added(&mut self) {
        self.adding.take_if(|adding| adding.end.is_some());
    }

    /// Letting go of the session stops it after the step under way.
    pub fn stop(&mut self) {
        self.adding = None;
        self.reply.clear();
    }

    pub fn settle(&mut self, profile: &ProfileId, shown: bool, cx: &mut Cx<'_>) -> Option<News> {
        if !shown {
            self.looked = false;
            self.asking = None;
            self.choosing = None;
            self.typed.clear();
            self.stop();
            return None;
        }
        // What it answers names the devices one added could be paired with.
        let fleet = cx.told().fleet(profile).newest();
        let paired: BTreeSet<Vec<u8>> = (fleet.into_iter().flat_map(|fleet| fleet.hosts()))
            .filter(|host| host.trusted().is_some())
            .map(|host| host.host_id().to_vec())
            .collect();
        if !self.looked || self.paired != paired {
            self.looked = true;
            self.paired = paired;
            let list = wire::ListSshMachinesRequest::default();
            self.asking = Some(cx.profile(profile).ask(list));
        }
        if let Some(landed) = cx.landed(&mut self.asking) {
            // Where the machines cannot be read, those read before stand;
            // with none read, there are none to offer.
            match landed {
                Ok(listed) => self.listed = Some(listed),
                Err(_) => _ = self.listed.get_or_insert_default(),
            }
        }
        let adding = self.adding.as_mut()?;
        let news = match &mut adding.talk {
            Some(_) => adding.hear(profile, cx),
            None => None,
        };
        adding.finish(profile, cx);
        news
    }

    /// No list of them has come yet.
    pub fn looking(&self) -> bool {
        self.listed.is_none()
    }

    /// The machines to offer beside the devices on the list: one that can
    /// be asked to pair is offered as that, and amux cannot be put on
    /// Windows from here.
    pub fn offers(&self, profile: &ProfileId, devices: &[Device]) -> Vec<SshOffer> {
        let Some(listed) = &self.listed else {
            return Vec::new();
        };
        let busy = self.busy();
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

    /// What is typed by hand, and the offer to go on with it.
    pub fn typed_view(&self, profile: &ProfileId) -> (Given, Offer) {
        let add = match (self.typed.words().text.trim().is_empty(), self.busy()) {
            (true, _) => Offer::Disabled(Why::NothingWritten),
            (false, true) => Offer::Disabled(Why::Working),
            (false, false) => offer(DevicesAct::AddTyped, profile),
        };
        (self.typed.given(), add)
    }

    /// `account` is the profile's, offered to sign the machine in to.
    pub fn choices(&self, profile: &ProfileId, account: Option<String>) -> Option<AddChoices> {
        let choosing = self.choosing.as_ref()?;
        let ready = |act| offer(act, profile);
        let tick = |on: bool, choice: AddChoice| AddTick {
            on,
            turn: ready(DevicesAct::AddChoice { choice, on: !on }),
        };
        let others = self.others().unwrap_or_default().to_vec();
        Some(AddChoices {
            target: choosing.machine.target.clone(),
            platform: choosing.machine.platform(),
            connects_as: choosing.typed_as.given(),
            name: choosing.name.given(),
            sign_in: account
                .is_some()
                .then(|| tick(choosing.sign_in, AddChoice::SignIn)),
            account,
            introduce: (!others.is_empty()).then(|| tick(choosing.introduce, AddChoice::Introduce)),
            others,
            start_at_boot: tick(choosing.start_at_boot, AddChoice::StartAtBoot),
            add: match (
                choosing.typed_as.words().text.trim().is_empty(),
                self.busy(),
            ) {
                (true, _) => Offer::Disabled(Why::NothingWritten),
                (false, true) => Offer::Disabled(Why::Working),
                (false, false) => ready(DevicesAct::ConfirmAdd),
            },
            cancel: ready(DevicesAct::CancelAdd),
        })
    }

    pub fn view(&self, profile: &ProfileId, told: &Told) -> Option<AddingView> {
        let adding = self.adding.as_ref()?;
        let ready = |act| offer(act, profile);
        let added = match &adding.end {
            Some(End::Added(added)) => added.peer.as_ref(),
            _ => None,
        };
        Some(AddingView {
            name_taken: added
                .zip(told.fleet(profile).newest())
                .filter(|(peer, fleet)| crate::name_taken(fleet, &peer.host_id, &peer.name))
                .map(|(peer, _)| peer.name.clone()),
            name: adding.machine.name.clone(),
            user: adding.machine.user.clone(),
            account: adding.account.clone(),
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
            sandboxes: added
                .and_then(|peer| crate::sandboxes::set_up_on(profile, &peer.host_id, told)),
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
                        // Each app says it inside a sentence of its own.
                        AddFailure::Unspecified => {
                            AddFailed::Said(failed.message.trim_end_matches('.').to_owned())
                        }
                    },
                },
            }),
            stop: match adding.goes_on() {
                true => ready(DevicesAct::StopAdding),
                false => Offer::Hidden,
            },
            again: match adding.failed() {
                true => ready(DevicesAct::AddAgain),
                false => Offer::Hidden,
            },
            put_away: match adding.goes_on() {
                true => Offer::Hidden,
                false => ready(DevicesAct::PutAwayAdding),
            },
        })
    }
}

impl Adding {
    fn hear(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> Option<News> {
        let talk = self.talk.as_mut()?;
        let mut news = None;
        while let Some(said) = cx.next_of(talk) {
            match said.news {
                Some(Said::Doing(stage)) => {
                    self.now = AddStage::try_from(stage).unwrap_or(self.now);
                    self.question = None;
                }
                Some(Said::Found(found)) => {
                    if !found.account.is_empty() {
                        self.account = None;
                    }
                    self.found = Some(found);
                }
                Some(Said::Question(question)) => self.question = Some(question),
                Some(Said::Added(added)) => {
                    self.question = None;
                    let host = added.peer.as_ref().map(|peer| peer.host_id.clone());
                    news = host.map(|host| News::Paired {
                        profile: profile.clone(),
                        host,
                    });
                    self.added = Some((added, cx.now + SAYS_MS));
                }
                Some(Said::Failed(failed)) => {
                    self.question = None;
                    // A daemon that went away said nothing of the step.
                    if failed.stage() != AddStage::Unspecified {
                        self.now = failed.stage();
                    }
                    self.end = Some(End::Failed(failed));
                }
                None => {}
            }
        }
        if let Some(ended) = cx.ended_of(talk) {
            self.talk = None;
            self.question = None;
            let message = ended.map(|why| why.to_string()).unwrap_or_default();
            if self.added.is_none() {
                self.end.get_or_insert(End::Failed(wire::AddFailed {
                    message,
                    ..wire::AddFailed::default()
                }));
            }
        }
        news
    }

    /// Whether anything is still to come of it.
    fn goes_on(&self) -> bool {
        self.talk.is_some() || self.added.is_some()
    }

    /// Ends it once there is all to say of it that there will be.
    fn finish(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let Some((added, until)) = &self.added else {
            return;
        };
        let host = added.peer.as_ref().map(|peer| &*peer.host_id);
        let waits =
            host.is_some_and(|host| crate::sandboxes::may_yet_say(profile, host, cx.told()));
        if waits && *until > cx.now {
            cx.wake(*until);
        } else if let Some((added, _)) = self.added.take() {
            self.end = Some(End::Added(added));
        }
    }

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

/// A machine typed by hand: named after its host, unless that is an
/// address, which leaves it the name it has.
fn by_hand(target: &str) -> SshMachine {
    let (user, host) = match target.split_once('@') {
        Some((user, host)) => (user, host),
        None => ("", target),
    };
    let address = host.contains(':') || host.chars().all(|c| c.is_ascii_digit() || c == '.');
    SshMachine {
        target: target.to_owned(),
        name: match address {
            true => String::new(),
            false => host.split('.').next().unwrap_or(host).to_owned(),
        },
        user: user.to_owned(),
        ..SshMachine::default()
    }
}

fn step_of(stage: AddStage) -> AddStep {
    let step = STEPS.into_iter().find(|(one, _)| *one == stage);
    step.map_or(AddStep::Connect, |(_, step)| step)
}
