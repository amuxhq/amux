//! A new agent's settings before it exists: its name, which agent, its
//! model, effort, permission and mode, where it works and on which machine.
//! What there is to pick comes from the chosen host's catalogue for the
//! chosen agent, asked of that host before any agent runs there. The
//! flyover that changes one of them, which a running chat also uses for its
//! model and effort.
//!
//! A person picks from the agents the chosen host offers, each by the name
//! the host gives it: Claude, Codex, and every other agent the host runs,
//! a person's own included. What runs behind it is the host's to say.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ui_state::FleetState;
use ui_view::{NewAgentChoices, NewAgentPick, Reach, SettingChange, SettingsView};
use wire::{CreateAgentRequest, PromptSubmission};

use crate::editor::Editor;
use crate::text::{self, push};
use crate::theme::Theme;

/// The agents `host` offers, in the order its entry lists them.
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
    fleet.host(host)?.provider(provider)?.signed_in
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
    /// A chat started outside amux, continued as a copy.
    Continue,
}

/// What a new agent will be.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    /// None: named for the person automatically.
    pub name: Option<String>,
    /// The provider's id; empty until the host has said what it offers,
    /// when it is the first the host lists.
    pub agent: String,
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
    /// The folders the chosen host offers, once it has said: its repositories,
    /// then the folders its agents ran in lately.
    pub folders: Option<(Vec<u8>, Vec<String>)>,
    /// The chats the chosen host has from outside amux, once it has said,
    /// newest first.
    pub outside: Option<(Vec<u8>, Vec<wire::OutsideChat>)>,
    /// The outside chat the agent continues a copy of.
    pub continued: Option<wire::OutsideChat>,
}

impl Setup {
    /// From home: the defaults, in the folder the client started in.
    pub fn defaults(working_dir: &str, local_host: &[u8]) -> Setup {
        Setup {
            name: None,
            agent: String::new(),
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
            folders: None,
            outside: None,
            continued: None,
        }
    }

    /// With no agent chosen, or one the chosen host does not offer, the
    /// first the host offers, once it has said; the picks made for another
    /// agent do not carry over.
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
    }

    /// Why the first message's attachments cannot go to the picked agent,
    /// by what its host says that agent can do: an image to one that takes
    /// none. None when they can, or when
    /// the host has not said what the agent can do.
    pub fn untaken(&self, fleet: &FleetState, attachments: &[wire::Attachment]) -> Option<String> {
        let can = fleet
            .host(&self.host)
            .and_then(|entry| entry.provider(&self.agent))
            .and_then(|offer| offer.capabilities)?;
        let what = match ui_view::untaken_by(&can, attachments)? {
            ui_view::Untaken::Images => "images",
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

    /// A running agent's settings, to start a sibling: whatever the chat
    /// did not report is left to its host.
    pub fn sibling(mut self, provider: &str) -> Setup {
        self.agent = provider.to_owned();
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
    /// now.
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
        let mut groups = vec![
            vec![(Item::Name, name)],
            runs,
            place,
            vec![(Item::Host, host_name(fleet, &self.host))],
        ];
        match &self.continued {
            Some(chat) => groups.push(vec![(
                Item::Continue,
                format!("continues “{}”", text::ellipsize(&chat.title, 18)),
            )]),
            None if !self.outside_here().is_empty() => {
                groups.push(vec![(Item::Continue, "Continue a chat…".to_owned())]);
            }
            None => {}
        }
        groups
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
                    caution: offer.signed_in == Some(false),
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
            Item::Continue => self.continue_choices(fleet),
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
            Item::Model => self.offered.is_none() || view.changeable.model,
            Item::Effort => view.changeable.effort,
            Item::Permission => view.changeable.permission || view.changeable.mode,
            Item::Mode => view.changeable.mode,
            Item::Continue => self.continued.is_some() || !self.outside_here().is_empty(),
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
    /// the provider's own cycle, as the host's catalogue says.
    fn plan_after(&self) -> Option<String> {
        self.offered()
            .modes
            .into_iter()
            .find(|mode| mode.plans && mode.holds_permission)
            .map(|plan| plan.after_permission)
    }

    /// What Shift+Tab steps to, as in a chat: one cycle through the
    /// permissions that still ask and plan, where the provider holds both
    /// in one setting; else the next mode when the agent offers modes,
    /// otherwise the next permission that still asks before acting.
    fn next_step(&self) -> Option<SettingChange> {
        ui_view::cycle_step(&self.view(), self.plan_after().as_deref())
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
                    self.continued = None;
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
                    self.continued = None;
                }
            }
            Item::Worktree => self.worktree = !self.worktree,
            // A chat brings its agent and its folder; picking "a new chat"
            // keeps them.
            Item::Continue => {
                let chat = self
                    .outside_here()
                    .iter()
                    .find(|chat| chat.session == value)
                    .cloned();
                if let Some(chat) = &chat {
                    if chat.provider != self.agent {
                        self.agent = chat.provider.clone();
                        self.offered = None;
                        self.start_from_defaults();
                    }
                    self.folder = chat.folder.clone();
                }
                self.continued = chat;
            }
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

    /// The chats outside amux `host` has, newest first.
    pub fn take_outside(&mut self, host: &[u8], chats: Vec<wire::OutsideChat>) {
        self.outside = Some((host.to_vec(), chats));
    }

    /// Whether the setup has asked the chosen host for its outside chats.
    pub fn holds_outside(&self) -> bool {
        self.outside
            .as_ref()
            .is_some_and(|(held, _)| *held == self.host)
    }

    fn outside_here(&self) -> &[wire::OutsideChat] {
        match &self.outside {
            Some((host, chats)) if *host == self.host => chats,
            _ => &[],
        }
    }

    /// "Continue a chat…": a new chat first, then each outside chat with
    /// its agent, folder and how long ago it was last active.
    fn continue_choices(&self, fleet: &FleetState) -> Vec<Choice> {
        let now = i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
        )
        .unwrap_or(i64::MAX);
        let mut choices = vec![Choice {
            label: "A new chat".to_owned(),
            detail: String::new(),
            value: String::new(),
            current: self.continued.is_none(),
            disabled: false,
            typed: false,
            caution: false,
        }];
        choices.extend(self.outside_here().iter().map(|chat| {
            let when = text::age(now, i64::try_from(chat.last_active_ms).unwrap_or(0));
            let when = match when.as_str() {
                "now" | "" => when,
                _ => format!("{when} ago"),
            };
            Choice {
                label: text::ellipsize(&chat.title, 48),
                detail: format!(
                    "{} · {} · {when}",
                    agent_name(fleet, &self.host, &chat.provider),
                    self.shown(&chat.folder)
                ),
                value: chat.session.clone(),
                current: self
                    .continued
                    .as_ref()
                    .is_some_and(|continued| continued.session == chat.session),
                disabled: false,
                typed: false,
                caution: false,
            }
        }));
        choices
    }

    /// Whether the setup holds `folders` as `host`'s already.
    pub fn holds_folders(&self, host: &[u8], folders: &[String]) -> bool {
        self.folders
            .as_ref()
            .is_some_and(|(held, offered)| held == host && offered == folders)
    }

    /// The create request, with the first prompt when there is one: the
    /// agent in the kind its host starts it as, with what was picked. It is
    /// made on the chosen host, [`Setup::host`], which the call is addressed
    /// to; the request itself names no host.
    pub fn request(
        &self,
        agent_id: Vec<u8>,
        prompt: Option<PromptSubmission>,
    ) -> CreateAgentRequest {
        let chosen = self.chosen();
        CreateAgentRequest {
            agent_id,
            name: self.name.clone(),
            folder: self.folder.clone(),
            initial_prompt: prompt,
            new_workspace: self.worktree,
            continue_from: self.continued.as_ref().map(|chat| wire::ContinueFrom {
                session: chat.session.clone(),
                folder: chat.folder.clone(),
                when_written_to: false,
                last_active_ms: chat.last_active_ms,
                title: chat.title.clone(),
            }),
            // What a chat's sibling merely copied is not the person's pick.
            remember_model: self.model.is_some() && self.model != self.copied.0,
            remember_effort: self.effort.is_some() && self.effort != self.copied.1,
            ..ui_view::create_request(&self.agent, &chosen)
        }
    }
}

/// "not signed in" when the host has said the agent is signed out there,
/// with what its provider says to do about it.
fn not_signed_in(offer: &wire::ProviderOnHost) -> String {
    if offer.signed_in != Some(false) {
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

/// The modes, the one in force marked. A current mode the catalogue does
/// not list is shown but not picked: the agent did not offer it, so
/// setting it could only fail.
pub(crate) fn mode_choices(view: &SettingsView) -> Vec<Choice> {
    view.modes
        .iter()
        .map(|mode| Choice {
            label: crate::words::mode_words(mode),
            detail: String::new(),
            value: mode.value.clone(),
            current: mode.current,
            disabled: mode.unlisted,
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
    if view.changeable.permission {
        sections.push((Item::Permission, "Permission", permission_choices(view)));
    }
    if view.changeable.mode {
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
    match (view.changeable.permission, view.changeable.mode) {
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

#[cfg(test)]
mod tests {
    use ui_view::{ModeChoice, SettingsView};

    use super::{host_of_value, host_value, mode_choices};

    /// A mode the agent reports but its catalogue does not list stays in
    /// the picker as the current one, and cannot be picked: setting it
    /// would ask for a mode the agent never offered.
    #[test]
    fn an_unlisted_current_mode_is_shown_but_not_picked() {
        let mode = |value: &str, current, unlisted| ModeChoice {
            value: value.into(),
            display_name: value.into(),
            current,
            unlisted,
            normal: value == "default",
        };
        let view = SettingsView {
            modes: vec![
                mode("default", false, false),
                mode("plan", false, false),
                mode("odd", true, true),
            ],
            ..SettingsView::default()
        };
        let choices = mode_choices(&view);
        let picked: Vec<_> = choices
            .iter()
            .map(|choice| (choice.value.as_str(), choice.current, choice.disabled))
            .collect();
        assert_eq!(
            picked,
            [
                ("default", false, false),
                ("plan", false, false),
                ("odd", true, true)
            ]
        );
    }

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
