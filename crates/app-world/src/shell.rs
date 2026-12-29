//! What one profile of a device keeps beside its core: what its providers
//! offer, and the workspaces its agents run in.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use daemon_core::HostId;
use node::handle::Roots;
use node::host_settings::HostSettings;
use node::{Account, Launch, Offers, SignInOffers, Workspaces};
use prost::Message as _;
use settings::experiments::{Enabled, InEffect};
use uuid::Uuid;

use crate::gits;
use crate::install::Install;

/// Every profile's, by its id, for the world and for the work the devices'
/// cores hand out.
pub(crate) type Shells = Rc<RefCell<BTreeMap<HostId, Rc<Shell>>>>;

pub(crate) struct Shell {
    /// What its person said of whose the devices it is paired with are.
    pub(crate) said_yours: RefCell<BTreeMap<HostId, bool>>,
    /// What a test calls it: its device, and which profile when it is not
    /// the first.
    pub(crate) name: String,
    pub(crate) id: HostId,
    pub(crate) install: Rc<Install>,
    pub(crate) roots: Roots,
    /// Where its reports are kept, one folder each.
    pub(crate) reports: PathBuf,
    /// The device's, which its profiles share.
    pub(crate) settings: Rc<HostSettings>,
    pub(crate) offers: Offers,
    pub(crate) workspaces: Arc<Workspaces>,
    /// The roots of the workspaces it was told to remove, whose terminals
    /// end with them.
    pub(crate) emptied: RefCell<Vec<String>>,
    pub(crate) account: Arc<Account>,
    /// The account offered to other devices, and theirs to this one, since
    /// the daemon started.
    pub(crate) sign_ins: RefCell<Rc<SignInOffers>>,
    /// Whether the account pays, as the daemon's core was last told.
    pub(crate) said_pays: Cell<Option<bool>>,
    /// Which of the device's changes of settings it has taken in.
    heard: Cell<u64>,
    /// Folders its person used a provider in with no amux, newest first.
    outside: RefCell<Vec<PathBuf>>,
    /// What it says of a provider in place of its own account of it, or
    /// beside those it has.
    providers: RefCell<BTreeMap<String, wire::ProviderOnHost>>,
    /// What it says of `gh`, where a test says it looked.
    pub(crate) github: RefCell<Option<wire::GitHubOnHost>>,
    /// The device's entry is to be said again, as something it is made of
    /// may have moved.
    pub(crate) moved: Cell<bool>,
    /// The folders it offers, worked out from these repositories its person
    /// chose; none once an agent ran somewhere new. Held as the daemon holds
    /// them, as each is asked of git.
    folders: RefCell<Option<(Vec<PathBuf>, Vec<wire::Folder>)>>,
    asked_about: RefCell<node::repositories::AskedAbout>,
    /// It answers reviews as a host that does not name the row's counter
    /// a summary covers.
    pub(crate) no_review_counter: Cell<bool>,
    /// Its sandboxes, as the test has them.
    pub(crate) sandboxes: crate::sandboxes::Kept,
    /// And its secrets.
    pub(crate) secrets: std::rc::Rc<std::cell::RefCell<crate::secrets::Secrets>>,
    /// What waits to be allowed in its terminals, and every answer.
    pub(crate) approvals: RefCell<crate::approvals::Approvals>,
}

impl Shell {
    /// A profile's, its files under `dir`.
    pub(crate) fn new(name: &str, id: HostId, dir: &Path, install: Rc<Install>) -> Self {
        let settings = install.settings.clone();
        fs::create_dir_all(dir).expect("a folder for the profile");
        let account = Account::open(dir).expect("a new profile has no account");
        let id_of = Uuid::from_bytes(id.0);
        install.accounts.borrow_mut().insert(id_of, account.clone());
        let providers = dir.join(node::PROVIDERS);
        fs::create_dir_all(&providers).expect("a folder for what the providers offer");
        for own in wire::agents::own() {
            let offer = offer(own.kind).encode_to_vec();
            fs::write(providers.join(own.id), offer).expect("what the provider offers is kept");
        }
        let worktrees = dir.join(node::WORKTREES);
        let workspaces = Workspaces::new(
            Uuid::from_bytes(id.0),
            worktrees,
            Arc::new(node::harness::SystemClock),
        );
        Self {
            name: name.to_owned(),
            id,
            roots: Roots {
                agents: dir.join("agents"),
                home: settings.home().map(Path::to_owned),
            },
            offers: Offers::load(dir, &launch(&settings, &install.experiments)),
            reports: dir.join("reports"),
            settings,
            workspaces: Arc::new(workspaces),
            emptied: RefCell::default(),
            sign_ins: RefCell::new(Rc::new(SignInOffers::new(account.clone()))),
            said_pays: Cell::new(None),
            account,
            heard: Cell::new(install.changes.get()),
            install,
            outside: RefCell::default(),
            providers: RefCell::default(),
            github: RefCell::default(),
            moved: Cell::new(true),
            folders: RefCell::default(),
            asked_about: RefCell::default(),
            no_review_counter: Cell::new(false),
            sandboxes: Default::default(),
            secrets: Default::default(),
            approvals: RefCell::default(),
            said_yours: RefCell::default(),
        }
    }

    /// Where a person's own files are.
    pub(crate) fn home(&self) -> PathBuf {
        self.roots.home.clone().expect("a device here has a home")
    }

    /// What the daemon held in memory is gone with it.
    pub(crate) fn started(&self) {
        let offers = SignInOffers::new(self.account.clone());
        self.sign_ins.replace(Rc::new(offers));
        self.said_pays.set(None);
        self.asked_about.take();
        self.folders_moved();
    }

    /// Its person asked about this folder. Whether nobody had.
    pub(crate) fn asked_about(&self, folder: &str) -> bool {
        let is_new = self.asked_about.borrow_mut().insert(Path::new(folder));
        if is_new {
            self.folders_moved();
        }
        is_new
    }

    /// Where its agents or its person work has changed.
    pub(crate) fn folders_moved(&self) {
        self.folders.take();
        self.moved.set(true);
    }

    /// What an agent starts with as the device is set up now.
    pub(crate) fn launch(&self) -> Launch {
        launch(&self.settings, &self.install.experiments)
    }

    /// The person's settings changed, for every profile of the device.
    pub(crate) fn changed(&self) {
        let changes = &self.install.changes;
        changes.set(changes.get() + 1);
    }

    /// Whether the device's entry is to be said again, with what the
    /// settings changed taken in.
    pub(crate) fn has_moved(&self) -> bool {
        let changes = self.install.changes.get();
        if self.heard.replace(changes) != changes {
            self.offers.remembered_changed(&self.launch());
            return true;
        }
        self.moved.take()
    }

    /// Its person used a provider in `folder` with no amux.
    pub(crate) fn used_outside(&self, folder: PathBuf) {
        self.outside.borrow_mut().insert(0, folder);
        self.folders_moved();
    }

    pub(crate) fn says_of(&self, provider: &str, said: Option<wire::ProviderOnHost>) {
        let mut providers = self.providers.borrow_mut();
        match said {
            Some(said) => providers.insert(provider.to_owned(), said),
            None => providers.remove(provider),
        };
        self.moved.set(true);
    }

    fn providers(&self, launch: &Launch) -> Vec<wire::ProviderOnHost> {
        if self.install.platform.is_phone() {
            return Vec::new();
        }
        let mut said = self.providers.borrow().clone();
        let mut providers = self.offers.on_host(launch);
        for provider in &mut providers {
            if let Some(said) = said.remove(&provider.provider) {
                *provider = said;
            }
        }
        providers.extend(said.into_values());
        providers
    }

    /// What the device calls itself, in every profile: the name the person
    /// gave it, or its own.
    pub(crate) fn name(&self) -> String {
        let given = self.settings.current().host_name;
        given.unwrap_or_else(|| self.install.name.clone())
    }

    /// The settings as an app reads them.
    pub(crate) fn wire_settings(&self) -> wire::Settings {
        let config = self.settings.current();
        let running = InEffect::of(&self.install.experiments, &config.experiments);
        let supervised = self.settings.supervised();
        node::host_settings::to_wire(&config, &self.name(), supervised, &running)
    }

    /// The device as its own list of devices has it.
    pub(crate) fn entry(
        &self,
        generation: u64,
        recent: &store::RecentDirectories,
    ) -> wire::HostEntry {
        let launch = self.launch();
        let here = wire::trusted::Reach::Here(wire::Here {});
        let mut entry = wire::HostEntry::trusted_host(self.id.0, self.name(), here);
        let host = entry.host.get_or_insert_default();
        host.account_signed_in = self.install.cloud.standing(&self.account).signed_in();
        host.version = env!("CARGO_PKG_VERSION").to_owned();
        host.set_platform(self.install.platform);
        wire::HostEntry {
            generation,
            providers: self.providers(&launch),
            github: self.github.borrow().clone(),
            folders: self.folders(&launch.repositories, recent),
            experimental: wire::experimental::Map::new(),
            sandboxes: self.sandboxes.borrow().computer.clone(),
            approvals: self.approvals.borrow().in_terminals.clone(),
            ..entry
        }
    }

    fn folders(&self, pinned: &[PathBuf], recent: &store::RecentDirectories) -> Vec<wire::Folder> {
        let mut held = self.folders.borrow_mut();
        if let Some((of, folders)) = &*held
            && of == pinned
        {
            return folders.clone();
        }
        let nothing = store::RecentDirectories::default();
        let outside = self.outside.borrow();
        let mut outside =
            node::repositories::folders(&outside, &nothing, Vec::new(), gits::checkout, |_| false);
        for folder in &mut outside {
            folder.set_kind(wire::FolderKind::History);
        }
        let folders =
            node::repositories::folders(pinned, recent, outside, gits::checkout, |folder| {
                self.workspaces.made_by_amux(folder)
            });
        let folders = self.asked_about.borrow().after(folders, gits::checkout);
        *held = Some((pinned.to_vec(), folders.clone()));
        folders
    }
}

fn launch(settings: &HostSettings, experiments: &Enabled) -> Launch {
    let config = settings.current();
    // Nothing runs it: an agent's provider here says what a test has it say.
    // It is there to be found, as an installed provider is.
    let program = std::env::current_exe().expect("a test is a program");
    let program = program.to_string_lossy().into_owned();
    Launch {
        new_agent: config.new_agent,
        repositories: config.repositories,
        agent: config.agent,
        claude_command: program.clone(),
        codex_command: program,
        // A test's machine may be as slow as it likes.
        agent_step_budget_micros: agent_core::StepBudget::UNLIMITED.micros,
        experiments: experiments.clone(),
        ..Launch::default()
    }
}

/// What a provider says it offers: enough of each for a person to choose
/// between.
fn offer(kind: wire::Kind) -> wire::ProviderOffer {
    let model = |value: &str, name: &str, default| wire::OfferedModel {
        value: value.to_owned(),
        display_name: name.to_owned(),
        efforts: ["low", "medium", "high"].map(str::to_owned).to_vec(),
        default_effort: Some("medium".to_owned()),
        resolved_model: value.to_owned(),
        default,
        ..wire::OfferedModel::default()
    };
    let permission = |value: &str, name: &str, normal, never_asks| wire::OfferedPermission {
        value: value.to_owned(),
        display_name: name.to_owned(),
        normal,
        never_asks,
        ..wire::OfferedPermission::default()
    };
    let modes = match kind {
        wire::Kind::Codex => Vec::new(),
        // Planning is one of Claude's permissions, said as a mode.
        _ => vec![
            wire::OfferedMode {
                value: "default".to_owned(),
                display_name: wire::permissions::NORMAL_NAME.to_owned(),
                normal: true,
                ..wire::OfferedMode::default()
            },
            wire::OfferedMode {
                value: wire::permissions::PLAN.to_owned(),
                display_name: wire::permissions::PLAN_NAME.to_owned(),
                plans: true,
                holds_permission: true,
                after_permission: "default".to_owned(),
                not_planning: "default".to_owned(),
                ..wire::OfferedMode::default()
            },
        ],
    };
    let (models, permissions) = match kind {
        wire::Kind::Codex => (
            vec![
                model("gpt-5", "GPT-5", true),
                model("gpt-5-mini", "GPT-5 mini", false),
            ],
            vec![
                permission("auto", "Auto", true, false),
                permission("full-access", "Full access", false, true),
            ],
        ),
        _ => (
            vec![
                model("opus", "Opus", true),
                model("sonnet", "Sonnet", false),
            ],
            vec![
                permission("default", "Ask first", true, false),
                permission("bypassPermissions", "Never ask", false, true),
            ],
        ),
    };
    let first = |model: &wire::OfferedModel| model.default.then(|| model.value.clone());
    let usual = |at: &wire::OfferedPermission| at.normal.then(|| at.value.clone());
    let new_agent = wire::AgentSettings {
        model: models.iter().find_map(first),
        permission: permissions.iter().find_map(usual),
        ..wire::AgentSettings::default()
    };
    wire::ProviderOffer {
        catalogue: Some(wire::Catalogue {
            new_agent: Some(new_agent),
            models,
            permissions,
            modes,
            ..wire::Catalogue::default()
        }),
        signed_in: true,
        provider_version: "1.0.0".to_owned(),
        asked_at_ms: app_test::START,
        ..wire::ProviderOffer::default()
    }
}
