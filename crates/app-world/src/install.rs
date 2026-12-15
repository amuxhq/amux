//! What a device's profiles share: the installation, which an app reaches
//! above any of them.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;

use app_core::kit::Response;
use futures_util::Stream;
use futures_util::stream::poll_fn;
use node::host_settings::HostSettings;
use node::onboarding::{Facts, Onboarding};
use node::profiles::{self, ProfileEntry};
use node::sign_in::Asking;
use node::{Account, AccountState, ProfileId, ProfileRefusal, ProfileState, SettingsOptions, Tier};
use settings::experiments::{Enabled, Experiment};
use uuid::Uuid;
use wire::answer_onboarding_request::Answer;

use crate::cloud::Cloud;
use crate::here::Here;

pub(crate) struct Install {
    /// What a test calls the device, and what it calls itself.
    pub(crate) name: String,
    pub(crate) settings: Rc<HostSettings>,
    /// Rises as the settings change.
    pub(crate) changes: Cell<u64>,
    pub(crate) onboarding: Onboarding,
    pub(crate) experiments: Enabled,
    /// Follows agents and runs none.
    pub(crate) phone: bool,
    /// The account service it asks.
    pub(crate) cloud: Cloud,
    /// Sign-ins that asked whether a profile's own data goes to the account.
    pub(crate) asking: Asking,
    /// Held while a sign-in finds its profile and changes it.
    pub(crate) changing: tokio::sync::Mutex<()>,
    /// The account of each profile it has or had.
    pub(crate) accounts: RefCell<BTreeMap<ProfileId, Arc<Account>>>,
    /// An agent of this profile finished a turn.
    pub(crate) turn_ended: RefCell<BTreeSet<ProfileId>>,
    /// The profiles it has, oldest first.
    pub(crate) profiles: RefCell<Vec<ProfileEntry>>,
    /// Rises as the list of them moves.
    pub(crate) moved: Cell<u64>,
    /// How many apps have been opened on it, to tell them apart.
    pub(crate) apps: Cell<usize>,
    /// Nobody has set it up yet. Otherwise each profile's setup was walked
    /// through, every step put off, before anything looks at it, so an app
    /// opens at home as it does after the first time.
    pub(crate) first_run: Cell<bool>,
    pub(crate) walked: RefCell<BTreeSet<ProfileId>>,
}

impl Install {
    /// A device's, its files under `dir`.
    pub(crate) fn new(
        name: &str,
        dir: &Path,
        running: &[&'static Experiment],
        phone: bool,
        cloud: Cloud,
    ) -> Self {
        let home = dir.join("home");
        fs::create_dir_all(&home).expect("a home for the machine");
        let settings = HostSettings::new(SettingsOptions {
            home: Some(home),
            ..SettingsOptions::default()
        });
        Self {
            name: name.to_owned(),
            settings: Rc::new(settings),
            changes: Cell::new(0),
            onboarding: Onboarding::open(dir),
            experiments: Enabled::of(running),
            phone,
            cloud,
            asking: Asking::default(),
            changing: tokio::sync::Mutex::default(),
            accounts: RefCell::default(),
            turn_ended: RefCell::default(),
            profiles: RefCell::default(),
            moved: Cell::new(0),
            apps: Cell::new(0),
            first_run: Cell::new(false),
            walked: RefCell::default(),
        }
    }

    pub(crate) fn platform(&self) -> wire::Platform {
        match self.phone {
            true => wire::Platform::Ios,
            false => wire::Platform::Macos,
        }
    }

    pub(crate) fn has(&self, profile: ProfileId) -> bool {
        self.profiles
            .borrow()
            .iter()
            .any(|entry| entry.id == profile)
    }

    pub(crate) fn moved(&self) {
        self.moved.set(self.moved.get() + 1);
    }

    /// The profiles as an app reads them.
    pub(crate) fn listed(&self) -> Vec<wire::Profile> {
        let accounts = self.accounts.borrow();
        let listed = |entry: &ProfileEntry| {
            let account = &accounts[&entry.id];
            node::profile_info(ProfileState {
                id: entry.id,
                label: entry.label.clone(),
                // Nothing connects to it, and a place under the world's own
                // folder would read differently each run of one seed.
                socket: node::profile_dir(Path::new(&self.name), entry.id)
                    .join(node::PROFILE_SOCKET),
                account: account.record().map(|record| AccountState {
                    subject: record.subject,
                    name: record.name,
                    email: record.email,
                    picture: record.picture,
                }),
                cloud: self.cloud.standing(account),
            })
        };
        self.profiles.borrow().iter().map(listed).collect()
    }

    pub(crate) fn profile(&self, id: ProfileId) -> Option<wire::Profile> {
        let mut listed = self.listed().into_iter();
        listed.rfind(|profile| profile.id == id.as_bytes())
    }
}

/// The profile or host a request names by its id's bytes.
pub(crate) fn named(bytes: &[u8]) -> ProfileId {
    Uuid::from_slice(bytes).expect("an app names one by the id it was given")
}

type Refused<T> = Result<T, wire::Error>;

/// The list of profiles, now and whenever it moves.
pub(crate) fn profiles(here: Here) -> impl Stream<Item = Refused<Response>> {
    let mut said = None;
    poll_fn(move |_| {
        let install = &here.shell.install;
        let now = Some(install.moved.get());
        if said == now {
            return Poll::Pending;
        }
        said = now;
        let profiles = install.listed();
        let listed = wire::SubscribeProfilesResponse { profiles };
        Poll::Ready(Some(Ok(Response::Profiles(Box::new(listed)))))
    })
}

pub(crate) fn create(
    here: &Here,
    request: &wire::CreateProfileRequest,
) -> wire::CreateProfileResponse {
    let label = profiles::label(request.label.as_deref());
    let at = here.act(|inside| inside.add_profile(&here.shell.install, label));
    let id = here.look(|inside| Uuid::from_bytes(inside.devices[at].shell.id.0));
    let profile = here.shell.install.profile(id);
    wire::CreateProfileResponse { profile }
}

pub(crate) fn rename(
    here: &Here,
    request: &wire::RenameProfileRequest,
) -> Refused<wire::RenameProfileResponse> {
    let install = &here.shell.install;
    let id = named(&request.profile_id);
    let renamed = profiles::renamed(&install.profiles.borrow(), id, &request.name);
    let renamed = renamed.map_err(|refusal| refusal.to_wire())?;
    for entry in &mut *install.profiles.borrow_mut() {
        if entry.id == id {
            *entry = renamed.clone();
        }
    }
    install.moved();
    here.nudge();
    let profile = install.profile(id);
    Ok(wire::RenameProfileResponse { profile })
}

pub(crate) fn delete(
    here: &Here,
    request: &wire::DeleteProfileRequest,
) -> Refused<wire::DeleteProfileResponse> {
    let install = &here.shell.install;
    let id = named(&request.profile_id);
    let agents_run = here.look(|inside| inside.agents_run(id));
    profiles::may_delete(&install.profiles.borrow(), id, agents_run)
        .map_err(|refusal| refusal.to_wire())?;
    // Let go of outside the world, as they tell it.
    let lost = here.act(|inside| inside.delete_profile(install, id));
    drop(lost);
    Ok(wire::DeleteProfileResponse {})
}

/// The profile a setup call is about: the one it names, or the oldest.
fn setting_up(here: &Here, wanted: &[u8]) -> Refused<ProfileId> {
    let install = &here.shell.install;
    if wanted.is_empty() {
        return Ok(install.profiles.borrow()[0].id);
    }
    there(here, wanted)
}

/// The profile a call names, while the device has it.
pub(crate) fn there(here: &Here, wanted: &[u8]) -> Refused<ProfileId> {
    let id = named(wanted);
    let found = here.shell.install.has(id).then_some(id);
    found.ok_or_else(|| ProfileRefusal::NoProfile(id).to_wire())
}

/// On a device that is not on its first run, the profile's setup was
/// walked through before, every step put off and the offer to finish them
/// dismissed, as the daemon's own answer leaves it.
fn walked_through(here: &Here, profile: ProfileId) {
    let install = &here.shell.install;
    if install.first_run.get() || !install.walked.borrow_mut().insert(profile) {
        return;
    }
    // Dismissing what is left to finish puts off every step still needed.
    let dismiss = Answer::Dismiss(wire::Empty {});
    let answered = install
        .onboarding
        .answer(profile, Some(&dismiss), &facts(here, profile));
    answered.expect("what setup keeps is written");
}

/// What the profile's setup is derived from.
fn facts(here: &Here, profile: ProfileId) -> Facts {
    let phone = |host: &store::TrustedHost| {
        wire::Platform::try_from(host.platform).is_ok_and(wire::Platform::is_phone)
    };
    let trusted = here.look(|inside| {
        let at = inside.device_of(profile).expect("the profile is there");
        inside.net.read_held(at, |store| store.trusted_hosts())
    });
    let trusted = trusted.expect("the store reads");
    let install = &here.shell.install;
    // Kept once somebody looks, as writing it costs more than a test that
    // has nothing to do with setup.
    if install.turn_ended.borrow_mut().remove(&profile) {
        let kept = install.onboarding.turn_finished(profile);
        kept.expect("what setup keeps is written");
    }
    let account = install.accounts.borrow()[&profile].clone();
    let standing = install.cloud.standing(&account);
    Facts {
        supervised: here.shell.settings.supervised(),
        signed_in: standing.signed_in() == Some(true),
        free_plan: standing
            .connected()
            .is_some_and(|(tier, _)| tier == Tier::Free),
        trial_days: account.record().and_then(|record| record.trial_days),
        paired_phone: trusted.into_iter().find(phone).map(|host| host.name),
        reach: wire::Reach {
            private_address: true,
            ..wire::Reach::default()
        },
    }
}

/// A profile's setup, now and whenever it moves, until the profile goes.
pub(crate) fn setup(
    here: Here,
    request: &wire::SubscribeOnboardingRequest,
) -> impl Stream<Item = Refused<Response>> + use<> {
    let mut profile = Some(setting_up(&here, &request.profile_id));
    let mut said = None;
    // What the steps derive from, as the daemon watches it: what setup
    // keeps, and the facts. Each poll reads the facts again, as the world
    // tells nobody when they move, but works out the steps only when either
    // did.
    let mut kept = here.shell.install.onboarding.subscribe();
    let mut from = None;
    poll_fn(move |_| {
        let id = match &profile {
            Some(Ok(id)) if here.shell.install.has(*id) => *id,
            Some(Err(_)) => {
                let refused = profile.take().and_then(Result::err);
                return Poll::Ready(refused.map(Err));
            }
            _ => return Poll::Ready(None),
        };
        walked_through(&here, id);
        let facts = facts(&here, id);
        let moved = kept
            .has_changed()
            .expect("setup is kept while its device is");
        kept.mark_unchanged();
        if !moved && from.as_ref() == Some(&facts) {
            return Poll::Pending;
        }
        let now = here.shell.install.onboarding.view(id, &facts);
        from = Some(facts);
        if said.as_ref() == Some(&now) {
            return Poll::Pending;
        }
        said = Some(now.clone());
        let onboarding = Some(now);
        let response = wire::SubscribeOnboardingResponse { onboarding };
        Poll::Ready(Some(Ok(Response::Setup(Box::new(response)))))
    })
}

pub(crate) fn answer_setup(
    here: &Here,
    request: &wire::AnswerOnboardingRequest,
) -> Refused<wire::AnswerOnboardingResponse> {
    let profile = setting_up(here, &request.profile_id)?;
    walked_through(here, profile);
    let onboarding = &here.shell.install.onboarding;
    let facts = facts(here, profile);
    // What is left to do is to count the step and to look for chats held
    // outside amux, and there are none here.
    onboarding
        .answer(profile, request.answer.as_ref(), &facts)
        .map_err(|refusal| refusal.to_wire())?;
    here.nudge();
    let onboarding = Some(onboarding.view(profile, &facts));
    Ok(wire::AnswerOnboardingResponse { onboarding })
}
