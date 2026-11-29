//! A new agent's settings before it exists: its name, which agent, its
//! model, effort, permission and mode, where it works and on which machine.
//! What there is to pick comes from the chosen host's catalogue for the
//! chosen agent, asked of that host before any agent runs there. The
//! flyover that changes one of them, which a running chat also uses for its
//! model and effort. And the short form that starts an agent to be used in
//! its own terminal.
//!
//! A person picks from the agents the chosen host offers, each by the name
//! the host gives it: Claude, Codex, and every other agent the host runs,
//! a person's own included. What runs behind it is the host's to say (the
//! kind its entry names for that agent): for Claude, headless or in its
//! own terminal, as that host's settings choose. Where the person chats
//! decides only whether an agent with a terminal of its own sets its own
//! model, effort and mode there.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use settings::ChatInSetting;
use ui_state::FleetState;
use ui_view::{Changeable, NewAgentChoices, NewAgentPick, Reach, SettingChange, SettingsView};
use wire::{CreateAgentRequest, Kind, PromptSubmission};

use crate::editor::Editor;
use crate::text::{self, push};
use crate::theme::Theme;

/// The agents `host` offers, in the order its entry lists them. The form
/// for an agent used in its own terminal lists them all too: one with no
/// terminal here opens in its chat instead, and says why, as an agent on
/// another computer does.
pub fn offered<'a>(fleet: &'a FleetState, host: &[u8]) -> Vec<&'a wire::ProviderOnHost> {
    fleet
        .host(host)
        .map(|entry| {
            entry
                .providers
                .iter()
                .filter(|offered| !offered.provider.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// What people call `provider` on `host`: the host's name for it, else
/// the name amux knows it by, else its id.
fn agent_name(fleet: &FleetState, host: &[u8], provider: &str) -> String {
    fleet
        .host(host)
        .and_then(|entry| entry.provider(provider))
        .map_or_else(
            || wire::agents::name_or_id(provider),
            wire::ProviderOnHost::name,
        )
        .to_owned()
}

/// Whether `provider` is signed in on `host`, once the host has said.
pub fn signed_in(fleet: &FleetState, host: &[u8], provider: &str) -> Option<bool> {
    fleet.host(host)?.provider(provider)?.signed_in()
}

/// One of the settings, as the composer's edge shows it and a flyover
/// changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Name,
    Kind,
    Model,
    Effort,
    Permission,
    Mode,
    Folder,
    Worktree,
    Host,
}

/// What a new agent will be.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    /// None: named for the person automatically.
    pub name: Option<String>,
    /// The provider's id; empty until the host has said what it offers,
    /// when it is the first the host lists.
    pub agent: String,
    pub chat_in: ChatInSetting,
    /// None runs the provider's default.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The permission by its value.
    pub permission: Option<String>,
    /// The mode by its value; None starts in the agent's normal one.
    pub mode: Option<String>,
    /// What the chosen host offers for the chosen agent, once it has said.
    pub offered: Option<(Vec<u8>, wire::Catalogue)>,
    /// Where it works, as the request names it; empty until one is chosen
    /// on a host that has none yet.
    pub folder: String,
    pub host: Vec<u8>,
    /// This machine's host, from which every other is reached or not.
    pub local_host: Vec<u8>,
    /// Start it in a new worktree of the folder's repository.
    pub worktree: bool,
    /// The model and effort copied from a running chat, which are not the
    /// person's picks until changed.
    pub copied: (Option<String>, Option<String>),
    /// The kind the chosen host starts the chosen agent as, and whether it
    /// has a terminal of its own, taken as the agent starts.
    pub host_kind: Kind,
    pub attachable: bool,
    /// The folders the chosen host offers, once it has said: its repositories,
    /// then the folders its agents ran in lately.
    pub folders: Option<(Vec<u8>, Vec<String>)>,
}

impl Setup {
    /// From home: the defaults, in the folder the client started in.
    pub fn defaults(chat_in: ChatInSetting, working_dir: &str, local_host: &[u8]) -> Setup {
        Setup {
            name: None,
            agent: String::new(),
            chat_in,
            model: None,
            effort: None,
            permission: None,
            mode: None,
            offered: None,
            folder: working_dir.to_owned(),
            host: local_host.to_vec(),
            local_host: local_host.to_vec(),
            worktree: false,
            copied: (None, None),
            host_kind: Kind::Unspecified,
            attachable: false,
            folders: None,
        }
    }

    /// With no agent chosen, or one the chosen host does not offer, the
    /// first the host offers, once it has said; the picks made for another
    /// agent do not carry over.
    /// Takes, too, the kind the host starts the agent as and whether it
    /// has a terminal of its own, as the host says them now.
    pub fn settle(&mut self, fleet: &FleetState) {
        let listed = offered(fleet, &self.host);
        if !listed.iter().any(|offer| offer.provider == self.agent)
            && let Some(first) = listed.first()
        {
            let had = !self.agent.is_empty();
            self.agent = first.provider.clone();
            self.offered = None;
            if had {
                self.start_from_defaults();
            }
        }
        let offer = listed.iter().find(|offer| offer.provider == self.agent);
        self.host_kind = offer.map_or(Kind::Unspecified, |offer| offer.kind());
        self.attachable = offer
            .and_then(|offer| offer.capabilities())
            .is_some_and(|can| can.attachable);
    }

    /// Why the first message's attachments cannot go to the picked agent,
    /// by what its host says that agent can do: an image to one that takes
    /// none, a file to one that takes no files. None when they can, or when
    /// the host has not said what the agent can do.
    pub fn untaken(&self, fleet: &FleetState, attachments: &[wire::Attachment]) -> Option<String> {
        let can = fleet
            .host(&self.host)
            .and_then(|entry| entry.provider(&self.agent))
            .and_then(|offer| offer.capabilities().cloned())?;
        let what = match ui_view::untaken_by(&can, attachments)? {
            ui_view::Untaken::Images => "images",
            ui_view::Untaken::Files => "files",
        };
        Some(format!(
            "{} can't take {what}",
            agent_name(fleet, &self.host, &self.agent)
        ))
    }

    /// Nothing picked: the agent will start on its host's defaults.
    fn start_from_defaults(&mut self) {
        self.model = None;
        self.effort = None;
        self.permission = None;
        self.mode = None;
        self.copied = (None, None);
    }

    /// A running agent's settings, to start a sibling where the person
    /// chats now: whatever the chat did not report is left to its host.
    pub fn sibling(mut self, provider: &str, chat_in: ChatInSetting) -> Setup {
        self.agent = provider.to_owned();
        self.chat_in = chat_in;
        self.offered = None;
        self.copied = (self.model.clone(), self.effort.clone());
        self
    }

    /// Takes what `host` offers for `provider`, when that is what this
    /// setup is for; the choices already made stay, offered or not.
    pub fn offer(&mut self, host: &[u8], provider: &str, hash: &[u8], catalogue: &wire::Catalogue) {
        if host == self.host && provider == self.agent {
            self.offered = Some((hash.to_vec(), catalogue.clone()));
        }
    }

    /// The hash of what this setup holds from its host, if anything.
    pub fn offered_hash(&self) -> Option<&[u8]> {
        self.offered.as_ref().map(|(hash, _)| hash.as_slice())
    }

    /// What this setup holds from its host, or nothing offered.
    fn offered(&self) -> wire::Catalogue {
        self.offered
            .as_ref()
            .map(|(_, catalogue)| catalogue.clone())
            .unwrap_or_default()
    }

    /// What is chosen so far, as the settings view takes it.
    fn chosen(&self) -> NewAgentChoices {
        NewAgentChoices {
            model: self.model.clone(),
            effort: self.effort.clone(),
            permission: self.permission.clone(),
            mode: self.mode.clone(),
        }
    }

    /// Its settings as the shared view builds them from what the host
    /// offers, before the host has said, from what is chosen alone.
    fn view(&self) -> SettingsView {
        ui_view::new_agent_settings(&self.offered(), &self.chosen())
    }

    /// A pick, with the rules the shared view gives it: another model
    /// starts at its default effort and drops a permission it does not
    /// take.
    fn apply(&mut self, pick: NewAgentPick) {
        let next = ui_view::new_agent_pick(&self.offered(), &self.chosen(), &pick);
        self.model = next.model;
        self.effort = next.effort;
        self.permission = next.permission;
        self.mode = next.mode;
    }

    /// The setup as it starts: with the kind its host starts the agent as
    /// now, and whether the agent has a terminal of its own.
    pub fn started(&self, fleet: &FleetState) -> Box<Setup> {
        let mut setup = self.clone();
        setup.settle(fleet);
        Box::new(setup)
    }

    /// The composer's edge, in groups: its name, what runs it, where, and
    /// on which machine. Without a name the first item invites one; "new
    /// worktree" shows only when it is on.
    pub fn edge(&self, fleet: &FleetState) -> Vec<Vec<(Item, String)>> {
        // Always the values it will start with, the permission too: here it
        // is a setting to pick, so even the normal one is named. The mode,
        // which Shift+Tab steps, speaks only when it is not the normal one,
        // as in a chat.
        let view = self.view();
        // Nothing named while the host has not said; once it has, a setting
        // it cannot name is left off.
        let waiting = if self.offered.is_none() { "…" } else { "" };
        let mut model = view
            .models
            .iter()
            .find(|model| model.current)
            .map(|model| model.display_name.clone())
            .unwrap_or_else(|| waiting.to_owned());
        if let Some(effort) = view.efforts.iter().find(|effort| effort.current) {
            model.push_str(&format!(" ({})", effort.value));
        }
        let permission = view
            .permissions
            .iter()
            .find(|permission| permission.current)
            .map(crate::words::permission_words)
            .unwrap_or_else(|| waiting.to_owned());
        let mut agent = agent_name(fleet, &self.host, &self.agent);
        if signed_in(fleet, &self.host, &self.agent) == Some(false) {
            agent.push_str(" (not signed in)");
        }
        let mut runs = vec![
            (Item::Kind, agent),
            (Item::Model, model),
            (Item::Permission, permission),
        ];
        if let Some(mode) = view.modes.iter().find(|mode| mode.current && !mode.normal) {
            runs.push((Item::Mode, crate::words::mode_words(mode)));
        }
        runs.retain(|(_, words)| !words.is_empty());
        let folder = match self.folder.as_str() {
            "" => "+ Folder".to_owned(),
            folder => self.shown(folder),
        };
        let mut place = vec![(Item::Folder, folder)];
        if self.worktree {
            place.push((Item::Worktree, "new worktree".to_owned()));
        }
        let name = self.name.clone().unwrap_or_else(|| "+ Name".to_owned());
        vec![
            vec![(Item::Name, name)],
            runs,
            place,
            vec![(Item::Host, host_name(fleet, &self.host))],
        ]
    }

    /// The choices for one setting, the current one marked.
    pub fn choices(&self, item: Item, fleet: &FleetState) -> Vec<Choice> {
        let choice = |label: String, value: String, current: bool| Choice {
            label,
            detail: String::new(),
            value,
            current,
            disabled: false,
            typed: false,
            caution: false,
        };
        match item {
            Item::Kind => offered(fleet, &self.host)
                .into_iter()
                .map(|offer| Choice {
                    detail: not_signed_in(offer),
                    caution: offer.signed_in() == Some(false),
                    ..choice(
                        offer.name().to_owned(),
                        offer.provider.clone(),
                        offer.provider == self.agent,
                    )
                })
                .collect(),
            Item::Model => model_choices(&self.view()),
            Item::Effort => effort_choices(&self.view()),
            Item::Permission => permission_choices(&self.view()),
            Item::Mode => mode_choices(&self.view()),
            Item::Folder => self
                .folder_choices()
                .into_iter()
                .map(|folder| {
                    let current = folder == self.folder;
                    choice(self.shown(&folder), folder, current)
                })
                .collect(),
            Item::Host => hosts(fleet, self, true),
            Item::Name | Item::Worktree => Vec::new(),
        }
    }

    /// A folder on the chosen host as the person would write it. Only this
    /// machine's home is known here, so only this machine's folders are
    /// shortened to `~`: the host reads a typed `~` as its own home, and a
    /// remote folder under this machine's home path would come back as
    /// somewhere else.
    fn shown(&self, folder: &str) -> String {
        if self.host == self.local_host {
            text::tilde(folder)
        } else {
            folder.to_owned()
        }
    }

    /// Whether the flyover for `item` takes a typed value as a choice of
    /// its own: a folder's path, or a model by name until the host has said
    /// which it offers.
    pub fn takes_typed(&self, item: Item) -> bool {
        match item {
            Item::Folder => true,
            Item::Model => self.offered.is_none(),
            _ => false,
        }
    }

    /// Whether `item` has anything to pick, so Ctrl+S offers it. A model is
    /// typed by name while the host has not said; once it has, a model,
    /// effort, permission or mode it offers none of is not offered at all
    /// (an ACP agent before its first conversation, Grok's modes), rather
    /// than an empty list.
    pub fn offers(&self, item: Item) -> bool {
        let view = self.view();
        match item {
            Item::Model => self.offered.is_none() || view.changeable.model == Changeable::Pick,
            Item::Effort => view.changeable.effort == Changeable::Pick,
            Item::Permission => {
                view.changeable.permission == Changeable::Pick
                    || view.changeable.mode == Changeable::Pick
            }
            Item::Mode => view.changeable.mode == Changeable::Pick,
            Item::Name | Item::Kind | Item::Folder | Item::Host | Item::Worktree => true,
        }
    }

    /// The picker for the new agent's permission and mode ([`controls_picker`]).
    pub fn controls_picker(&self) -> Option<Picker> {
        controls_picker(&self.view())
    }

    /// What that picker holds, as its key's hint names it.
    pub fn controls_words(&self) -> Option<&'static str> {
        controls_words(&self.view())
    }

    /// What Shift+Tab steps, as its hint names it; None where the agent
    /// has nothing to step, as Grok, with no modes and no permissions.
    pub fn cycles(&self) -> Option<&'static str> {
        match self.next_step()? {
            SettingChange::Mode(_) if self.plan_after().is_none() => Some("mode"),
            _ => Some("permission"),
        }
    }

    /// Where the provider holds plan and its permission in one setting, so
    /// Shift+Tab steps both in one cycle: the permission plan follows in
    /// the provider's own cycle.
    fn plan_after(&self) -> Option<&'static str> {
        wire::permissions::planning(&self.agent)
            .filter(|planning| planning.shares_permission)
            .map(|planning| planning.after)
    }

    /// What Shift+Tab steps to, as in a chat: one cycle through the
    /// permissions that still ask and plan, where the provider holds both
    /// in one setting; else the next mode when the agent offers modes,
    /// otherwise the next permission that still asks before acting.
    fn next_step(&self) -> Option<SettingChange> {
        ui_view::cycle_step(&self.view(), self.plan_after())
    }

    /// Shift+Tab, as in a chat. Stepping off plan onto a permission starts
    /// the agent not planning, as it leaves plan in a chat.
    pub fn next_control(&mut self) {
        match self.next_step() {
            Some(SettingChange::Mode(mode)) => self.apply(NewAgentPick::Mode(Some(mode))),
            Some(SettingChange::Permission(permission)) => self.pick(Item::Permission, &permission),
            _ => {}
        }
    }

    /// Takes a picked value for `item`. Another agent starts its model,
    /// effort and permission afresh: they do not carry across providers.
    pub fn pick(&mut self, item: Item, value: &str) {
        let some = |value: &str| (!value.is_empty()).then(|| value.to_owned());
        match item {
            Item::Name => self.name = some(value.trim()),
            Item::Kind => {
                if !value.is_empty() && value != self.agent {
                    self.agent = value.to_owned();
                    self.offered = None;
                    self.start_from_defaults();
                }
            }
            // An empty pick keeps the model and the effort.
            Item::Model => {
                if let Some(model) = some(value) {
                    self.apply(NewAgentPick::Model(Some(model)));
                }
            }
            Item::Effort => {
                if let Some(effort) = some(value) {
                    self.apply(NewAgentPick::Effort(Some(effort)));
                }
            }
            // Where the provider holds plan and its permission in one
            // setting, choosing a permission starts the agent not planning,
            // as choosing one leaves plan in a chat.
            Item::Permission => {
                if self.plan_after().is_some()
                    && self.mode.as_deref() == Some(wire::permissions::PLAN)
                {
                    self.apply(NewAgentPick::Mode(None));
                }
                self.apply(NewAgentPick::Permission(some(value)))
            }
            Item::Mode => self.apply(NewAgentPick::Mode(some(value))),
            Item::Folder => {
                if !value.trim().is_empty() {
                    self.folder = value.trim().to_owned();
                }
            }
            // A folder names a place on one machine: on another host it
            // names nothing, or something else. The new host's first folder
            // comes from its own list (`fill_folder`), else one must be
            // chosen.
            Item::Host => {
                if let Some(host) = host_of_value(value)
                    && host != self.host
                {
                    self.host = host;
                    self.folder.clear();
                    self.offered = None;
                }
            }
            Item::Worktree => self.worktree = !self.worktree,
        }
    }

    /// With no folder on its host yet, the first the host offers, once it
    /// has said.
    pub fn fill_folder(&mut self) {
        if self.folder.is_empty()
            && let Some(folder) = self.folder_choices().into_iter().next()
        {
            self.folder = folder;
        }
    }

    /// What the chosen host offers as folders: its repositories, then where its
    /// agents ran lately, with the folder chosen now first when it is
    /// neither.
    pub fn folder_choices(&self) -> Vec<String> {
        let offered: &[String] = match &self.folders {
            Some((host, offered)) if *host == self.host => offered,
            _ => &[],
        };
        let mut folders = Vec::new();
        if !self.folder.is_empty() && !offered.contains(&self.folder) {
            folders.push(self.folder.clone());
        }
        folders.extend(offered.iter().cloned());
        folders
    }

    /// The host's folders, when they are for the chosen host, in its
    /// order: its repositories, its recent folders, then where Claude Code
    /// and Codex ran.
    pub fn take_folders(&mut self, host: &[u8], folders: &[String]) {
        self.folders = Some((host.to_vec(), folders.to_vec()));
        if host == self.host {
            self.fill_folder();
        }
    }

    /// Whether the setup holds `folders` as `host`'s already.
    pub fn holds_folders(&self, host: &[u8], folders: &[String]) -> bool {
        self.folders
            .as_ref()
            .is_some_and(|(held, offered)| held == host && offered == folders)
    }

    /// The create request, with the first prompt when there is one: the
    /// agent in the kind its host starts it as, with what was picked. An
    /// agent used in its own terminal sets its model, effort, permission and
    /// mode there, so none goes. It is made on the chosen host,
    /// [`Setup::host`], which the call is addressed to; the request itself
    /// names no host.
    pub fn request(
        &self,
        agent_id: Vec<u8>,
        prompt: Option<PromptSubmission>,
    ) -> CreateAgentRequest {
        let own = self.chat_in == ChatInSetting::Native && self.attachable;
        let chosen = if own {
            NewAgentChoices::default()
        } else {
            self.chosen()
        };
        CreateAgentRequest {
            agent_id,
            name: self.name.clone(),
            cwd: self.folder.clone(),
            initial_prompt: prompt,
            new_workspace: self.worktree,
            // What a chat's sibling merely copied is not the person's pick.
            remember_model: !own && self.model.is_some() && self.model != self.copied.0,
            remember_effort: !own && self.effort.is_some() && self.effort != self.copied.1,
            ..ui_view::create_request(&self.agent, self.host_kind, &chosen)
        }
    }
}

/// "not signed in" when the host has said the agent is signed out there,
/// with what its provider says to do about it.
fn not_signed_in(offer: &wire::ProviderOnHost) -> String {
    if offer.signed_in() != Some(false) {
        return String::new();
    }
    match offer
        .descriptor
        .as_ref()
        .map(|descriptor| descriptor.sign_in_hint.trim())
        .filter(|hint| !hint.is_empty())
    {
        Some(hint) => format!("not signed in · {hint}"),
        None => "not signed in".to_owned(),
    }
}

fn host_name(fleet: &FleetState, host: &[u8]) -> String {
    fleet
        .host(host)
        .map(|host| host.name().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "this device".into())
}

/// The hosts an agent can start on, the chosen one first in a list (a
/// form's chips keep their places as the choice moves); one away cannot
/// take a new agent, so it is listed but not picked.
fn hosts(fleet: &FleetState, setup: &Setup, chosen_first: bool) -> Vec<Choice> {
    let chosen = &setup.host[..];
    let mut hosts: Vec<&wire::HostEntry> = fleet
        .hosts()
        .filter(|host| host.trusted().is_some() || host.host_id() == chosen)
        .collect();
    // By name, so the row holds still while the arrows move along it.
    hosts.sort_by(|a, b| {
        (a.name().to_lowercase(), &a.host_id()).cmp(&(b.name().to_lowercase(), &b.host_id()))
    });
    if chosen_first {
        hosts.sort_by_key(|host| host.host_id() != chosen);
    }
    hosts
        .into_iter()
        .map(|host| {
            let (detail, away) = match ui_view::reach(fleet, &setup.local_host, host.host_id()) {
                Reach::Online(_) => (String::new(), false),
                Reach::Away => ("away".to_owned(), true),
                Reach::Offline(_) => ("offline".to_owned(), true),
            };
            Choice {
                label: host_name(fleet, host.host_id()),
                detail,
                value: host_value(host.host_id()),
                current: host.host_id() == chosen,
                disabled: away && host.host_id() != chosen,
                typed: false,
                caution: false,
            }
        })
        .collect()
}

/// A host's id as a choice's value: hex, since an id is bytes, not text.
fn host_value(host: &[u8]) -> String {
    host.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The host id a choice's value names.
fn host_of_value(value: &str) -> Option<Vec<u8>> {
    if !value.len().is_multiple_of(2) {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(value.get(at..at + 2)?, 16).ok())
        .collect()
}

/// One choice of a flyover.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    /// Faint after the label: "away", "default".
    pub detail: String,
    /// What picking it sets.
    pub value: String,
    pub current: bool,
    /// Shown but not picked: a host that is away.
    pub disabled: bool,
    /// What is typed in the field, offered as a choice of its own.
    pub typed: bool,
    /// The detail is a warning, not a description.
    pub caution: bool,
}

/// A running or new agent's models as a flyover lists them, each with the
/// provider's own line on it, which also says what an alias such as
/// Default stands for.
pub(crate) fn model_choices(view: &SettingsView) -> Vec<Choice> {
    view.models
        .iter()
        .map(|model| Choice {
            label: model.display_name.clone(),
            detail: model.description.clone(),
            value: model.value.clone(),
            current: model.current,
            disabled: false,
            typed: false,
            caution: false,
        })
        .collect()
}

/// The current model's efforts.
pub(crate) fn effort_choices(view: &SettingsView) -> Vec<Choice> {
    view.efforts
        .iter()
        .map(|effort| Choice {
            label: effort.value.clone(),
            detail: String::new(),
            value: effort.value.clone(),
            current: effort.current,
            disabled: false,
            typed: false,
            caution: false,
        })
        .collect()
}

/// The permissions, one that acts without asking and one the model does
/// not take said so; only a settable one is picked.
pub(crate) fn permission_choices(view: &SettingsView) -> Vec<Choice> {
    view.permissions
        .iter()
        .map(|permission| Choice {
            label: crate::words::permission_words(permission),
            detail: if permission.never_asks {
                "acts without asking".into()
            } else if !permission.settable && !permission.unlisted {
                "not with this model".into()
            } else {
                String::new()
            },
            value: permission.value.clone(),
            current: permission.current,
            disabled: !permission.settable,
            typed: false,
            caution: permission.never_asks,
        })
        .collect()
}

/// The modes, the one in force marked.
pub(crate) fn mode_choices(view: &SettingsView) -> Vec<Choice> {
    view.modes
        .iter()
        .map(|mode| Choice {
            label: crate::words::mode_words(mode),
            detail: String::new(),
            value: mode.value.clone(),
            current: mode.current,
            disabled: !mode.settable,
            typed: false,
            caution: false,
        })
        .collect()
}

/// The one picker for an agent's permission and mode, a section for each
/// the agent can set from here: both for Claude, Codex and Antigravity,
/// the mode alone for OpenCode and Grok, whose modes are no permissions.
/// A lone section is the picker's title; two are headed each. None where
/// neither can be picked.
pub(crate) fn controls_picker(view: &SettingsView) -> Option<Picker> {
    let mut sections = Vec::new();
    if view.changeable.permission == Changeable::Pick {
        sections.push((Item::Permission, "Permission", permission_choices(view)));
    }
    if view.changeable.mode == Changeable::Pick {
        sections.push((Item::Mode, "Mode", mode_choices(view)));
    }
    match sections.len() {
        0 => None,
        1 => sections
            .pop()
            .map(|(item, title, choices)| Picker::new(item, title, choices, false)),
        _ => Some(Picker::sections("Permission and mode", sections)),
    }
}

/// What [`controls_picker`] holds for `view`, as the key opening it is
/// hinted: "permission" wherever it has a permission section, "mode" where
/// it has only modes. The hint stays one word so the New Agent key line
/// keeps every key at 80 columns; the picker's title names both sections,
/// and Shift+Tab's hint already names the mode.
pub(crate) fn controls_words(view: &SettingsView) -> Option<&'static str> {
    match (
        view.changeable.permission == Changeable::Pick,
        view.changeable.mode == Changeable::Pick,
    ) {
        (true, _) => Some("permission"),
        (false, true) => Some("mode"),
        (false, false) => None,
    }
}

/// What a key on a flyover did.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    None,
    Close,
    /// The value picked, or typed text (a name, a folder's path).
    Value(String),
}

/// What a flyover holds: a list to pick from, which long lists filter as
/// you type; a list that also takes what is typed as a choice (a folder's
/// path, a model's name); or a single text field, for a name.
#[derive(Debug, PartialEq, Eq)]
enum Shape {
    List,
    Typed,
    Text,
}

/// The panel that changes one setting: it opens upward from the setting's
/// place on the composer's edge, anchored over it, with the chat still
/// visible around it.
#[derive(Debug)]
pub struct Picker {
    pub item: Item,
    title: String,
    choices: Vec<Choice>,
    selected: usize,
    field: Editor,
    shape: Shape,
    /// Why the choice last reached for cannot be picked, said under the
    /// list until the next key.
    refused: Option<String>,
    /// Where the list holds more than one setting: where each one's
    /// choices start, its heading, and the setting they set.
    sections: Vec<(usize, String, Item)>,
    /// The setting the choice last picked sets.
    picked: Item,
}

/// Lists this long filter as you type.
const FILTERS_FROM: usize = 6;
/// Choices shown at once.
const SHOWN: usize = 8;
/// The narrowest a flyover is drawn, inside its border.
const FLYOVER_MIN: usize = 24;

impl Picker {
    /// A list of `choices`; `typed` also takes what is typed as a choice.
    pub fn new(item: Item, title: &str, choices: Vec<Choice>, typed: bool) -> Picker {
        let selected = choices.iter().position(|c| c.current).unwrap_or(0);
        Picker {
            item,
            title: title.to_owned(),
            choices,
            selected,
            field: Editor::default(),
            shape: if typed { Shape::Typed } else { Shape::List },
            refused: None,
            sections: Vec::new(),
            picked: item,
        }
    }

    /// One list of several settings' choices, each setting's under its
    /// heading, numbered through; a pick sets the setting its choice is
    /// under. It never filters, so every choice keeps its number.
    pub fn sections(title: &str, sections: Vec<(Item, &str, Vec<Choice>)>) -> Picker {
        let item = sections
            .first()
            .map_or(Item::Permission, |(item, ..)| *item);
        let mut choices = Vec::new();
        let mut starts = Vec::new();
        for (item, heading, listed) in sections {
            starts.push((choices.len(), heading.to_owned(), item));
            choices.extend(listed);
        }
        Picker {
            sections: starts,
            ..Picker::new(item, title, choices, false)
        }
    }

    /// The setting the last pick sets: the one its choice is under.
    pub fn picked_item(&self) -> Item {
        self.picked
    }

    /// The setting the `at`th choice sets.
    fn item_at(&self, at: usize) -> Item {
        self.sections
            .iter()
            .rev()
            .find(|(from, ..)| *from <= at)
            .map_or(self.item, |(_, _, item)| *item)
    }

    /// A single text field, holding `text` to begin with.
    pub fn text(item: Item, title: &str, text: &str) -> Picker {
        let mut field = Editor::default();
        field.set(text, Vec::new());
        Picker {
            item,
            title: title.to_owned(),
            choices: Vec::new(),
            selected: 0,
            field,
            shape: Shape::Text,
            refused: None,
            sections: Vec::new(),
            picked: item,
        }
    }

    /// The choices as they stand now, for a list left open while what it
    /// lists moves: a host's entry gains the ACP agents it has started one
    /// by one, a host comes and goes, its folders or catalogue arrive. The
    /// pointer stays on the choice it was on, and what is typed stays.
    pub fn refresh(&mut self, choices: Vec<Choice>) {
        // A list of several settings opens only once the agent's catalogue
        // is held, and one setting's choices would not replace it.
        if self.shape == Shape::Text || !self.sections.is_empty() || choices == self.choices {
            return;
        }
        let shown = self.shown();
        let on = shown
            .get(self.selected.min(shown.len().saturating_sub(1)))
            .map(|choice| choice.value.clone());
        self.choices = choices;
        let shown = self.shown();
        self.selected = on
            .and_then(|value| shown.iter().position(|choice| choice.value == value))
            .unwrap_or_else(|| self.selected.min(shown.len().saturating_sub(1)));
    }

    fn filtering(&self) -> bool {
        self.shape != Shape::List
            || (self.sections.is_empty() && self.choices.len() >= FILTERS_FROM)
    }

    /// Why the host would refuse the name typed in a name field; an empty
    /// field names the agent automatically.
    fn name_problem(&self) -> Option<wire::AgentNameProblem> {
        let typed = self.field.text().trim();
        if self.shape != Shape::Text || typed.is_empty() {
            return None;
        }
        wire::agent_name_problem(typed)
    }

    /// The choices the filter keeps, and what is typed as the last.
    fn shown(&self) -> Vec<Choice> {
        if self.shape == Shape::Text {
            return Vec::new();
        }
        let needle = self.field.text().trim().to_lowercase();
        let mut shown: Vec<Choice> = self
            .choices
            .iter()
            .filter(|c| needle.is_empty() || c.label.to_lowercase().contains(&needle))
            .cloned()
            .collect();
        if self.shape == Shape::Typed
            && !needle.is_empty()
            && !shown.iter().any(|c| c.label.to_lowercase() == needle)
        {
            shown.push(Choice {
                label: format!("Use {}", self.field.text().trim()),
                detail: String::new(),
                value: self.field.text().trim().to_owned(),
                current: false,
                disabled: false,
                typed: true,
                caution: false,
            });
        }
        shown
    }

    /// The next choice from `from` in `step`'s direction that can be
    /// picked, or `from` when there is none.
    fn step(shown: &[Choice], from: usize, step: isize) -> usize {
        let mut at = from as isize;
        loop {
            at += step;
            if at < 0 || at as usize >= shown.len() {
                return from;
            }
            if !shown[at as usize].disabled {
                return at as usize;
            }
        }
    }

    /// The `at`th choice shown picked, or when it cannot be (a host that
    /// is away), why.
    fn reach(&mut self, shown: &[Choice], at: usize) -> Pick {
        match shown.get(at) {
            Some(choice) if choice.disabled => {
                self.refused = Some(format!(
                    "{} is {}, so it cannot start an agent now",
                    choice.label, choice.detail
                ));
                Pick::None
            }
            Some(choice) => {
                // A sectioned list never filters: what is shown is every
                // choice, in order.
                self.picked = self.item_at(at);
                Pick::Value(choice.value.clone())
            }
            None => Pick::None,
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Pick {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        self.refused = None;
        if self.shape == Shape::Text {
            return match key.code {
                KeyCode::Esc => Pick::Close,
                // A name the host would refuse is not taken: the field
                // stays open beside its reason.
                KeyCode::Enter if self.name_problem().is_some() => Pick::None,
                KeyCode::Enter => Pick::Value(self.field.text().trim().to_owned()),
                _ => {
                    if !ctrl || matches!(key.code, KeyCode::Char('a' | 'e' | 'k' | 'u' | 'w')) {
                        self.field.key(key);
                    }
                    Pick::None
                }
            };
        }
        let shown = self.shown();
        let selected = self.selected.min(shown.len().saturating_sub(1));
        match key.code {
            KeyCode::Esc => return Pick::Close,
            KeyCode::Up => self.selected = Self::step(&shown, selected, -1),
            KeyCode::Down => self.selected = Self::step(&shown, selected, 1),
            KeyCode::Char('k') if !self.filtering() => {
                self.selected = Self::step(&shown, selected, -1)
            }
            KeyCode::Char('j') if !self.filtering() => {
                self.selected = Self::step(&shown, selected, 1)
            }
            KeyCode::Char(c @ '1'..='9') if !self.filtering() => {
                return self.reach(&shown, c as usize - '1' as usize);
            }
            // The best match fills the field, to go on typing.
            KeyCode::Tab if self.shape == Shape::Typed => {
                if let Some(choice) = shown.get(selected).filter(|c| !c.typed) {
                    let label = choice.label.clone();
                    self.field.set(&label, Vec::new());
                    self.selected = 0;
                }
            }
            KeyCode::Enter => return self.reach(&shown, selected),
            _ if self.filtering() && !ctrl => {
                self.field.key(key);
                self.selected = 0;
            }
            _ => {}
        }
        Pick::None
    }

    /// The flyover's lines inside its border, which choice each line shows,
    /// and the cursor's (column, line) when a field has the keys.
    #[allow(clippy::type_complexity)]
    fn body(
        &self,
        theme: Theme,
    ) -> (
        Vec<Line<'static>>,
        Vec<Option<usize>>,
        Option<(usize, usize)>,
    ) {
        let wide = usize::MAX / 4;
        let mut lines = Vec::new();
        let mut rows = Vec::new();
        let mut cursor = None;
        if self.filtering() {
            // A name's field is the prompt; a filter sits above choices whose
            // own pointer is the one that moves.
            let mark = if self.shape == Shape::Text {
                "› "
            } else {
                "  "
            };
            let mut field = Line::from(Span::styled(mark, theme.muted()));
            let at = text::line_width(&field);
            if self.field.is_empty() {
                let hint = match self.shape {
                    Shape::Text => "named automatically",
                    Shape::Typed if self.item == Item::Folder => "type a path or filter",
                    Shape::Typed => "type a name or filter",
                    Shape::List => "type to filter",
                };
                cursor = Some((at, 0));
                push(&mut field, hint, theme.faint(), wide);
            } else {
                cursor = Some((at + self.field.cursor_chars(), 0));
                push(&mut field, self.field.text(), theme.text(), wide);
            }
            lines.push(field);
            rows.push(None);
            // The reason on a line of its own, so a narrow flyover does
            // not cut it.
            if let Some(problem) = self.name_problem() {
                let mut why = Line::from(Span::raw("  "));
                push(
                    &mut why,
                    crate::words::name_problem(problem),
                    theme.warning(),
                    wide,
                );
                lines.push(why);
                rows.push(None);
            }
        }
        if self.shape == Shape::Text {
            return (lines, rows, cursor);
        }
        let shown = self.shown();
        let selected = self.selected.min(shown.len().saturating_sub(1));
        let from = selected.saturating_sub(SHOWN - 1);
        for (at, choice) in shown.iter().enumerate().skip(from).take(SHOWN) {
            if let Some((_, heading, _)) = self.sections.iter().find(|(start, ..)| *start == at) {
                let mut line = Line::from(Span::raw("  "));
                push(
                    &mut line,
                    heading.clone(),
                    theme.muted().add_modifier(ratatui::style::Modifier::BOLD),
                    wide,
                );
                lines.push(line);
                rows.push(None);
            }
            let lit = at == selected && !choice.disabled;
            let mut row = Line::from(Span::styled(
                if lit { "› " } else { "  " },
                theme.attention(),
            ));
            if !self.filtering() {
                push(&mut row, format!("{}. ", at + 1), theme.muted(), wide);
            }
            let ink = if choice.disabled {
                theme.faint()
            } else if lit {
                theme.bright()
            } else {
                theme.text()
            };
            push(&mut row, choice.label.clone(), ink, wide);
            // The mark before the detail, so a long detail cut at the
            // edge never takes it.
            if choice.current {
                push(&mut row, " ✓", theme.faint(), wide);
            }
            if !choice.detail.is_empty() {
                push(
                    &mut row,
                    format!(" · {}", choice.detail),
                    if choice.caution {
                        theme.warning()
                    } else {
                        theme.faint()
                    },
                    wide,
                );
            }
            lines.push(row);
            rows.push(Some(at));
        }
        if shown.is_empty() {
            let mut none = Line::from(Span::raw("  "));
            push(&mut none, "nothing matches", theme.faint(), wide);
            lines.push(none);
            rows.push(None);
        }
        if let Some(refused) = &self.refused {
            let mut why = Line::from(Span::raw("  "));
            push(&mut why, refused, theme.warning(), wide);
            lines.push(why);
            rows.push(None);
        }
        (lines, rows, cursor)
    }

    /// A click on the `at`th choice shown.
    pub fn click(&mut self, at: usize) -> Pick {
        self.refused = None;
        let shown = self.shown();
        self.reach(&shown, at)
    }

    /// The flyover in its hairline border, its title on the top edge, at
    /// most `room` columns wide. Returns its lines, which choice each line
    /// shows, and the cursor's (column, line) within them.
    #[allow(clippy::type_complexity)]
    fn panel(
        &self,
        room: usize,
        theme: Theme,
    ) -> (
        Vec<Line<'static>>,
        Vec<Option<usize>>,
        Option<(usize, usize)>,
    ) {
        let (body, rows, cursor) = self.body(theme);
        let inner = crate::panel::content_width(&body)
            .max(text::str_width(&self.title) + 3)
            .max(FLYOVER_MIN)
            .min(room.saturating_sub(4).max(8));
        let lines = crate::panel::bordered(&self.title, body, inner, &[], None, theme);
        let rows = std::iter::once(None).chain(rows).chain([None]).collect();
        (
            lines,
            rows,
            cursor.map(|(col, line)| ((col + 2).min(inner + 1), line + 1)),
        )
    }

    /// The keys while it is open, as (key, action) pairs.
    pub fn hints(&self) -> Vec<(&'static str, &'static str)> {
        match self.shape {
            Shape::Text if self.name_problem().is_some() => vec![("esc", "back")],
            Shape::Text => vec![("enter", "save"), ("esc", "back")],
            Shape::Typed => vec![
                ("enter", "pick"),
                ("tab", "fill"),
                ("↑↓", "move"),
                ("esc", "back"),
            ],
            Shape::List => vec![("enter", "pick"), ("↑↓", "move"), ("esc", "back")],
        }
    }
}

/// A flyover as drawn: where it is, where its choices are, and where the
/// cursor goes when a field has the keys.
#[derive(Clone, Debug, Default)]
pub struct Flyover {
    pub rect: Rect,
    /// Each choice's screen row and the index a click picks.
    pub choices: Vec<(u16, usize)>,
    pub cursor: Option<Position>,
}

impl Flyover {
    /// The choice at a screen position, when the flyover covers it.
    pub fn choice_at(&self, x: u16, y: u16) -> Option<usize> {
        let inside = (self.rect.x..self.rect.x + self.rect.width).contains(&x);
        self.choices
            .iter()
            .find(|(row, _)| inside && *row == y)
            .map(|(_, at)| *at)
    }

    pub fn covers(&self, x: u16, y: u16) -> bool {
        (self.rect.x..self.rect.x + self.rect.width).contains(&x)
            && (self.rect.y..self.rect.y + self.rect.height).contains(&y)
    }
}

/// Draws `picker` as a flyover whose foot rests on the row above `above`,
/// its left edge under `anchor` (the setting's column) where it fits, inside
/// `area`.
pub fn draw_flyover(
    paint: &mut Paint<'_>,
    picker: &Picker,
    anchor: u16,
    above: u16,
    area: Rect,
    theme: Theme,
) -> Flyover {
    // Two columns of margin either side, like everything else.
    let room = usize::from(area.width).saturating_sub(4);
    let (lines, rows, cursor) = picker.panel(room, theme);
    let Some((rect, skip)) = crate::panel::rise(paint, lines, anchor, above, area) else {
        return Flyover::default();
    };
    Flyover {
        rect,
        choices: rows
            .into_iter()
            .enumerate()
            .skip(skip)
            .filter_map(|(line, at)| at.map(|at| (rect.y + (line - skip) as u16, at)))
            .collect(),
        cursor: cursor
            .filter(|(_, line)| *line >= skip)
            .map(|(col, line)| Position::new(rect.x + col as u16, rect.y + (line - skip) as u16)),
    }
}

/// A row of the form for an agent used in its own terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Kind,
    Folder,
    Host,
    Worktree,
}

/// The form's rows, in order.
const FIELDS: [Field; 5] = [
    Field::Name,
    Field::Kind,
    Field::Folder,
    Field::Host,
    Field::Worktree,
];

/// What a click on the form lands on.
#[derive(Clone, Debug, PartialEq)]
pub enum FormHit {
    Field(Field),
    /// An agent, by its provider's id.
    Agent(String),
    Host(String),
    Folder(String),
    Worktree,
    Start,
    Cancel,
}

/// What a key or click on the form did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormOutcome {
    None,
    Start,
    Close,
}

/// The form that starts an agent to be used in its own terminal, drawn as
/// a modal over home: no prompt and no model, effort or mode, which that
/// terminal sets itself. Every choice sits in the form, changed in place.
/// Esc backs out one level: out of typing, then out of the form.
#[derive(Debug)]
pub struct Form {
    pub field: Field,
    /// A text row (name, folder) has the keys for typing.
    pub typing: bool,
    name: Editor,
    folder: Editor,
}

/// The form's label column.
const LABEL: usize = 10;
/// The widest the modal is drawn, inside its border.
const MODAL_MOST: usize = 68;

impl Form {
    /// It opens typing into the name.
    pub fn new(setup: &Setup) -> Form {
        let mut name = Editor::default();
        name.set(setup.name.as_deref().unwrap_or(""), Vec::new());
        let mut folder = Editor::default();
        folder.set(&setup.shown(&setup.folder), Vec::new());
        Form {
            field: Field::Name,
            typing: true,
            name,
            folder,
        }
    }

    /// The chosen host said which folders it offers: an empty folder
    /// field takes the one the setup filled from them.
    pub fn folders_arrived(&mut self, setup: &Setup) {
        if self.folder.is_empty() && !setup.folder.is_empty() {
            self.folder.set(&setup.shown(&setup.folder), Vec::new());
        }
    }

    /// The typed name and folder into `setup`, before it starts.
    pub fn apply(&self, setup: &mut Setup) {
        setup.pick(Item::Name, self.name.text());
        setup.pick(Item::Folder, self.folder.text());
    }

    /// Starts the agent, or with no folder yet, has the person type one.
    fn start(&mut self, setup: &mut Setup) -> FormOutcome {
        self.apply(setup);
        // A name the host would refuse is fixed here, not after the prompt.
        if setup
            .name
            .as_deref()
            .is_some_and(|name| wire::agent_name_problem(name).is_some())
        {
            self.field = Field::Name;
            self.typing = true;
            return FormOutcome::None;
        }
        if setup.folder.is_empty() {
            self.field = Field::Folder;
            self.typing = true;
            return FormOutcome::None;
        }
        FormOutcome::Start
    }

    /// Another host: the folder field follows the folder chosen there.
    fn host_changed(&mut self, setup: &mut Setup) {
        setup.fill_folder();
        self.folder.set(&setup.shown(&setup.folder), Vec::new());
    }

    fn text_row(field: Field) -> bool {
        matches!(field, Field::Name | Field::Folder)
    }

    /// The folders matching what is typed.
    fn folders(&self, setup: &Setup) -> Vec<String> {
        let typed = self.folder.text().trim().to_lowercase();
        setup
            .folder_choices()
            .into_iter()
            .map(|folder| setup.shown(&folder))
            .filter(|folder| typed.is_empty() || folder.to_lowercase().contains(&typed))
            .collect()
    }

    fn move_field(&mut self, step: isize) {
        let at = FIELDS.iter().position(|f| *f == self.field).unwrap_or(0) as isize;
        let next = (at + step).clamp(0, FIELDS.len() as isize - 1) as usize;
        self.field = FIELDS[next];
    }

    /// The next choice on a choice row, or the worktree flipped.
    fn change(&mut self, setup: &mut Setup, fleet: &FleetState, step: isize) {
        match self.field {
            Field::Kind => {
                let listed = offered(fleet, &setup.host);
                if !listed.is_empty() {
                    let at = listed
                        .iter()
                        .position(|offer| offer.provider == setup.agent)
                        .unwrap_or(0) as isize;
                    let next = (at + step).rem_euclid(listed.len() as isize) as usize;
                    let id = listed[next].provider.clone();
                    setup.pick(Item::Kind, &id);
                }
            }
            Field::Host => {
                let choices = hosts(fleet, setup, false);
                let at = choices.iter().position(|c| c.current).unwrap_or(0);
                let next = Picker::step(&choices, at, step);
                if let Some(choice) = choices.get(next) {
                    setup.pick(Item::Host, &choice.value);
                    self.host_changed(setup);
                }
            }
            Field::Worktree => setup.pick(Item::Worktree, ""),
            Field::Name | Field::Folder => {}
        }
    }

    pub fn key(&mut self, setup: &mut Setup, fleet: &FleetState, key: KeyEvent) -> FormOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.typing {
            match key.code {
                KeyCode::Esc => self.typing = false,
                KeyCode::Enter => {
                    self.typing = false;
                    self.move_field(1);
                }
                KeyCode::Up | KeyCode::BackTab => {
                    self.typing = false;
                    self.move_field(-1);
                }
                KeyCode::Down => {
                    self.typing = false;
                    self.move_field(1);
                }
                // The folder's best match fills it; again, it moves on.
                KeyCode::Tab => {
                    let top = (self.field == Field::Folder)
                        .then(|| self.folders(setup).into_iter().next())
                        .flatten()
                        .filter(|top| top != self.folder.text().trim());
                    match top {
                        Some(top) => self.folder.set(&top, Vec::new()),
                        None => {
                            self.typing = false;
                            self.move_field(1);
                        }
                    }
                }
                _ if self.field == Field::Name => {
                    self.name.key(key);
                }
                _ => {
                    self.folder.key(key);
                }
            }
            return FormOutcome::None;
        }
        match key.code {
            KeyCode::Esc => return FormOutcome::Close,
            KeyCode::Up | KeyCode::BackTab => self.move_field(-1),
            KeyCode::Down | KeyCode::Tab => self.move_field(1),
            KeyCode::Char('k') if !ctrl => self.move_field(-1),
            KeyCode::Char('j') if !ctrl => self.move_field(1),
            KeyCode::Left => self.change(setup, fleet, -1),
            KeyCode::Right => self.change(setup, fleet, 1),
            KeyCode::Char('h') if !ctrl => self.change(setup, fleet, -1),
            KeyCode::Char('l') if !ctrl => self.change(setup, fleet, 1),
            KeyCode::Char(' ') if self.field == Field::Worktree => setup.pick(Item::Worktree, ""),
            KeyCode::Enter if Self::text_row(self.field) => self.typing = true,
            KeyCode::Enter => return self.start(setup),
            _ => {}
        }
        FormOutcome::None
    }

    /// A click on the form.
    pub fn click(&mut self, setup: &mut Setup, hit: FormHit) -> FormOutcome {
        match hit {
            FormHit::Field(field) => {
                self.field = field;
                self.typing = Self::text_row(field);
            }
            FormHit::Agent(id) => {
                self.field = Field::Kind;
                self.typing = false;
                setup.pick(Item::Kind, &id);
            }
            FormHit::Host(value) => {
                self.field = Field::Host;
                self.typing = false;
                setup.pick(Item::Host, &value);
                self.host_changed(setup);
            }
            FormHit::Folder(folder) => {
                self.field = Field::Folder;
                self.folder.set(&folder, Vec::new());
            }
            FormHit::Worktree => {
                self.field = Field::Worktree;
                self.typing = false;
                setup.pick(Item::Worktree, "");
            }
            FormHit::Start => return self.start(setup),
            FormHit::Cancel => return FormOutcome::Close,
        }
        FormOutcome::None
    }

    /// The keys for where the form is, as (key, action) pairs.
    fn legend(&self) -> Vec<(&'static str, &'static str)> {
        if self.typing {
            let mut keys = vec![("enter", "next")];
            if self.field == Field::Folder {
                keys.push(("tab", "fill"));
            }
            keys.push(("esc", "done"));
            return keys;
        }
        let mut keys = match self.field {
            Field::Name | Field::Folder => vec![("enter", "edit")],
            Field::Kind | Field::Host => vec![("enter", "start"), ("←→", "choose")],
            Field::Worktree => vec![("enter", "start"), ("space", "toggle")],
        };
        keys.push(("↑↓", "move"));
        keys.push(("esc", "cancel"));
        keys
    }

    /// The modal, at most `room` columns wide: its lines, each line's click
    /// targets as (line, from, to, hit) in the modal's own columns, and the
    /// cursor's (column, line) while a text row is typed into. `error` is
    /// why the last start failed, said under the rows.
    #[allow(clippy::type_complexity)]
    pub fn modal(
        &self,
        setup: &Setup,
        fleet: &FleetState,
        error: Option<&str>,
        room: usize,
        theme: Theme,
    ) -> (
        Vec<Line<'static>>,
        Vec<(usize, usize, usize, FormHit)>,
        Option<(usize, usize)>,
    ) {
        let inner = room.saturating_sub(4).min(MODAL_MOST);
        let wide = inner;
        let edge = theme.hairline();
        let mut rows: Vec<(Line<'static>, Vec<(usize, usize, FormHit)>, bool)> = Vec::new();
        let mut cursor = None;
        rows.push((Line::default(), Vec::new(), false));
        for field in FIELDS {
            let current = self.field == field;
            let mut line = Line::from(Span::raw(" "));
            let label = match field {
                Field::Name => "Name",
                Field::Kind => "Agent",
                Field::Folder => "Folder",
                Field::Host => "Device",
                Field::Worktree => "Worktree",
            };
            let label_ink = if current {
                theme.bright()
            } else {
                theme.muted()
            };
            push(&mut line, format!("{label:<LABEL$}"), label_ink, wide);
            let mut spots = vec![(0, text::line_width(&line), FormHit::Field(field))];
            // A choice as a chip: the chosen one on the highlight surface (a
            // step further on the current row), the rest plain.
            let mut chip =
                |line: &mut Line<'static>, words: String, on: bool, off: bool, hit: FormHit| {
                    let from = text::line_width(line);
                    let style = if off {
                        theme.faint()
                    } else if on && current {
                        theme.chip_raised()
                    } else if on {
                        theme.chip()
                    } else {
                        theme.text()
                    };
                    push(line, format!(" {words} "), style, wide);
                    if !off {
                        spots.push((from, text::line_width(line), hit));
                    }
                    push(line, " ", theme.text(), wide);
                };
            match field {
                Field::Name | Field::Folder => {
                    let editor = if field == Field::Name {
                        &self.name
                    } else {
                        &self.folder
                    };
                    let at = text::line_width(&line);
                    if editor.is_empty() {
                        let hint = if field == Field::Name {
                            "named automatically"
                        } else {
                            "a folder on that device"
                        };
                        push(&mut line, hint, theme.faint(), wide);
                    } else {
                        push(&mut line, editor.text(), theme.text(), wide);
                        if field == Field::Name {
                            name_problem(&mut line, editor.text(), theme);
                        }
                    }
                    if current && self.typing {
                        cursor = Some((at + editor.cursor_chars(), rows.len()));
                    }
                }
                Field::Kind => {
                    for offer in offered(fleet, &setup.host) {
                        // A chip shares its line with the others, so it
                        // says only that the agent is signed out; the
                        // picker gives the host's words for signing in.
                        let mut words = offer.name().to_owned();
                        if offer.signed_in() == Some(false) {
                            words.push_str(" · not signed in");
                        }
                        chip(
                            &mut line,
                            words,
                            offer.provider == setup.agent,
                            false,
                            FormHit::Agent(offer.provider.clone()),
                        );
                    }
                }
                Field::Host => {
                    for host in hosts(fleet, setup, false) {
                        let words = if host.detail.is_empty() {
                            host.label.clone()
                        } else {
                            format!("{} · {}", host.label, host.detail)
                        };
                        chip(
                            &mut line,
                            words,
                            host.current,
                            host.disabled,
                            FormHit::Host(host.value.clone()),
                        );
                    }
                }
                Field::Worktree => {
                    let from = text::line_width(&line);
                    let mark = if setup.worktree { "[✓] " } else { "[ ] " };
                    push(&mut line, mark, theme.text(), wide);
                    push(&mut line, "new worktree", theme.text(), wide);
                    spots.push((from, text::line_width(&line), FormHit::Worktree));
                }
            }
            rows.push((line, spots, current));
            // Typing a folder: the folders it could be, under it.
            if field == Field::Folder && current && self.typing {
                let folders = self.folders(setup);
                let mut more = Line::from(Span::raw(" ".repeat(1 + LABEL)));
                let mut spots = Vec::new();
                for (i, folder) in folders.iter().take(4).enumerate() {
                    if i > 0 {
                        push(&mut more, " · ", theme.faint(), wide);
                    }
                    let from = text::line_width(&more);
                    let ink = if i == 0 { theme.muted() } else { theme.faint() };
                    push(&mut more, folder.clone(), ink, wide);
                    spots.push((
                        from,
                        text::line_width(&more),
                        FormHit::Folder(folder.clone()),
                    ));
                }
                if !folders.is_empty() {
                    rows.push((more, spots, false));
                }
            }
        }
        if let Some(error) = error {
            rows.push((Line::default(), Vec::new(), false));
            let words = format!("Could not start the agent: {error}");
            for words in text::wrap(&words, wide.saturating_sub(2)) {
                let mut line = Line::from(Span::raw(" "));
                push(&mut line, words, theme.warning(), wide);
                rows.push((line, Vec::new(), false));
            }
        }
        rows.push((Line::default(), Vec::new(), false));
        let mut buttons = Line::from(Span::raw(" "));
        let mut spots = Vec::new();
        for (words, hit) in [("[Start]", FormHit::Start), ("[Cancel]", FormHit::Cancel)] {
            let from = text::line_width(&buttons);
            push(&mut buttons, words, theme.text(), wide);
            spots.push((from, text::line_width(&buttons), hit));
            push(&mut buttons, "  ", theme.text(), wide);
        }
        rows.push((buttons, spots, false));
        let mut legend = Line::from(Span::raw(" "));
        for (i, (keys, action)) in self.legend().into_iter().enumerate() {
            if i > 0 {
                push(&mut legend, "   ", theme.faint(), wide);
            }
            push(&mut legend, keys, theme.muted(), wide);
            push(&mut legend, format!(" {action}"), theme.faint(), wide);
        }
        rows.push((legend, Vec::new(), false));

        // In its hairline border, the title on the top edge; the current row
        // on the flat highlight, edge to edge inside the border.
        let mut lines = Vec::new();
        let mut hits = Vec::new();
        let mut top = Line::from(Span::styled("╭─ ", edge));
        push(&mut top, "New Agent", theme.muted(), inner + 4);
        push(&mut top, " ", edge, inner + 4);
        let used = text::line_width(&top);
        push(
            &mut top,
            "─".repeat((inner + 3).saturating_sub(used)),
            edge,
            inner + 4,
        );
        push(&mut top, "╮", edge, inner + 4);
        lines.push(top);
        let highlight = theme.row_surface();
        for (at, (line, spots, current)) in rows.into_iter().enumerate() {
            let mut body = Line::default();
            for span in line.spans {
                push(&mut body, &span.content, span.style, inner);
            }
            text::pad_to(&mut body, inner);
            if current && let Some(surface) = highlight {
                for span in &mut body.spans {
                    if span.style.bg.is_none() {
                        span.style = span.style.patch(surface);
                    }
                }
            }
            let mut row = Line::from(Span::styled("│ ", edge));
            row.spans.extend(body.spans);
            push(&mut row, " │", edge, inner + 4);
            lines.push(row);
            for (from, to, hit) in spots {
                hits.push((1 + at, 2 + from, 2 + to.min(inner), hit));
            }
        }
        let mut bottom = Line::from(Span::styled("╰", edge));
        push(&mut bottom, "─".repeat(inner + 2), edge, inner + 4);
        push(&mut bottom, "╯", edge, inner + 4);
        lines.push(bottom);
        (
            lines,
            hits,
            cursor.map(|(col, line)| ((2 + col).min(inner + 1), 1 + line)),
        )
    }
}

/// After a typed agent name, why the host will refuse it, if it will.
fn name_problem(line: &mut Line<'static>, typed: &str, theme: Theme) {
    if let Some(problem) = wire::agent_name_problem(typed.trim()) {
        line.spans.push(Span::styled(" · ", theme.muted()));
        line.spans.push(Span::styled(
            crate::words::name_problem(problem),
            theme.warning(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{host_of_value, host_value};

    /// A host id survives a choice's value whatever its bytes: ids are
    /// rarely valid text.
    #[test]
    fn a_host_id_round_trips_through_a_choice() {
        let id = [
            0x9f, 0x61, 0xc7, 0x4c, 0x13, 0xf4, 0x46, 0xbb, 0x97, 0x2d, 0x66, 0xb0, 0x8c, 0x84,
            0x4f, 0x44,
        ];
        assert_eq!(host_of_value(&host_value(&id)), Some(id.to_vec()));
        assert_eq!(host_of_value("zz"), None);
        assert_eq!(host_of_value("abc"), None);
    }
}
