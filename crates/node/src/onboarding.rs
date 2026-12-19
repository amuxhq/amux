//! First-run onboarding as the daemon serves it: one list of steps, the
//! same for every client, each in a state derived from what the daemon
//! already knows wherever it can be, so no client's copy can drift.
//!
//! Only what cannot be derived is kept: the steps a person confirmed or
//! skipped, the first agent a paired device started here, whether an agent
//! here has finished a turn, the trial card dismissed and whether recent
//! outside chats were brought in. They live in `<root>/onboarding.json`, the installation's state
//! rather than its config file, since neither is a preference. Confirmations are the
//! installation's, as the settings they confirm are; a skip of a step whose
//! state depends on the profile (pairing, signing in, the first agent) is
//! that profile's.
//!
//! A step added in a later version shows to existing installations the
//! next time a client opens, alone, and only while it is needed.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use uuid::Uuid;
use wire::answer_onboarding_request::Answer;
use wire::{OnboardingStepId as Id, StepState};

use crate::HostId;
use crate::api::{At, Caller};
use crate::daemon::Installation;
use crate::handle::Host as _;
use crate::profiles::ProfileId;
use crate::registry::{ProfileRefusal, Registry};
use crate::runtime::ProfileRuntime;

/// The file in the root.
const ONBOARDING: &str = "onboarding.json";

/// Every step, in the order clients show them.
pub(crate) const STEPS: [Id; 6] = [
    Id::Welcome,
    Id::PairPhone,
    Id::KeepReachable,
    Id::SignIn,
    Id::Repositories,
    Id::FirstAgent,
];

/// Whether a person may say a step is done, rather than only the daemon
/// seeing it happen. The first agent is both: a paired device starting one
/// does it, and so does dismissing home's card.
fn confirmed_by_person(step: Id) -> bool {
    matches!(step, Id::Welcome | Id::KeepReachable | Id::FirstAgent)
}

/// Whether a step's answers are the installation's rather than one
/// profile's: those confirming the installation's own settings.
fn installation_wide(step: Id) -> bool {
    matches!(step, Id::Welcome | Id::KeepReachable | Id::Repositories)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Welcome,
    PairPhone,
    KeepReachable,
    SignIn,
    Repositories,
    FirstAgent,
    /// A step a newer build wrote; kept across rollbacks so this build does
    /// not wipe the onboarding state or drop the newer build's record.
    Other(String),
}

impl Step {
    fn as_str(&self) -> &str {
        match self {
            Step::Welcome => "welcome",
            Step::PairPhone => "pair_phone",
            Step::KeepReachable => "keep_reachable",
            Step::SignIn => "sign_in",
            Step::Repositories => "repositories",
            Step::FirstAgent => "first_agent",
            Step::Other(name) => name,
        }
    }

    fn from_name(name: String) -> Self {
        match name.as_str() {
            "welcome" => Step::Welcome,
            "pair_phone" => Step::PairPhone,
            "keep_reachable" => Step::KeepReachable,
            "sign_in" => Step::SignIn,
            "repositories" => Step::Repositories,
            "first_agent" => Step::FirstAgent,
            _ => Step::Other(name),
        }
    }

    fn of(id: Id) -> Option<Step> {
        Some(match id {
            Id::Welcome => Step::Welcome,
            Id::PairPhone => Step::PairPhone,
            Id::KeepReachable => Step::KeepReachable,
            Id::SignIn => Step::SignIn,
            Id::Repositories => Step::Repositories,
            Id::FirstAgent => Step::FirstAgent,
            Id::Unspecified => return None,
        })
    }
}

impl Serialize for Step {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Step {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Step::from_name)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    confirmed: BTreeSet<Step>,
    skipped: BTreeSet<Step>,
    profiles: BTreeMap<Uuid, OfProfile>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct OfProfile {
    skipped: BTreeSet<Step>,
    /// The steps that were skipped when the person dismissed "Finish
    /// setting up": while every skipped step is among them, clients stop
    /// offering to finish.
    dismissed: BTreeSet<Step>,
    /// The profile's own steps the person said are done: home's first-agent
    /// card dismissed.
    confirmed: BTreeSet<Step>,
    /// The first agent on this host a paired device started.
    first_agent: Option<FirstAgent>,
    /// An agent here has finished a turn, which is when home offers the
    /// trial.
    turn_finished: bool,
    trial_dismissed: bool,
    /// Recent outside chats were brought in, which setup does once.
    brought_in: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct FirstAgent {
    agent: Uuid,
    device: String,
}

/// What the daemon knows that a profile's onboarding is derived from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// The install runs a supervisor, which a login item could start.
    pub supervised: bool,
    pub signed_in: bool,
    /// The relay said the account is on the free plan.
    pub free_plan: bool,
    /// The free trial the account can start, as its service said.
    pub trial_days: Option<u32>,
    /// The name of a phone the profile trusts.
    pub paired_phone: Option<String>,
    /// Where a phone could reach this machine.
    pub reach: wire::Reach,
}

/// What an answer leaves the daemon to do once it is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// Count the step, for usage.
    Step(Id, analytics::StepOutcome),
    /// Count the repositories kept and suggested, for usage.
    Repositories,
    /// Count an offer to sign in shown, for usage.
    OfferShown(analytics::OfferRole),
    /// Bring in the recent chats from outside amux.
    BringInChats,
    /// Look for those chats, unless that was done within this long.
    LookForChats(Duration),
}

/// The installation's onboarding state.
pub struct Onboarding {
    path: PathBuf,
    stored: Mutex<Stored>,
    /// Per profile, how many recent chats started outside amux each
    /// repository has: looked for in the background, never kept.
    found: Mutex<BTreeMap<Uuid, Vec<wire::RecentChats>>>,
    /// Rings whenever what is kept, or found, changes.
    changed: watch::Sender<()>,
}

impl Onboarding {
    /// What `<root>/onboarding.json` holds; a file that does not read is
    /// logged and taken as nothing kept.
    pub fn open(root: &Path) -> Onboarding {
        let path = root.join(ONBOARDING);
        Onboarding {
            stored: Mutex::new(read(&path)),
            path,
            found: Mutex::new(BTreeMap::new()),
            changed: watch::Sender::new(()),
        }
    }

    /// Moves whenever what is kept or found for any profile does.
    pub fn subscribe(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// The steps for `profile` as they stand.
    pub(crate) fn steps(&self, profile: ProfileId, facts: Facts) -> Vec<wire::OnboardingStep> {
        let stored = self.stored.lock().unwrap();
        let of_profile = stored.profiles.get(&profile).cloned().unwrap_or_default();
        STEPS
            .iter()
            .map(|&id| {
                let step = Step::of(id).expect("a named step");
                let skipped = if installation_wide(id) {
                    stored.skipped.contains(&step)
                } else {
                    of_profile.skipped.contains(&step)
                };
                let done = match id {
                    Id::PairPhone => facts.paired_phone.is_some(),
                    Id::SignIn => facts.signed_in,
                    Id::FirstAgent => {
                        of_profile.first_agent.is_some() || of_profile.confirmed.contains(&step)
                    }
                    _ => stored.confirmed.contains(&step),
                };
                let state = if id == Id::KeepReachable && !facts.supervised {
                    StepState::NotNeeded
                } else if done {
                    StepState::Done
                } else if skipped {
                    StepState::Skipped
                } else {
                    StepState::Needed
                };
                wire::OnboardingStep {
                    id: id as i32,
                    state: state as i32,
                }
            })
            .collect()
    }

    /// Whether every step skipped in `steps` was skipped when the person
    /// dismissed "Finish setting up" for `profile`.
    pub(crate) fn dismissed(&self, profile: ProfileId, steps: &[wire::OnboardingStep]) -> bool {
        let stored = self.stored.lock().unwrap();
        let Some(of_profile) = stored.profiles.get(&profile) else {
            return false;
        };
        !of_profile.dismissed.is_empty()
            && steps
                .iter()
                .filter(|step| step.state() == StepState::Skipped)
                .filter_map(|step| Step::of(step.id()))
                .all(|step| of_profile.dismissed.contains(&step))
    }

    /// The person dismissed "Finish setting up" for `profile`, putting off
    /// the steps in `needed` and leaving `skipped` skipped. One write, so
    /// the steps are never put off without the dismissal that put them off.
    fn dismiss(&self, profile: ProfileId, needed: &[Id], skipped: &[Id]) -> io::Result<()> {
        let skipped: BTreeSet<Step> = skipped.iter().filter_map(|id| Step::of(*id)).collect();
        self.change(|stored| {
            let mut moved = false;
            for &step in needed {
                moved |= put_off(stored, profile, step);
            }
            let of = stored.profiles.entry(profile).or_default();
            let mut next = skipped.clone();
            next.extend(
                of.dismissed
                    .iter()
                    .filter(|step| matches!(step, Step::Other(_)))
                    .cloned(),
            );
            !std::mem::replace(&mut of.dismissed, next.clone()).eq(&next) || moved
        })
    }

    /// The person confirmed a step that is done when they say so.
    pub(crate) fn confirm(&self, profile: ProfileId, id: Id) -> io::Result<()> {
        let Some(step) = Step::of(id) else {
            return Ok(());
        };
        self.change(|stored| {
            if installation_wide(id) {
                stored.skipped.remove(&step);
                return stored.confirmed.insert(step);
            }
            let of = stored.profiles.entry(profile).or_default();
            of.skipped.remove(&step);
            of.confirmed.insert(step)
        })
    }

    /// The person chose "Later" on a step.
    pub(crate) fn skip(&self, profile: ProfileId, step: Id) -> io::Result<()> {
        self.change(|stored| put_off(stored, profile, step))
    }

    /// `caller` had `made` started on this host. A person's agent started
    /// from a paired device, the phone or another computer, is what finishes
    /// the first-agent step: the first such is kept, for home to say where
    /// it came from. `name` is what this host calls a device.
    pub fn agent_made(
        &self,
        profile: ProfileId,
        caller: &Caller,
        made: &wire::Agent,
        name: impl FnOnce(HostId) -> String,
    ) -> io::Result<()> {
        let (
            Caller::Person {
                at: At::Paired(device),
                ..
            },
            Ok(agent),
        ) = (caller, Uuid::from_slice(&made.agent_id))
        else {
            return Ok(());
        };
        self.agent_from_device(profile, agent, &name(*device))
    }

    fn agent_from_device(&self, profile: ProfileId, agent: Uuid, device: &str) -> io::Result<()> {
        self.change(|stored| {
            let of = stored.profiles.entry(profile).or_default();
            if of.first_agent.is_some() {
                return false;
            }
            of.first_agent = Some(FirstAgent {
                agent,
                device: device.to_owned(),
            });
            true
        })
    }

    /// An agent of `profile` finished a turn.
    pub fn turn_finished(&self, profile: ProfileId) -> io::Result<()> {
        if self
            .stored
            .lock()
            .unwrap()
            .profiles
            .get(&profile)
            .is_some_and(|of| of.turn_finished)
        {
            return Ok(());
        }
        self.change(|stored| {
            let of = stored.profiles.entry(profile).or_default();
            !std::mem::replace(&mut of.turn_finished, true)
        })
    }

    /// Home's trial card dismissed, for good.
    pub(crate) fn dismiss_trial(&self, profile: ProfileId) -> io::Result<()> {
        self.change(|stored| {
            let of = stored.profiles.entry(profile).or_default();
            !std::mem::replace(&mut of.trial_dismissed, true)
        })
    }

    /// Marks `profile`'s recent chats as brought in: true the first time
    /// only, so setup brings them in once.
    pub(crate) fn bring_in(&self, profile: ProfileId) -> io::Result<bool> {
        let mut first = false;
        self.change(|stored| {
            let of = stored.profiles.entry(profile).or_default();
            first = !std::mem::replace(&mut of.brought_in, true);
            first
        })?;
        Ok(first)
    }

    fn brought_in(&self, profile: ProfileId) -> bool {
        let stored = self.stored.lock().unwrap();
        let of = stored.profiles.get(&profile);
        of.is_some_and(|of| of.brought_in)
    }

    /// Where `profile` stands on what is kept for home: the first agent a
    /// device started, whether to offer the trial on the free plan, and
    /// the recent chats there are to bring in.
    fn home_facts(
        &self,
        profile: ProfileId,
    ) -> (Option<wire::FirstAgent>, bool, Vec<wire::RecentChats>) {
        let stored = self.stored.lock().unwrap();
        let of = stored.profiles.get(&profile).cloned().unwrap_or_default();
        drop(stored);
        let first = of.first_agent.map(|first| wire::FirstAgent {
            agent_id: first.agent.as_bytes().to_vec(),
            device_name: first.device,
        });
        let found = match of.brought_in {
            true => Vec::new(),
            false => self
                .found
                .lock()
                .unwrap()
                .get(&profile)
                .cloned()
                .unwrap_or_default(),
        };
        (first, of.turn_finished && !of.trial_dismissed, found)
    }

    /// The recent chats there are to bring in for `profile`, as just looked
    /// for.
    pub fn found(&self, profile: ProfileId, chats: Vec<wire::RecentChats>) {
        let moved = self.found.lock().unwrap().insert(profile, chats.clone()) != Some(chats);
        if moved {
            self.changed.send_replace(());
        }
    }

    /// `profile`'s onboarding as it stands.
    pub fn view(&self, profile: ProfileId, facts: &Facts) -> wire::Onboarding {
        let steps = self.steps(profile, facts.clone());
        let (first_agent, turn_finished, found) = self.home_facts(profile);
        wire::Onboarding {
            profile_id: profile.as_bytes().to_vec(),
            dismissed: self.dismissed(profile, &steps),
            steps,
            reach: Some(facts.reach.clone()),
            paired_phone: facts.paired_phone.clone().unwrap_or_default(),
            first_agent,
            trial_days: facts
                .trial_days
                .filter(|_| facts.signed_in && facts.free_plan && turn_finished)
                .unwrap_or(0),
            recent_chats: found,
        }
    }

    /// Takes a client's answer to a step and says what it leaves to do. A
    /// step the daemon sees happen (pairing a phone, signing in, the first
    /// agent) is done only when it happens; a client may skip it.
    pub fn answer(
        &self,
        profile: ProfileId,
        answer: Option<&Answer>,
        facts: &Facts,
    ) -> Result<Vec<Follow>, ProfileRefusal> {
        use analytics::StepOutcome;
        let step = |raw: i32| match Id::try_from(raw) {
            Ok(Id::Unspecified) | Err(_) => Err(bad_answer("the answer names no step")),
            Ok(step) => Ok(step),
        };
        fn kept<T>(result: io::Result<T>) -> Result<T, ProfileRefusal> {
            result.map_err(ProfileRefusal::failed)
        }
        Ok(match answer {
            Some(Answer::Done(raw)) => {
                let done = step(*raw)?;
                if !confirmed_by_person(done) {
                    return Err(bad_answer(
                        "that step is done when it happens, not when a client says so",
                    ));
                }
                kept(self.confirm(profile, done))?;
                vec![Follow::Step(done, StepOutcome::Done)]
            }
            Some(Answer::RepositoriesKept(answer)) => {
                kept(self.confirm(profile, Id::Repositories))?;
                let mut follow = vec![Follow::Step(Id::Repositories, StepOutcome::Done)];
                if answer.bring_in_recent_chats && kept(self.bring_in(profile))? {
                    follow.push(Follow::BringInChats);
                }
                follow.push(Follow::Repositories);
                follow
            }
            Some(Answer::Skip(raw)) => {
                let skipped = step(*raw)?;
                kept(self.skip(profile, skipped))?;
                vec![Follow::Step(skipped, StepOutcome::Skipped)]
            }
            Some(Answer::Shown(raw)) => {
                let shown = step(*raw)?;
                let mut follow = vec![Follow::Step(shown, StepOutcome::Shown)];
                // Listed from the first screen on, so Repositories has the
                // chats to bring in and the places they ran in when it
                // opens, and again there, since the person may have signed in
                // to an agent on the way. The entry tells the client when
                // either moves.
                if !self.brought_in(profile) {
                    follow.push(Follow::LookForChats(match shown {
                        Id::Repositories => Duration::ZERO,
                        _ => crate::outside::FRESH,
                    }));
                }
                follow
            }
            Some(Answer::SignInOfferShown(raw)) => {
                vec![Follow::OfferShown(match wire::OfferRole::try_from(*raw) {
                    Ok(wire::OfferRole::Offerer) => analytics::OfferRole::Offerer,
                    Ok(wire::OfferRole::Receiver) => analytics::OfferRole::Receiver,
                    _ => return Err(bad_answer("the answer names no side of an offer")),
                })]
            }
            Some(Answer::DismissTrialOffer(_)) => {
                kept(self.dismiss_trial(profile))?;
                Vec::new()
            }
            Some(Answer::Dismiss(_)) => {
                let mut follow = Vec::new();
                let (mut needed, mut skipped) = (Vec::new(), Vec::new());
                for step in self.steps(profile, facts.clone()) {
                    match step.state() {
                        StepState::Needed => {
                            needed.push(step.id());
                            follow.push(Follow::Step(step.id(), StepOutcome::Skipped));
                        }
                        StepState::Skipped => {}
                        _ => continue,
                    }
                    skipped.push(step.id());
                }
                kept(self.dismiss(profile, &needed, &skipped))?;
                follow
            }
            None => return Err(bad_answer("the request carries no answer")),
        })
    }

    /// Changes what is kept, writing it and ringing only when `change` says
    /// it moved anything.
    fn change(&self, change: impl FnOnce(&mut Stored) -> bool) -> io::Result<()> {
        let mut stored = self.stored.lock().unwrap();
        let mut next = stored.clone();
        if !change(&mut next) {
            return Ok(());
        }
        write(&self.path, &next)?;
        *stored = next;
        drop(stored);
        self.changed.send_replace(());
        Ok(())
    }
}

/// Puts off `step`, for the installation or for `profile` as the step is
/// kept: whether it was not put off already.
fn put_off(stored: &mut Stored, profile: ProfileId, step: Id) -> bool {
    let Some(named) = Step::of(step) else {
        return false;
    };
    match installation_wide(step) {
        true => stored.skipped.insert(named),
        false => stored
            .profiles
            .entry(profile)
            .or_default()
            .skipped
            .insert(named),
    }
}

fn read(path: &Path) -> Stored {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            tracing::warn!(%error, path = %path.display(), "the onboarding state does not read");
            Stored::default()
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Stored::default(),
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "reading the onboarding state");
            Stored::default()
        }
    }
}

fn write(path: &Path, stored: &Stored) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(stored).map_err(io::Error::other)?;
    crate::install::write_durably(path, &bytes)
}

/// Where a phone could reach this machine, from the addresses a pairing
/// code would name. A listener on loopback alone (a test network's) counts
/// as nearby: whatever dials it is on this machine.
fn reach(runtime: &ProfileRuntime) -> wire::Reach {
    let addrs = runtime
        .edge()
        .map(|edge| edge.invitation_reach().1)
        .unwrap_or_default();
    wire::Reach {
        private_address: addrs.iter().any(|ip| ip.is_private() || ip.is_loopback()),
        tailscale_address: addrs
            .iter()
            .find(|ip| link_layer::pairing::qr::is_tailscale(ip))
            .map(ToString::to_string)
            .unwrap_or_default(),
    }
}

/// What a client answers that the daemon cannot take.
fn bad_answer(why: &str) -> ProfileRefusal {
    ProfileRefusal::BadAnswer(why.to_owned())
}

fn usage_step(step: Id) -> Option<analytics::Step> {
    Some(match step {
        Id::Welcome => analytics::Step::Welcome,
        Id::PairPhone => analytics::Step::PairPhone,
        Id::KeepReachable => analytics::Step::KeepReachable,
        Id::SignIn => analytics::Step::SignIn,
        Id::Repositories => analytics::Step::Repositories,
        Id::FirstAgent => analytics::Step::FirstAgent,
        Id::Unspecified => return None,
    })
}

/// A profile named by its id's bytes, or none when they are empty.
fn named(bytes: &[u8]) -> Result<Option<ProfileId>, ProfileRefusal> {
    if bytes.is_empty() {
        return Ok(None);
    }
    Uuid::from_slice(bytes)
        .map(Some)
        .map_err(|_| bad_answer("a profile id is 16 bytes"))
}

impl Registry {
    /// The profile `wanted` names, or the oldest, which a bare `amux`
    /// opens.
    fn onboarding_runtime(
        installation: &Installation,
        wanted: Option<ProfileId>,
    ) -> Result<Arc<ProfileRuntime>, ProfileRefusal> {
        let hosted = installation.hosted.lock().unwrap();
        match wanted {
            Some(id) => hosted.get(&id).ok_or(ProfileRefusal::NoProfile(id)),
            None => hosted
                .values()
                .min_by_key(|hosted| (hosted.entry.created_ms, hosted.entry.id))
                .ok_or(ProfileRefusal::Stopping),
        }
        .map(|hosted| hosted.runtime.clone())
    }

    fn onboarding_facts(installation: &Installation, runtime: &ProfileRuntime) -> Facts {
        let edge = runtime.edge();
        let cloud = edge.as_ref().map(|edge| edge.cloud());
        Facts {
            supervised: installation.settings.supervised(),
            signed_in: cloud
                .as_ref()
                .is_some_and(|cloud| cloud.signed_in() == Some(true)),
            free_plan: cloud
                .as_ref()
                .and_then(|cloud| cloud.connected())
                .is_some_and(|(tier, _)| tier == crate::Tier::Free),
            trial_days: edge
                .and_then(|edge| edge.account().record())
                .and_then(|record| record.trial_days),
            paired_phone: runtime.trusted_phone_name(),
            reach: reach(runtime),
        }
    }

    fn onboarding_of(installation: &Installation, runtime: &ProfileRuntime) -> wire::Onboarding {
        let facts = Self::onboarding_facts(installation, runtime);
        installation.onboarding.view(runtime.profile(), &facts)
    }

    /// A profile's onboarding steps as they stand: the oldest profile's when
    /// it names none.
    pub fn onboarding(
        &self,
        profile: Option<ProfileId>,
    ) -> Result<wire::Onboarding, ProfileRefusal> {
        let installation = self.installation()?;
        let runtime = Self::onboarding_runtime(&installation, profile)?;
        Ok(Self::onboarding_of(&installation, &runtime))
    }

    /// A profile's onboarding steps now and each time they change, until
    /// the receiver is dropped or the profile goes.
    pub fn subscribe_onboarding(
        &self,
        profile: Option<ProfileId>,
    ) -> Result<mpsc::Receiver<wire::Onboarding>, ProfileRefusal> {
        let installation = self.installation()?;
        let runtime = Self::onboarding_runtime(&installation, profile)?;
        let profile = runtime.profile();
        // What the steps derive from: the answers kept, the profile list
        // (which moves on every sign-in and sign-out) and the hosts the
        // profile trusts.
        let mut answered = installation.onboarding.subscribe();
        let mut moved = installation.moved.subscribe();
        let mut hosts = runtime.subscribe_hosts();
        let installation = Arc::downgrade(&installation);
        let runtime = Arc::downgrade(&runtime);
        let (sent, received) = mpsc::channel(4);
        tokio::spawn(async move {
            let mut last = None;
            loop {
                answered.borrow_and_update();
                moved.borrow_and_update();
                hosts.borrow_and_update();
                let (Some(installation), Some(runtime)) =
                    (installation.upgrade(), runtime.upgrade())
                else {
                    return;
                };
                if !installation.hosted.lock().unwrap().contains_key(&profile) {
                    return;
                }
                let now = Self::onboarding_of(&installation, &runtime);
                drop((installation, runtime));
                if last.as_ref() != Some(&now) {
                    if sent.send(now.clone()).await.is_err() {
                        return;
                    }
                    last = Some(now);
                }
                let changed = tokio::select! {
                    changed = answered.changed() => changed.is_ok(),
                    changed = moved.changed() => changed.is_ok(),
                    changed = hosts.changed() => changed.is_ok(),
                    () = sent.closed() => false,
                };
                if !changed {
                    return;
                }
            }
        });
        Ok(received)
    }

    /// Takes a client's answer to a step ([`Onboarding::answer`]) and says
    /// where the steps stand after it. `surface` is the client answering,
    /// for the usage count.
    pub fn answer_onboarding(
        &self,
        request: &wire::AnswerOnboardingRequest,
        surface: analytics::Client,
    ) -> Result<wire::Onboarding, ProfileRefusal> {
        let installation = self.installation()?;
        let runtime = Self::onboarding_runtime(&installation, named(&request.profile_id)?)?;
        let facts = Self::onboarding_facts(&installation, &runtime);
        let follow =
            installation
                .onboarding
                .answer(runtime.profile(), request.answer.as_ref(), &facts)?;
        for follow in follow {
            follow_up(&runtime, follow, surface);
        }
        Ok(Self::onboarding_of(&installation, &runtime))
    }
}

/// Does what an answer left to do.
fn follow_up(runtime: &Arc<ProfileRuntime>, follow: Follow, surface: analytics::Client) {
    match follow {
        Follow::Step(step, outcome) => {
            if let Some(step) = usage_step(step) {
                runtime
                    .analytics()
                    .record(analytics::Event::OnboardingStep {
                        step,
                        outcome,
                        surface,
                    });
            }
        }
        Follow::Repositories => {
            let pinned = u32::try_from(runtime.launch().repositories.len()).unwrap_or(u32::MAX);
            // What the step offered to keep. The host's entry no longer
            // lists as history those the step just pinned, so it cannot
            // say how many there were.
            let home = runtime.roots().home.clone();
            let runtime = runtime.clone();
            tokio::task::spawn_blocking(move || {
                let suggested = runtime.outside.repositories(home.as_deref()).len();
                runtime
                    .analytics()
                    .record(analytics::Event::RepositoriesChosen {
                        kept: pinned,
                        suggested: u32::try_from(suggested).unwrap_or(u32::MAX),
                    });
            });
        }
        Follow::OfferShown(role) => runtime.analytics().record(analytics::Event::SignInOffer {
            role,
            outcome: analytics::OfferOutcome::Shown,
        }),
        Follow::BringInChats => {
            tokio::spawn(runtime.clone().bring_in_recent_chats());
        }
        Follow::LookForChats(fresh) => runtime.look_for_outside_chats(fresh),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states(onboarding: &Onboarding, profile: ProfileId, facts: &Facts) -> Vec<StepState> {
        onboarding
            .steps(profile, facts.clone())
            .iter()
            .map(|step| step.state())
            .collect()
    }

    #[test]
    fn steps_are_derived_and_only_answers_are_kept() {
        use StepState::{Done, Needed, NotNeeded, Skipped};
        let dir = tempfile::tempdir().unwrap();
        let onboarding = Onboarding::open(dir.path());
        let (desk, work) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let supervised = Facts {
            supervised: true,
            ..Facts::default()
        };
        assert_eq!(states(&onboarding, desk, &supervised), [Needed; 6]);
        assert_eq!(
            states(&onboarding, desk, &Facts::default())[2],
            NotNeeded,
            "nothing to start at login without a supervisor"
        );

        onboarding.skip(desk, Id::PairPhone).unwrap();
        onboarding.skip(desk, Id::Repositories).unwrap();
        onboarding.confirm(desk, Id::Welcome).unwrap();
        onboarding
            .agent_from_device(desk, Uuid::from_u128(9), "Ada's iPhone")
            .unwrap();
        let facts = Facts {
            signed_in: true,
            ..supervised.clone()
        };
        assert_eq!(
            states(&onboarding, desk, &facts),
            [Done, Skipped, Needed, Done, Skipped, Done]
        );
        // A confirmation of the installation's settings is the
        // installation's; a skip of a profile's own step is that profile's.
        assert_eq!(
            states(&onboarding, work, &supervised),
            [Done, Needed, Needed, Needed, Skipped, Needed]
        );
        // Dismissing home's card is that profile's.
        onboarding.confirm(work, Id::FirstAgent).unwrap();
        assert_eq!(states(&onboarding, work, &supervised)[5], Done);
        // Pairing a phone after skipping it is done.
        let paired = Facts {
            paired_phone: Some("Ada's iPhone".into()),
            ..facts.clone()
        };
        assert_eq!(states(&onboarding, desk, &paired)[1], Done);

        // All of it survives a restart.
        let again = Onboarding::open(dir.path());
        assert_eq!(
            states(&again, desk, &facts),
            [Done, Skipped, Needed, Done, Skipped, Done]
        );
        // Confirming a skipped step makes it done.
        again.confirm(desk, Id::Repositories).unwrap();
        assert_eq!(states(&again, desk, &facts)[4], Done);

        // Dismissing covers the steps skipped then; one skipped after
        // brings finishing back.
        let steps = again.steps(desk, facts.clone());
        assert!(!again.dismissed(desk, &steps));
        again.dismiss(desk, &[], &[Id::PairPhone]).unwrap();
        assert!(again.dismissed(desk, &steps));
        again.skip(desk, Id::KeepReachable).unwrap();
        assert!(!again.dismissed(desk, &again.steps(desk, facts)));
        assert!(!again.dismissed(work, &again.steps(work, supervised)));
    }

    /// An answer moves what is kept and says what is left to do: the count
    /// of the step, and the chats setup brings in once.
    #[test]
    fn an_answer_says_what_it_leaves_to_do() {
        use analytics::StepOutcome::{Done, Shown, Skipped};
        let dir = tempfile::tempdir().unwrap();
        let onboarding = Onboarding::open(dir.path());
        let desk = Uuid::from_u128(1);
        let facts = Facts::default();
        let answer = |answer: Answer| onboarding.answer(desk, Some(&answer), &facts);
        let kept = || {
            Answer::RepositoriesKept(wire::RepositoriesKept {
                bring_in_recent_chats: true,
            })
        };

        assert_eq!(
            answer(Answer::Shown(Id::Repositories as i32)).unwrap(),
            [
                Follow::Step(Id::Repositories, Shown),
                Follow::LookForChats(Duration::ZERO)
            ]
        );
        assert_eq!(
            answer(kept()).unwrap(),
            [
                Follow::Step(Id::Repositories, Done),
                Follow::BringInChats,
                Follow::Repositories
            ]
        );
        assert_eq!(
            answer(kept()).unwrap(),
            [Follow::Step(Id::Repositories, Done), Follow::Repositories],
            "brought in once"
        );
        assert!(matches!(
            answer(Answer::Done(Id::SignIn as i32)),
            Err(ProfileRefusal::BadAnswer(_))
        ));
        assert_eq!(
            answer(Answer::Dismiss(wire::Empty {})).unwrap(),
            [
                Follow::Step(Id::Welcome, Skipped),
                Follow::Step(Id::PairPhone, Skipped),
                Follow::Step(Id::SignIn, Skipped),
                Follow::Step(Id::FirstAgent, Skipped)
            ]
        );
        assert!(onboarding.view(desk, &facts).dismissed);
    }

    /// The first agent a device started is kept, not a later one; the
    /// trial is offered once a turn has finished, until dismissed; recent
    /// chats are brought in once.
    #[test]
    fn home_facts_are_kept_once() {
        let dir = tempfile::tempdir().unwrap();
        let onboarding = Onboarding::open(dir.path());
        let desk = Uuid::from_u128(1);
        let (first, later) = (Uuid::from_u128(7), Uuid::from_u128(8));
        onboarding
            .agent_from_device(desk, first, "Ada's iPhone")
            .unwrap();
        onboarding
            .agent_from_device(desk, later, "Ada's iPad")
            .unwrap();
        let (agent, trial, found) = onboarding.home_facts(desk);
        assert_eq!(
            agent,
            Some(wire::FirstAgent {
                agent_id: first.as_bytes().to_vec(),
                device_name: "Ada's iPhone".into(),
            })
        );
        assert!(!trial && found.is_empty());

        onboarding.turn_finished(desk).unwrap();
        assert!(onboarding.home_facts(desk).1, "a turn finished");
        onboarding.dismiss_trial(desk).unwrap();
        assert!(!onboarding.home_facts(desk).1, "dismissed for good");

        let recent = vec![wire::RecentChats {
            folder: "/src/app".into(),
            chats: 3,
        }];
        onboarding.found(desk, recent.clone());
        assert_eq!(onboarding.home_facts(desk).2, recent);
        assert!(onboarding.bring_in(desk).unwrap(), "the first time");
        assert!(!onboarding.bring_in(desk).unwrap(), "only once");
        assert!(
            onboarding.home_facts(desk).2.is_empty(),
            "no box once they are in"
        );
        let again = Onboarding::open(dir.path());
        assert!(!again.bring_in(desk).unwrap(), "across a restart too");
    }

    #[test]
    fn unknown_steps_in_onboarding_json_survive_open_and_dismiss() {
        let dir = tempfile::tempdir().unwrap();
        let desk = Uuid::from_u128(1);
        let initial = serde_json::json!({
            "confirmed": ["welcome", "future_step"],
            "skipped": [],
            "profiles": {
                desk.to_string(): {
                    "skipped": ["future_profile_step"],
                    "dismissed": ["future_profile_step"]
                }
            }
        });
        std::fs::write(
            dir.path().join(ONBOARDING),
            serde_json::to_vec(&initial).unwrap(),
        )
        .unwrap();

        let onboarding = Onboarding::open(dir.path());
        onboarding
            .answer(
                desk,
                Some(&Answer::Dismiss(wire::Empty {})),
                &Facts::default(),
            )
            .unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join(ONBOARDING)).unwrap()).unwrap();
        assert!(
            saved["confirmed"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "future_step"),
            "unknown installation step survived: {saved}"
        );
        let profile = &saved["profiles"][desk.to_string()];
        assert!(
            profile["skipped"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "future_profile_step"),
            "unknown profile step survived in skipped: {saved}"
        );
        assert!(
            profile["dismissed"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "future_profile_step"),
            "unknown profile step survived in dismissed: {saved}"
        );
    }
}
