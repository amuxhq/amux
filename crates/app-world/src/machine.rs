//! A device in a world, as a test uses it: what is on it, and what its
//! agents do.

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use app_core::kit::ChatId;
use daemon_core::AgentId;
use models::net::Step;
use node::handle::Host as _;
use node::{At, Caller, CallingAgent, HostId, Surface, create, own_agents, pairing, relay};
use prost::Message as _;
use serde_json::json;
use store::{AgentRow, Sqlite};
use ui_state::AgentKey;

use crate::cloud::SERVICE;
use crate::here::Here;
use crate::inside::{Device, Inside};
use crate::sandboxes::Sandboxes;
use crate::secrets::Secrets;
use crate::shell::Shell;
use crate::{Place, gits, install, says};

/// How far back a test looks for what an agent was told.
const MOST_ITEMS: u32 = 10_000;

/// A device, in one of its profiles. Small to pass about: it says which one,
/// and the world holds it.
#[derive(Clone, Copy, Debug)]
pub struct Machine {
    pub(crate) place: Place,
    pub(crate) at: usize,
}

impl Machine {
    pub(crate) fn new(place: Place, at: usize) -> Self {
        Self { place, at }
    }

    pub(crate) fn here(&self) -> Here {
        Here::new(self.place, self.at)
    }

    pub(crate) fn with<R>(&self, f: impl FnOnce(&mut Inside) -> R) -> R {
        self.place.with(f)
    }

    /// Nobody has set the device up yet: an app opened on it walks through
    /// setting up. Said before any app is.
    pub fn first_run(&self) {
        self.here().shell.install.first_run.set(true);
    }

    /// Adds a profile to the device: the device in it.
    pub fn add_profile(&self, label: &str) -> Machine {
        let at = self.place.with(|inside| {
            let install = inside.devices[self.at].shell.install.clone();
            inside.add_profile(&install, label)
        });
        self.place.work();
        self.place.settle();
        Machine { at, ..*self }
    }

    /// The device in the profile of this id.
    pub fn in_profile(&self, id: &[u8]) -> Machine {
        let at = self.place.with(|inside| {
            let install = &inside.devices[self.at].shell.install;
            let is = |device: &Device| {
                device.shell.id.0 == *id && Rc::ptr_eq(&device.shell.install, install)
            };
            inside.devices.iter().position(is)
        });
        Machine {
            at: at.expect("the device has or had the profile"),
            ..*self
        }
    }

    /// Somebody removes this profile from the device, with no app open.
    pub fn remove_profile(&self) {
        let request = wire::DeleteProfileRequest {
            profile_id: self.profile(),
        };
        let removed = install::delete(&self.here(), &request);
        removed.unwrap_or_else(|error| panic!("the profile goes: {}", error.message));
        self.place.work();
        self.place.settle();
    }

    /// Somebody signs the profile in, with no app open.
    pub fn sign_in(&self, email: &str) {
        let here = self.here();
        let session_token = self.place.with(|inside| inside.cloud.session(email));
        let request = wire::BindProfileRequest {
            profile_id: Some(self.profile()),
            cloud_url: SERVICE.to_owned(),
            session_token,
            adopt_non_pristine: true,
        };
        let signed_in = self.place.finish(here.bind(request));
        signed_in.unwrap_or_else(|error| panic!("the profile signs in: {}", error.message));
        self.place.work();
        self.place.settle();
    }

    /// The profile offers its account to a device it is paired with, with
    /// no app open.
    pub fn offers_its_account_to(&self, device: Machine) {
        let request = wire::OfferSignInRequest {
            host_id: device.host_id(),
        };
        let offered = self.place.finish(self.here().offer_sign_in(request));
        offered.unwrap_or_else(|error| panic!("the account is offered: {}", error.message));
        self.place.work();
        self.place.settle();
    }

    /// Somebody signs the profile out, with no app open.
    pub fn sign_out(&self) {
        let signed_out = self.place.finish(self.here().sign_out());
        signed_out.unwrap_or_else(|error| panic!("the profile signs out: {}", error.message));
        self.place.work();
        self.place.settle();
    }

    /// The account the profile is signed in to, by its email.
    pub fn signed_in_as(&self) -> Option<String> {
        let account = self.here().shell.account.clone();
        account.session_token()?;
        account.record()?.email
    }

    /// The device's profiles as its daemon lists them, oldest first.
    pub fn profiles(&self) -> Vec<wire::Profile> {
        self.here().shell.install.listed()
    }

    /// The profile's id.
    pub fn profile(&self) -> Vec<u8> {
        self.place.with(|inside| inside.devices[self.at].profile())
    }

    /// The device as another names it.
    pub fn host_id(&self) -> Vec<u8> {
        self.here().id().as_bytes().to_vec()
    }

    /// The agent's chat as an app on this device names it.
    pub fn chat(&self, agent: &AgentKey) -> ChatId {
        ChatId {
            profile: self.profile(),
            agent: agent.clone(),
        }
    }

    /// Where a person's own files are on it.
    pub fn home(&self) -> PathBuf {
        self.here().shell.home()
    }

    /// Writes a file under the person's home.
    pub fn write(&self, path: &str, text: &str) {
        let path = self.home().join(path);
        let folder = path.parent().expect("a file is in a folder");
        fs::create_dir_all(folder).expect("the file's folder is made");
        fs::write(path, text).expect("the file is written");
    }

    /// Makes a repository of the folder at `path` under the person's home,
    /// with what is in it committed on main.
    pub fn repo(&self, path: &str) {
        let folder = self.home().join(path);
        fs::create_dir_all(&folder).expect("the repository's folder is made");
        // No template: git's sample hooks are files for every test to make
        // and remove, and nothing here runs them.
        let init = ["init", "--quiet", "--initial-branch=main", "--template="];
        let commit = ["commit", "--quiet", "--allow-empty", "--message=start"];
        gits::run(&folder, &[&init, &["add", "--all"], &commit]);
    }

    /// A worktree of the repository at `path`, on a branch of its name; the
    /// folder it is in.
    pub fn worktree(&self, path: &str, name: &str) -> String {
        let folder = format!("worktrees/{name}");
        let at = self.home().join(&folder);
        let at = at.to_str().expect("a path is text");
        self.git(path, &["worktree", "add", "--quiet", "-b", name, at]);
        folder
    }

    /// Runs git in the folder at `path` under the person's home.
    pub fn git(&self, path: &str, args: &[&str]) {
        gits::run(&self.home().join(path), &[args]);
    }

    /// Somebody uses a provider in the folder at `path` under the person's
    /// home, with no amux.
    pub fn used_outside(&self, path: &str) {
        let folder = self.home().join(path);
        self.here().shell.used_outside(folder);
        self.said_again();
    }

    /// How many recent chats held outside amux the device counts in each of
    /// these folders under the person's home, as setup is told.
    pub fn has_chats_outside(&self, counted: &[(&str, u32)]) {
        let counted = counted.iter().map(|&(path, chats)| {
            let mut folder = self.home();
            folder.extend(path.split('/'));
            let folder = folder.to_string_lossy().into_owned();
            wire::RecentChats { folder, chats }
        });
        let profile = node::ProfileId::from_slice(&self.profile()).expect("a profile's id");
        let onboarding = &self.here().shell.install.onboarding;
        onboarding.found(profile, counted.collect());
        self.said_again();
    }

    /// From now on the device answers reviews as a host that does not say
    /// which of the row's counters a summary covers.
    pub fn names_no_review_counter(&self) {
        self.here().shell.no_review_counter.set(true);
    }

    /// Changes what its daemon says of its sandboxes.
    pub fn sandboxes(&self, change: impl FnOnce(&mut Sandboxes)) {
        self.here().shell.sandboxes.borrow_mut().change(change);
        self.place.work();
        self.place.settle();
    }

    /// Changes what its daemon says of its secrets.
    pub fn secrets(&self, change: impl FnOnce(&mut Secrets)) {
        {
            let here = self.here();
            let mut kept = here.shell.secrets.borrow_mut();
            change(&mut kept);
            kept.version += 1;
        }
        self.place.work();
        self.place.settle();
    }

    /// The device as its person's daemons list it among those that may open
    /// secrets.
    pub fn as_opener(&self) -> wire::SecretDevice {
        let here = self.here();
        wire::SecretDevice {
            host_id: self.host_id(),
            name: here.shell.name(),
            platform: here.shell.install.platform as i32,
            person_shows: match here.shell.install.platform {
                wire::Platform::Macos => wire::PersonShows::TouchId,
                wire::Platform::Ios => wire::PersonShows::FaceId,
                wire::Platform::Android => wire::PersonShows::Fingerprint,
                _ => wire::PersonShows::Unspecified,
            } as i32,
            ..Default::default()
        }
    }

    /// Its secrets, looked at.
    pub fn of_secrets<R>(&self, look: impl FnOnce(&Secrets) -> R) -> R {
        look(&self.here().shell.secrets.borrow())
    }

    /// Has the device say this of being a computer for sandboxes.
    pub fn says_of_sandboxes(&self, said: Option<wire::SandboxesOnHost>) {
        self.here().shell.sandboxes.borrow_mut().computer = said;
        self.here().shell.moved.set(true);
        self.said_again();
    }

    /// What was asked about its sandboxes, looked at.
    pub fn of_sandboxes<R>(&self, look: impl FnOnce(&Sandboxes) -> R) -> R {
        look(&self.here().shell.sandboxes.borrow())
    }

    /// Has it list a machine it is paired with as a sandbox of its own, as
    /// it is from when an app next asks for the fleet.
    pub fn has_as_a_sandbox(&self, machine: Machine, asleep: bool) {
        let host = machine.host_id();
        self.sandboxes(|at| {
            at.hosts.insert(host, asleep);
        });
    }

    /// The same, and it says of the sandbox that it is asleep or awake.
    pub fn has_its_sandbox(&self, machine: Machine, power: wire::SandboxPower) {
        self.has_as_a_sandbox(machine, power != wire::SandboxPower::Awake);
        self.sandboxes(|at| {
            at.said.sandboxes = vec![wire::SandboxStatus {
                power: power as i32,
                ..crate::shown::one(machine.host_id())
            }];
        });
    }

    /// Changes what the agent, which runs on this device, asked its person to
    /// allow and what came of it, as its row says to every device.
    pub fn approvals(&self, agent: &AgentKey, change: impl FnOnce(&mut wire::AgentApprovals)) {
        let mut approvals = self.row_of(agent).approvals.unwrap_or_default();
        change(&mut approvals);
        let approvals = says::hex(&approvals);
        self.says(
            agent,
            json!({ "type": "approvals", "approvals": approvals }),
        );
    }

    /// Has commands in the device's terminals wait to be allowed these.
    pub fn waits_in_terminals(&self, asked: Vec<wire::ApprovalRequest>) {
        let here = self.here();
        here.shell.approvals.borrow_mut().in_terminals = asked;
        here.shell.moved.set(true);
        self.said_again();
    }

    /// The next answer to what waits on the device doesn't arrive.
    pub fn loses_an_answer(&self) {
        let words = "The disk is full.".to_owned();
        self.here().shell.approvals.borrow_mut().refuses = Some(words);
    }

    /// Every answer to what waited on the device, oldest first.
    pub fn answered(&self) -> Vec<app_core::approvals::Answer> {
        self.here().shell.approvals.borrow().answered.clone()
    }

    /// What the device says of one of its providers.
    pub fn provider(&self, id: &str) -> Option<wire::ProviderOnHost> {
        let here = self.here();
        let providers = here.shell.offers.on_host(&here.shell.launch());
        providers.into_iter().find(|at| at.provider == id)
    }

    /// Has the device say this of a provider from now on: one it has, or
    /// one more.
    pub fn says_of_provider(&self, said: wire::ProviderOnHost) {
        let id = said.provider.clone();
        self.here().shell.says_of(&id, Some(said));
        self.said_again();
    }

    /// Takes that back: one it had no other account of is gone.
    pub fn says_no_more_of(&self, id: &str) {
        self.here().shell.says_of(id, None);
        self.said_again();
    }

    /// Has the device say this of `gh`.
    pub fn says_of_github(&self, said: wire::GitHubOnHost) {
        self.here().shell.github.replace(Some(said));
        self.here().shell.moved.set(true);
        self.said_again();
    }

    fn said_again(&self) {
        self.place.with(|inside| inside.say_entries());
        self.place.work();
        self.place.settle();
    }

    /// Starts an agent called `name`, with nothing said to it yet.
    pub fn agent(&self, name: &str) -> AgentKey {
        self.agent_in(name, "~")
    }

    /// The same, working in `folder`.
    pub fn agent_in(&self, name: &str, folder: &str) -> AgentKey {
        self.agent_of("claude", name, folder)
    }

    /// The same, of `provider` by its id.
    pub fn agent_of(&self, provider: &str, name: &str, folder: &str) -> AgentKey {
        self.start_agent(wire::CreateAgentRequest {
            name: Some(name.to_owned()),
            folder: folder.to_owned(),
            provider: provider.to_owned(),
            ..wire::CreateAgentRequest::default()
        })
    }

    /// Somebody at this device starts the agent `request` asks for.
    pub fn start_agent(&self, request: wire::CreateAgentRequest) -> AgentKey {
        let here = self.here();
        let made = self.place.finish(create::create(&here, &person(), request));
        let made = made.unwrap_or_else(|error| panic!("the agent starts: {}", error.message));
        self.place.settle();
        AgentKey {
            host: made.host_id,
            agent: made.agent_id,
        }
    }

    /// The agent, which runs on this device, starts another on `on`.
    pub fn starts(&self, agent: &AgentKey, on: Machine, name: &str) -> AgentKey {
        let rows = self.store(|store| store.agents().expect("the store reads"));
        let row = rows.into_iter().find(|row| row.agent.agent == agent.agent);
        let row = row.expect("the agent is there");
        let caller = Caller::Agent {
            agent: CallingAgent {
                host: self.here().id(),
                agent: uuid::Uuid::from_slice(&agent.agent).expect("an agent's id"),
            },
            name: row.name,
            incarnation: row.incarnation,
            provider: row.provider,
            permission: None,
        };
        let request = wire::CreateAgentRequest {
            name: Some(name.to_owned()),
            folder: "~".to_owned(),
            provider: "claude".to_owned(),
            ..wire::CreateAgentRequest::default()
        };
        let made = self
            .place
            .finish(create::create(&on.here(), &caller, request));
        let made = made.unwrap_or_else(|error| panic!("the agent starts: {}", error.message));
        self.place.settle();
        AgentKey {
            host: made.host_id,
            agent: made.agent_id,
        }
    }

    /// Somebody at this device says this to the agent, with no app open.
    pub fn say(&self, agent: &AgentKey, text: &str) {
        self.say_with(agent, text, Vec::new());
    }

    /// The same, with these attached at the placeholders in the text.
    pub fn say_with(&self, agent: &AgentKey, text: &str, attachments: Vec<wire::Attachment>) {
        let here = self.here();
        let id = here.new_id().as_bytes().to_vec();
        let prompt = wire::PromptInput {
            text: text.to_owned(),
            attachments,
            ..Default::default()
        };
        let request = wire::SendInputRequest {
            agent_id: agent.agent.clone(),
            input: Some(models::net::prompt_with(&id, prompt)),
        };
        let verdict = self
            .place
            .finish(relay::send_input(&here, &person(), &request));
        let verdict = verdict.unwrap_or_else(|error| panic!("it is said: {}", error.message));
        assert!(
            matches!(verdict.of, Some(wire::send_input_response::Of::Accepted(_))),
            "{verdict:?}"
        );
    }

    /// The same, for an agent that may not take it: whether it did.
    pub(crate) fn may_say(&self, agent: &AgentKey, text: &str) -> bool {
        let here = self.here();
        let id = here.new_id().as_bytes().to_vec();
        let request = wire::SendInputRequest {
            agent_id: agent.agent.clone(),
            input: Some(models::net::prompt(&id, text)),
        };
        let verdict = self
            .place
            .finish(relay::send_input(&here, &person(), &request));
        verdict.is_ok_and(|verdict| {
            matches!(verdict.of, Some(wire::send_input_response::Of::Accepted(_)))
        })
    }

    /// Somebody at this device deletes the agent, and whatever it had not
    /// committed with it.
    pub fn delete(&self, agent: &AgentKey) {
        let here = self.here();
        let request = wire::DeleteAgentRequest {
            agent_id: agent.agent.clone(),
            discard_changes: true,
            ..wire::DeleteAgentRequest::default()
        };
        let gone = self
            .place
            .finish(own_agents::delete(&here, &person(), request));
        gone.unwrap_or_else(|error| panic!("the agent is deleted: {}", error.message));
        self.place.settle();
    }

    /// The device ran a newer amux, which started an agent `name` of a
    /// kind this version has no word for, and was then put back to this
    /// version: its daemon starts again over a store holding that agent.
    pub fn kept_from_a_newer_amux(&self, name: &str, kind: i32) -> AgentKey {
        let host = self.host_id();
        let agent = self.with(|inside| inside.rng.bytes::<16>().to_vec());
        let mut row = AgentRow::new(store::AgentKey::new(host.clone(), agent.clone()), kind, "/");
        row.name = name.to_owned();
        row.lifecycle = wire::Lifecycle::Exited as i32;
        let lost = self.with(|inside| {
            row.created_at_ms = inside.now();
            let name = inside.devices[self.at].shell.name.clone();
            inside.say(move || format!("{name} was put back from a newer amux"));
            inside.restart_over(self.at, |store| {
                store.put_agent(&row).expect("the store writes")
            })
        });
        drop(lost);
        self.place.settle();
        AgentKey { host, agent }
    }

    /// Each of these, in a sandbox that sleeps, came to rest then, and its
    /// person settled it then or didn't: this daemon starts again over a store
    /// that has them so.
    pub fn were_last_at_work(&self, agents: &[(AgentKey, i64, bool)]) {
        let lost = self.with(|inside| {
            inside.restart_over(self.at, |store| {
                for mut row in store.agents().expect("the store reads") {
                    let mut rested = agents.iter();
                    let of = rested.find(|(agent, ..)| row.agent.agent == agent.agent);
                    let Some((_, at_ms, is_settled)) = of else {
                        continue;
                    };
                    row.status.phase_since_ms = *at_ms;
                    if *is_settled {
                        (row.filing, row.filed_at_ms) = (wire::Filing::Closed as i32, *at_ms);
                    }
                    store.put_agent(&row).expect("the store writes");
                }
            })
        });
        drop(lost);
        self.place.settle();
    }

    /// Somebody at this device unpairs it from the other.
    pub fn unpair(&self, other: Machine) {
        let request = wire::UnpairRequest {
            host_id: other.host_id(),
            others_too: false,
        };
        let gone = self.place.finish(pairing::unpair(&self.here(), request));
        gone.unwrap_or_else(|error| panic!("it is unpaired: {}", error.message));
        self.place.settle();
    }

    /// What the agent is called on this device.
    pub fn name_of(&self, agent: &AgentKey) -> String {
        self.row_of(agent).name
    }

    /// The agent as this device lists it.
    pub fn row_of(&self, agent: &AgentKey) -> wire::Agent {
        let rows = self.store(|store| store.agents().expect("the store reads"));
        let mut rows = rows.into_iter();
        let row = rows.find(|row| row.agent.agent == agent.agent);
        node::to_wire(&row.expect("the agent is there"))
    }

    /// The settings the agent's provider was started with.
    pub fn started_with(&self, agent: &AgentKey) -> wire::AgentSettings {
        let id = uuid::Uuid::from_slice(&agent.agent).expect("an agent's id");
        let dir = self.here().shell.roots.agent(id);
        let spec = fs::read(node::spec_path(&dir, 1)).expect("it was started here");
        let spec = wire::AgentSpec::decode(spec.as_slice()).expect("its spec reads");
        spec.config
            .and_then(|config| config.settings)
            .unwrap_or_default()
    }

    /// The agent says this and ends its turn: the one under way, or one it
    /// starts by itself.
    pub fn agent_says(&self, agent: &AgentKey, text: &str) {
        let chunks = vec![text.to_owned()];
        self.agent_does(agent, &[Step::Text { chunks }, Step::TurnEnd]);
    }

    /// The agent's provider goes on to `steps`.
    pub fn agent_does(&self, agent: &AgentKey, steps: &[Step]) {
        self.place.with(|inside| {
            assert_eq!(
                agent.host, inside.devices[self.at].shell.id.0,
                "the agent runs on another device"
            );
            let id = AgentId::from_slice(&agent.agent).expect("an agent's id");
            inside.net.go_on(id, steps);
        });
    }

    /// Work of the agent's used this many tokens of `model`, half of them
    /// said by it.
    pub fn agent_uses(&self, agent: &AgentKey, model: &str, tokens: u64) {
        self.place.with(|inside| {
            let id = AgentId::from_slice(&agent.agent).expect("an agent's id");
            inside.net.provider_says(
                id,
                &serde_json::json!({
                    "type": "spent",
                    "model": model,
                    "input_tokens": tokens / 2,
                    "output_tokens": tokens - tokens / 2,
                }),
            );
        });
    }

    /// The device heard that an agent called `name` used this many tokens in the
    /// sandbox `sandbox`, on the account its provider is signed in to there,
    /// which it doesn't name.
    pub fn sandbox_used(&self, sandbox: &[u8; 16], name: &str, repository: &str, tokens: u64) {
        self.place
            .with(|inside| inside.sandbox_used(self.at, sandbox, name, repository, tokens));
    }

    /// The device's `provider` signs in to this account.
    pub fn signs_in_to(&self, provider: &str, email: &str) {
        self.place
            .with(|inside| inside.signs_in(self.at, provider, Some(email)));
    }

    /// The device's `provider` signs out.
    pub fn signs_out_of(&self, provider: &str) {
        self.place
            .with(|inside| inside.signs_in(self.at, provider, None));
    }

    /// The device's settings, as its daemon has them.
    pub fn settings(&self) -> wire::Settings {
        self.here().shell.wire_settings()
    }

    /// Somebody changes the device's settings from another app.
    pub fn change_settings(&self, change: &wire::UpdateSettingsRequest) {
        self.here()
            .update_settings(change)
            .expect("the change takes");
    }

    /// Reads what the device's store holds.
    pub fn store<R>(&self, read: impl FnOnce(&Sqlite) -> R) -> R {
        self.place
            .with(|inside| inside.net.read_held(self.at, read))
    }

    /// The agents that run or ran on this device, oldest first.
    pub fn agents(&self) -> Vec<AgentKey> {
        let own = self.place.with(|inside| inside.devices[self.at].shell.id.0);
        let mut rows: Vec<AgentRow> = self.store(|store| store.agents().expect("the store reads"));
        rows.retain(|row| row.agent.host == own);
        rows.sort_by_key(|row| row.created_at_ms);
        rows.into_iter()
            .map(|row| AgentKey {
                host: row.agent.host,
                agent: row.agent.agent,
            })
            .collect()
    }

    /// What people have said to the agent, oldest first, as its device
    /// holds it.
    pub fn prompts_of(&self, agent: &AgentKey) -> Vec<String> {
        let key = store::AgentKey::new(agent.host.clone(), agent.agent.clone());
        let items = self.store(|store| store.last_n(&key, MOST_ITEMS).expect("the store reads"));
        items
            .into_iter()
            .filter(|item| item.from_person)
            .map(|item| item.text)
            .collect()
    }
}

/// Who uses every app here: the person whose devices these are.
pub(crate) fn person() -> Caller {
    Caller::person_here(Surface::Mac)
}

/// The same person, as a device they are not at hears of them from `theirs`.
pub(crate) fn person_of(theirs: &Shell) -> Caller {
    Caller::Person {
        at: At::Paired(HostId::from_bytes(theirs.id.0)),
        surface: Surface::Mac,
    }
}
