//! The settings view: what the agent offers to change (model, effort,
//! permission, mode) with the current value of each marked, how each one
//! changes from a client, and the commands it offers. The same choices,
//! built from a host's catalogue, make a new agent's settings before it
//! exists, and a pick there is applied here so both clients keep the same
//! rules.
//!
//! Everything offered comes from a catalogue; a client never supplies a
//! list of its own, and every value here is a typed fact each client words.

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ui_state::SessionState;
use wire::Kind;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SettingsView {
    /// The offered models, then a current model the catalogue does not
    /// list.
    pub models: Vec<ModelChoice>,
    /// The current model's efforts, then a current effort outside them.
    pub efforts: Vec<EffortChoice>,
    /// The offered permissions, then a current one the catalogue does not
    /// list.
    pub permissions: Vec<PermissionChoice>,
    /// The offered modes, then a current one the catalogue does not list;
    /// empty for an agent without modes. Whether the agent plans first is
    /// a mode (Codex's, Claude's and the built-in ACP agents' plan, beside
    /// one that does not plan), which a client with room shows as a
    /// toggle beside the permissions.
    pub modes: Vec<ModeChoice>,
    /// How each setting changes from a client.
    pub changeable: Changeability,
    pub commands: Vec<CommandView>,
}

/// How each of an agent's settings changes from a client.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Changeability {
    pub model: Changeable,
    pub effort: Changeable,
    pub permission: Changeable,
    pub mode: Changeable,
}

/// How one setting changes from a client. `Pick`: a pick from its list
/// sets it. `Cycle`: only stepping to the agent's next one changes it, never
/// a pick (terminal Claude's permission, which its own cycle key steps).
/// `ByTyping`: only the agent's own command, named here ("/model"), typed in
/// the composer as any prompt (terminal Claude's model and effort).
/// `NotOffered`: nothing to pick from, as the agent offers none yet, or
/// none of this setting at all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum Changeable {
    Pick,
    Cycle,
    ByTyping(String),
    #[default]
    NotOffered,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ModelChoice {
    /// What a model input names.
    pub value: String,
    /// The name a person reads: the catalogue's, else (for the running
    /// model) the interpreter's, else the value.
    pub display_name: String,
    pub description: String,
    /// The efforts it takes, in the provider's order.
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub current: bool,
    /// Current, but the catalogue does not list it: the agent reports it,
    /// or a new agent was given it elsewhere (the installation's settings,
    /// a chat, typed).
    pub unlisted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct EffortChoice {
    pub value: String,
    pub current: bool,
    /// What the model runs at when none is chosen.
    pub default: bool,
    pub unlisted: bool,
}

/// A permission: how much the agent may do without asking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct PermissionChoice {
    /// What a permission input names. Empty when `custom`.
    pub value: String,
    /// The name a person reads: the catalogue's, else the value; empty when
    /// `custom`.
    pub display_name: String,
    /// Codex settings that match no named permission.
    pub custom: bool,
    pub current: bool,
    pub unlisted: bool,
    /// The agent's ordinary one, which a client may leave unsaid.
    pub normal: bool,
    /// Under it the agent acts without asking first.
    pub never_asks: bool,
    /// A pick sets it now: the agent offers it to be set and the model
    /// takes it.
    pub settable: bool,
}

/// A mode: how the agent works (whether it plans first, and an ACP
/// agent's other modes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ModeChoice {
    /// What a mode input names.
    pub value: String,
    /// The name a person reads: the catalogue's, else the value.
    pub display_name: String,
    pub current: bool,
    pub unlisted: bool,
    pub normal: bool,
    pub settable: bool,
}

/// What a running agent's controls come to, said beside its composer: the
/// model by the name a person reads, the effort in force, and the
/// permission and mode only while they are not the agent's normal ones.
/// Neither is said until the agent's catalogue lists some, which says
/// which one is normal, except plan, which is never an agent's normal
/// mode; once it does, a reported mode the catalogue does not list is said
/// as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ControlsSummary {
    /// None until the agent says which model runs.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<PermissionChoice>,
    pub mode: Option<ModeChoice>,
}

/// A person's pick on the settings view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum SettingChange {
    Model(String),
    Effort(String),
    /// A permission by its value.
    Permission(String),
    /// A mode by its value.
    Mode(String),
    /// The next permission in the agent's own cycle.
    CyclePermission,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct CommandView {
    pub name: String,
    pub description: String,
    pub argument_hint: String,
    /// A plugin's namespace or the provider's scope word; empty when the
    /// provider does not say.
    pub source: String,
    /// What the person types before the name: "/" for a command, "$" for a
    /// Codex skill.
    pub sigil: String,
    /// It may be typed anywhere in a message, not only at its start.
    pub anywhere: bool,
}

/// A command the client runs itself, on every kind, and never sends to the
/// agent: amux's model and effort pickers and amux's rename.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ClientCommand {
    Model,
    Effort,
    Rename,
}

impl ClientCommand {
    fn name(self) -> &'static str {
        match self {
            ClientCommand::Model => "model",
            ClientCommand::Effort => "effort",
            ClientCommand::Rename => "rename",
        }
    }

    fn view(self) -> CommandView {
        let (description, argument_hint) = match self {
            ClientCommand::Model => ("Choose the model the agent runs", "[model]"),
            ClientCommand::Effort => ("Choose how hard the model thinks", "[effort]"),
            ClientCommand::Rename => ("Rename the agent", "<name>"),
        };
        CommandView {
            name: self.name().to_owned(),
            description: description.to_owned(),
            argument_hint: argument_hint.to_owned(),
            source: String::new(),
            sigil: "/".to_owned(),
            anywhere: false,
        }
    }
}

/// The client's own commands this agent offers: the model and effort only
/// when there is a choice to make (two models listed; two efforts for the
/// running model, or for any model while the running one is unknown), and
/// rename always. Terminal Claude has none of the model or effort inputs, so
/// there its picks are typed as Claude's own commands.
fn clients_commands(models: &[ModelChoice], current: Option<&ModelChoice>) -> Vec<ClientCommand> {
    let listed = || models.iter().filter(|model| !model.unlisted);
    let mut own = Vec::new();
    if listed().count() >= 2 {
        own.push(ClientCommand::Model);
    }
    let efforts = |model: &ModelChoice| model.efforts.len() >= 2;
    let effort_choice = match current.filter(|model| !model.unlisted) {
        Some(model) => efforts(model),
        None => listed().any(efforts),
    };
    if effort_choice {
        own.push(ClientCommand::Effort);
    }
    own.push(ClientCommand::Rename);
    own
}

/// What a message typed into the composer is, when it starts with "/".
#[derive(Clone, Debug, PartialEq)]
pub enum Slash {
    /// Not a command the client handles: it is sent as typed. Claude runs
    /// its own commands from the text; anything else is a prompt.
    Prompt,
    /// The client's picker for this setting, which a bare command opens.
    Pick(ClientCommand),
    /// The client's command with its value: send this input, never the text.
    Set(wire::Input),
    /// The client's command with a value it sets by typing the agent's own
    /// command (terminal Claude takes no model or effort input): send this
    /// text as typed.
    Typed(String),
    /// amux's rename to this name; empty when none was given.
    Rename(String),
    /// A command this agent does not run: Codex runs only the commands amux
    /// implements for it and its skills, and anything else would reach its
    /// model as words. Refused in the composer, with the commands it does
    /// run.
    Refused {
        command: String,
        offered: Vec<String>,
        /// How the agent takes what was meant, when it names something it
        /// takes another way: "$name" for a Codex skill.
        hint: Option<String>,
    },
    /// The client's command names a value the agent does not offer.
    Unknown {
        command: ClientCommand,
        value: String,
        offered: Vec<String>,
    },
}

/// What `text` typed into this chat's composer is: the client's own
/// command, an agent's command it does not run, or words to send. Only a
/// first word of a slash and a name (no other slash, so a path is words)
/// is a command.
pub fn slash(state: &SessionState, text: &str) -> Slash {
    let text = text.trim();
    let Some(rest) = text.strip_prefix('/') else {
        return Slash::Prompt;
    };
    let (name, value) = match rest.split_once(char::is_whitespace) {
        Some((name, value)) => (name, value.trim()),
        None => (rest, ""),
    };
    let is_name = name
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
    if !is_name {
        return Slash::Prompt;
    }
    let kind = state.kind();
    let view = settings(state);
    let own = [
        ClientCommand::Model,
        ClientCommand::Effort,
        ClientCommand::Rename,
    ]
    .into_iter()
    .find(|own| own.name() == name && view.commands.iter().any(|offered| offered.name == name));
    match own {
        Some(ClientCommand::Rename) => Slash::Rename(value.to_owned()),
        Some(command) if value.is_empty() => Slash::Pick(command),
        Some(command) => {
            let (offered, change) = match command {
                ClientCommand::Model => {
                    let models = &view.models;
                    let found = models.iter().find(|model| {
                        model.value == value || model.display_name.eq_ignore_ascii_case(value)
                    });
                    (
                        models.iter().map(|model| model.value.clone()).collect(),
                        found.map(|model| SettingChange::Model(model.value.clone())),
                    )
                }
                _ => (
                    view.efforts
                        .iter()
                        .map(|effort| effort.value.clone())
                        .collect(),
                    view.efforts
                        .iter()
                        .find(|effort| effort.value.eq_ignore_ascii_case(value))
                        .map(|effort| SettingChange::Effort(effort.value.clone())),
                ),
            };
            let Some(change) = change else {
                return Slash::Unknown {
                    command,
                    value: value.to_owned(),
                    offered,
                };
            };
            match setting_input(kind, &change) {
                Some(input) => Slash::Set(input),
                None => typed_setting(state, &change).map_or(Slash::Prompt, Slash::Typed),
            }
        }
        // An agent that refuses a command it does not list (Codex) is
        // told nothing it would refuse.
        None if !state.capabilities().passes_unknown_commands => {
            let commands: Vec<String> = view
                .commands
                .iter()
                .filter(|offered| offered.sigil == "/")
                .map(|offered| offered.name.clone())
                .collect();
            if commands.iter().any(|command| command == name) {
                return Slash::Prompt;
            }
            // A skill is mentioned, never run after a slash.
            let hint = view
                .commands
                .iter()
                .find(|offered| offered.sigil == "$" && offered.name == name)
                .map(|skill| format!("${}", skill.name));
            Slash::Refused {
                command: name.to_owned(),
                offered: commands,
                hint,
            }
        }
        None => Slash::Prompt,
    }
}

/// A pick as the agent's own command, typed as any prompt, for a setting
/// its capabilities say changes only by typing that command (terminal
/// Claude's model and effort); None for any other.
pub fn typed_setting(state: &SessionState, change: &SettingChange) -> Option<String> {
    let changeable = settings(state).changeable;
    let (by, value) = match change {
        SettingChange::Model(value) => (changeable.model, value),
        SettingChange::Effort(value) => (changeable.effort, value),
        SettingChange::Permission(value) => (changeable.permission, value),
        SettingChange::Mode(value) => (changeable.mode, value),
        SettingChange::CyclePermission => return None,
    };
    match by {
        Changeable::ByTyping(command) => Some(format!("{command} {value}")),
        _ => None,
    }
}

/// What a new agent will start with, by catalogue values. None leaves the
/// model, effort and permission to the host's defaults, and starts in the
/// agent's normal mode.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct NewAgentChoices {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
    pub mode: Option<String>,
}

/// A person's pick for a new agent; None goes back to the host's default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum NewAgentPick {
    Model(Option<String>),
    Effort(Option<String>),
    Permission(Option<String>),
    Mode(Option<String>),
}

/// The effort the agent runs at: the one it reports, else its current
/// model's default. Codex reports none until one is chosen, which means
/// the model's default, and its model list says what that is.
fn effort_in_force(agent: &ui_state::AgentState) -> Option<String> {
    if agent.effort.is_some() {
        return agent.effort.clone();
    }
    offered_model(&agent.models, agent.model.as_deref()?)
        .and_then(|model| model.default_effort.clone())
}

/// The offered model `model` names: by value, else the first alias that
/// resolves to it (several may; the one named exactly wins).
fn offered_model<'a>(
    offered: &'a [wire::OfferedModel],
    model: &str,
) -> Option<&'a wire::OfferedModel> {
    offered
        .iter()
        .find(|entry| entry.value == model)
        .or_else(|| offered.iter().find(|entry| entry.resolved_model == model))
}

/// The running model by the name a person reads: the interpreter's name
/// for it, else the catalogue's, else its id. None while it is unknown.
fn model_name(agent: &ui_state::AgentState) -> Option<String> {
    if let Some(name) = agent.model_name.clone().filter(|name| !name.is_empty()) {
        return Some(name);
    }
    let model = agent.model.as_deref().filter(|model| !model.is_empty())?;
    Some(
        offered_model(&agent.models, model)
            .map(|entry| entry.display_name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| model.to_owned()),
    )
}

pub fn settings(state: &SessionState) -> SettingsView {
    let agent = state.agent_state();
    let models = model_choices(&agent.models, agent.model.as_deref(), || {
        model_name(agent).unwrap_or_default()
    });
    let current_model = models.iter().find(|model| model.current);
    let efforts = effort_choices(current_model, effort_in_force(agent).as_deref());
    // Settings that match no named permission (Codex's own approval
    // policy, said with no permission) are reported with no value.
    let reported = if agent.permission.is_none() && agent.approval_policy.is_some() {
        Some("")
    } else {
        agent.permission.as_deref()
    };
    let permissions = permission_choices(
        agent.permissions.iter(),
        reported,
        current_model.map(|model| model.value.as_str()),
    );
    let modes = mode_choices(agent.modes.iter(), agent.mode.as_deref());
    let own = clients_commands(&models, current_model);
    let commands = own
        .iter()
        .map(|command| command.view())
        .chain(
            agent
                .commands
                .iter()
                // The client's own command of a name wins over the agent's.
                .filter(|command| !own.iter().any(|own| own.name() == command.name))
                .map(|command| CommandView {
                    name: command.name.clone(),
                    description: command.description.clone(),
                    argument_hint: command.argument_hint.clone(),
                    source: command.source.clone(),
                    sigil: "/".to_owned(),
                    anywhere: false,
                }),
        )
        .chain(agent.skills.iter().map(|skill| CommandView {
            name: skill.name.clone(),
            description: skill.description.clone(),
            argument_hint: String::new(),
            source: skill.source.clone(),
            sigil: "$".to_owned(),
            anywhere: true,
        }))
        .collect();
    // A provider subagent runs on its parent's settings and takes no
    // input that would change them, nor a typed command. Otherwise the
    // agent's capabilities say how each setting changes, and a pick is
    // offered only where its list has something to pick.
    let changeable = if state.native() {
        Changeability::default()
    } else {
        let capabilities = state.capabilities();
        let listed = picks(&models, &efforts, &permissions, &modes);
        Changeability {
            model: changeable(capabilities.model.as_ref(), listed.model),
            effort: changeable(capabilities.effort.as_ref(), listed.effort),
            permission: changeable(capabilities.permission.as_ref(), listed.permission),
            mode: changeable(capabilities.mode.as_ref(), listed.mode),
        }
    };
    SettingsView {
        models,
        efforts,
        permissions,
        modes,
        changeable,
        // Nothing types into a provider subagent's chat.
        commands: if state.native() { Vec::new() } else { commands },
    }
}

/// What a running agent's controls come to, beside its composer.
pub fn controls(state: &SessionState) -> ControlsSummary {
    let agent = state.agent_state();
    let view = settings(state);
    ControlsSummary {
        model: model_name(agent),
        effort: effort_in_force(agent),
        permission: view
            .permissions
            .into_iter()
            .find(|permission| permission.current && !permission.normal)
            .filter(|_| !agent.permissions.is_empty()),
        mode: view
            .modes
            .into_iter()
            .find(|mode| mode.current && !mode.normal)
            .filter(|mode| !agent.modes.is_empty() || mode.value == wire::permissions::PLAN),
    }
}

/// A new agent's settings before it exists, from what its host's catalogue
/// offers and what is chosen so far: only what can be set when it starts
/// (a permission the chosen model does not take is not listed), with each
/// chosen value marked, and one the catalogue does not list kept as a
/// choice. What is not chosen is marked at what the agent will start with,
/// when the host has said; a remembered effort or permission the model does
/// not take is not what it starts with. The mode in force is marked when
/// none is chosen: the normal one.
pub fn new_agent_settings(catalogue: &wire::Catalogue, chosen: &NewAgentChoices) -> SettingsView {
    let starting = catalogue.new_agent.clone().unwrap_or_default();
    let models = model_choices(
        &catalogue.models,
        chosen.model.as_deref().or(starting.model.as_deref()),
        String::new,
    );
    let model = models.iter().find(|model| model.current);
    let efforts = effort_choices(
        model,
        chosen
            .effort
            .as_deref()
            .or(starting_effort(&starting, model)),
    );
    let model_value = model.map(|model| model.value.as_str());
    let offered = |permission: &wire::OfferedPermission| {
        permission.settable && takes(&permission.models, model_value)
    };
    let starting_permission = starting.permission.as_deref().filter(|value| {
        catalogue
            .permissions
            .iter()
            .any(|permission| permission.value == *value && offered(permission))
    });
    let mut permissions = permission_choices(
        catalogue
            .permissions
            .iter()
            .filter(|permission| offered(permission)),
        chosen.permission.as_deref().or(starting_permission),
        model_value,
    );
    // One the catalogue has but this model does not take keeps its name.
    if let Some(unlisted) = permissions.last_mut().filter(|last| last.unlisted)
        && let Some(offered) = catalogue
            .permissions
            .iter()
            .find(|offered| offered.value == unlisted.value)
    {
        unlisted.display_name = name_or_value(&offered.display_name, &offered.value);
    }
    let settable_modes = || catalogue.modes.iter().filter(|mode| mode.settable);
    let mode = chosen.mode.as_deref().or_else(|| {
        settable_modes()
            .find(|mode| mode.normal)
            .map(|mode| mode.value.as_str())
    });
    let modes = mode_choices(settable_modes(), mode);
    let changeable = picks(&models, &efforts, &permissions, &modes);
    SettingsView {
        models,
        efforts,
        permissions,
        modes,
        changeable,
        commands: Vec::new(),
    }
}

/// The effort a new agent on `model` starts with when none is chosen: the
/// host's, when the model takes it, else the model's own.
fn starting_effort<'a>(
    starting: &'a wire::AgentSettings,
    model: Option<&'a ModelChoice>,
) -> Option<&'a str> {
    let Some(model) = model else {
        return starting.effort.as_deref();
    };
    starting
        .effort
        .as_deref()
        .filter(|effort| model.efforts.is_empty() || model.efforts.iter().any(|e| e == effort))
        .or(model.default_effort.as_deref())
}

/// `chosen` with `pick` applied; None in `chosen` always means the person
/// has not picked it, and a pick of what is already in force changes
/// nothing. Another model leaves its effort unpicked, so it starts at what
/// that model would, and a permission it does not take gives way to the
/// normal one (else the host's default). A model the catalogue does not
/// list says nothing of its efforts, so the effort stays. Picking the
/// normal mode leaves the mode unchosen.
pub fn new_agent_pick(
    catalogue: &wire::Catalogue,
    chosen: &NewAgentChoices,
    pick: &NewAgentPick,
) -> NewAgentChoices {
    let mut next = chosen.clone();
    let view = new_agent_settings(catalogue, chosen);
    match pick {
        NewAgentPick::Model(Some(value))
            if chosen.model.is_none()
                && view
                    .models
                    .iter()
                    .any(|model| model.current && model.value == *value) =>
        {
            return next;
        }
        NewAgentPick::Effort(Some(value))
            if chosen.effort.is_none()
                && view
                    .efforts
                    .iter()
                    .any(|effort| effort.current && effort.value == *value) =>
        {
            return next;
        }
        _ => {}
    }
    match pick {
        NewAgentPick::Model(model) => {
            if *model == chosen.model {
                return next;
            }
            next.model = model.clone();
            let entry = model
                .as_deref()
                .and_then(|model| offered_model(&catalogue.models, model));
            match (model, entry) {
                (_, Some(_)) | (None, None) => next.effort = None,
                (Some(_), None) => {}
            }
            let model_value = entry.map(|entry| entry.value.as_str()).or(model.as_deref());
            let offered = |permission: &wire::OfferedPermission| {
                permission.settable && takes(&permission.models, model_value)
            };
            let dropped = chosen.permission.as_deref().is_some_and(|value| {
                catalogue
                    .permissions
                    .iter()
                    .any(|permission| permission.value == value && !offered(permission))
            });
            if dropped {
                next.permission = catalogue
                    .permissions
                    .iter()
                    .find(|permission| permission.normal && offered(permission))
                    .map(|permission| permission.value.clone());
            }
        }
        NewAgentPick::Effort(effort) => next.effort = effort.clone(),
        NewAgentPick::Permission(permission) => next.permission = permission.clone(),
        NewAgentPick::Mode(mode) => {
            let normal = mode.as_deref().is_some_and(|mode| {
                catalogue
                    .modes
                    .iter()
                    .any(|offered| offered.value == mode && offered.normal)
            });
            next.mode = if normal { None } else { mode.clone() };
        }
    }
    next
}

/// How a setting changes, as the agent's capabilities say: a pick where
/// they say pick and the list offers one (`listed`), the agent's own step
/// or typed command, else not at all.
fn changeable(change: Option<&wire::SettingChange>, listed: Changeable) -> Changeable {
    let Some(change) = change else {
        return Changeable::NotOffered;
    };
    match change.control() {
        wire::SettingControl::Pick => listed,
        wire::SettingControl::Step => Changeable::Cycle,
        wire::SettingControl::Command if !change.command.is_empty() => {
            Changeable::ByTyping(change.command.clone())
        }
        wire::SettingControl::Command | wire::SettingControl::Unspecified => Changeable::NotOffered,
    }
}

/// Which settings a pick changes, from the lists: a model whenever the
/// catalogue offers any, an effort when the current model takes some, a
/// permission when one is settable, and a mode when there are two to
/// choose between.
fn picks(
    models: &[ModelChoice],
    efforts: &[EffortChoice],
    permissions: &[PermissionChoice],
    modes: &[ModeChoice],
) -> Changeability {
    let pick = |offered: bool| {
        if offered {
            Changeable::Pick
        } else {
            Changeable::NotOffered
        }
    };
    Changeability {
        model: pick(models.iter().any(|model| !model.unlisted)),
        effort: pick(efforts.iter().any(|effort| !effort.unlisted)),
        permission: pick(permissions.iter().any(|permission| permission.settable)),
        mode: pick(modes.iter().filter(|mode| mode.settable).count() >= 2),
    }
}

/// The input a pick sends, in the kind's arm; None where the view offers
/// no such pick. The id is the sender's to fill.
pub fn setting_input(kind: Kind, change: &SettingChange) -> Option<wire::Input> {
    use wire::{
        AcpInput, ClaudePtyInput, ClaudeSdkInput, CodexInput, CyclePermissionMode, KindInput,
        SetEffort, SetMode, SetModel, SetPermission, acp_input, claude_pty_input, claude_sdk_input,
        codex_input,
    };
    let model = |model: &String| SetModel {
        model: Some(model.clone()),
    };
    let of = match (kind, change) {
        (Kind::ClaudePty, SettingChange::CyclePermission) => KindInput::ClaudePty(ClaudePtyInput {
            of: Some(claude_pty_input::Of::CyclePermissionMode(
                CyclePermissionMode {},
            )),
        }),
        (Kind::ClaudeSdk, SettingChange::Model(name)) => KindInput::ClaudeSdk(ClaudeSdkInput {
            of: Some(claude_sdk_input::Of::Model(model(name))),
        }),
        (Kind::ClaudeSdk, SettingChange::Effort(effort)) => KindInput::ClaudeSdk(ClaudeSdkInput {
            of: Some(claude_sdk_input::Of::Effort(SetEffort {
                effort: Some(effort.clone()),
            })),
        }),
        (Kind::ClaudeSdk, SettingChange::Permission(value)) if !value.is_empty() => {
            KindInput::ClaudeSdk(ClaudeSdkInput {
                of: Some(claude_sdk_input::Of::Permission(SetPermission {
                    value: value.clone(),
                })),
            })
        }
        (Kind::ClaudeSdk, SettingChange::Mode(value)) if !value.is_empty() => {
            KindInput::ClaudeSdk(ClaudeSdkInput {
                of: Some(claude_sdk_input::Of::Mode(SetMode {
                    value: value.clone(),
                })),
            })
        }
        (Kind::Codex, SettingChange::Model(name)) => KindInput::Codex(CodexInput {
            of: Some(codex_input::Of::Model(model(name))),
        }),
        (Kind::Codex, SettingChange::Effort(effort)) => KindInput::Codex(CodexInput {
            of: Some(codex_input::Of::Effort(SetEffort {
                effort: Some(effort.clone()),
            })),
        }),
        // Settings that match no named permission have no value to send.
        (Kind::Codex, SettingChange::Permission(value)) if !value.is_empty() => {
            KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::Permission(SetPermission {
                    value: value.clone(),
                })),
            })
        }
        (Kind::Codex, SettingChange::Mode(value)) if !value.is_empty() => {
            KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::Mode(SetMode {
                    value: value.clone(),
                })),
            })
        }
        (Kind::Acp, SettingChange::Model(name)) => KindInput::Acp(AcpInput {
            of: Some(acp_input::Of::Model(model(name))),
        }),
        (Kind::Acp, SettingChange::Effort(effort)) => KindInput::Acp(AcpInput {
            of: Some(acp_input::Of::Effort(SetEffort {
                effort: Some(effort.clone()),
            })),
        }),
        (Kind::Acp, SettingChange::Permission(value)) if !value.is_empty() => {
            KindInput::Acp(AcpInput {
                of: Some(acp_input::Of::Permission(SetPermission {
                    value: value.clone(),
                })),
            })
        }
        (Kind::Acp, SettingChange::Mode(value)) if !value.is_empty() => KindInput::Acp(AcpInput {
            of: Some(acp_input::Of::Mode(SetMode {
                value: value.clone(),
            })),
        }),
        _ => return None,
    };
    Some(wire::Input::new(Vec::new(), of))
}

/// What one step of a client's single cycle control (the terminal's
/// Shift+Tab) changes on a running agent: [`cycle_step`], told by the
/// agent's capabilities whether its permission and plan are one setting,
/// and by its provider where plan falls among the permissions.
pub fn next_setting(state: &SessionState) -> Option<SettingChange> {
    cycle_step(&settings(state), plan_after(state))
}

/// Where plan falls in a running agent's single cycle: after the
/// permission its provider's own cycle puts it after, at the end where
/// amux does not know; None where plan is a setting of its own.
fn plan_after(state: &SessionState) -> Option<&'static str> {
    state.capabilities().permission_ends_plan.then(|| {
        wire::permissions::planning(&state.agent().provider).map_or("", |planning| planning.after)
    })
}

/// What one step of a single cycle control changes, for a client that
/// steps the agent's settings with one key rather than showing a plan
/// toggle beside the permissions. Where the agent holds plan and its
/// permission in one setting (Claude's and Antigravity's), `plan_after`
/// names the permission plan follows in the provider's own cycle (empty:
/// at the end), and one cycle runs through the permissions that still ask
/// before acting with plan among them, as Claude's own Shift+Tab does:
/// stepping onto plan sets the mode, and stepping off it onto a permission
/// leaves plan. Otherwise the next mode where the agent offers modes; else
/// its own next permission where it only cycles; else the next settable
/// permission that still asks before acting. None where nothing can change
/// from here.
pub fn cycle_step(view: &SettingsView, plan_after: Option<&str>) -> Option<SettingChange> {
    if view.changeable.permission == Changeable::Cycle {
        return Some(SettingChange::CyclePermission);
    }
    let modes: Vec<(&str, bool, bool)> = view
        .modes
        .iter()
        .filter(|mode| mode.settable)
        .map(|mode| (mode.value.as_str(), mode.current, mode.normal))
        .collect();
    let picks_mode = view.changeable.mode == Changeable::Pick;
    let plan = view
        .modes
        .iter()
        .find(|mode| mode.settable && mode.value == wire::permissions::PLAN);
    let planning = plan.is_some_and(|plan| plan.current);
    let permissions = || -> Vec<(&str, bool, bool)> {
        view.permissions
            .iter()
            .filter(|permission| {
                permission.settable && (!permission.never_asks || permission.current)
            })
            .map(|permission| {
                (
                    permission.value.as_str(),
                    permission.current && !planning,
                    permission.normal,
                )
            })
            .collect()
    };
    if let Some(after) = plan_after
        && picks_mode
        && view.changeable.permission == Changeable::Pick
        && let Some(plan) = plan
    {
        let mut steps = permissions();
        let at = steps
            .iter()
            .position(|(value, ..)| *value == after)
            .map_or(steps.len(), |at| at + 1);
        steps.insert(at, (plan.value.as_str(), planning, false));
        let next = next_of(&steps)?;
        return Some(match next == plan.value {
            true => SettingChange::Mode(next),
            false => SettingChange::Permission(next),
        });
    }
    if picks_mode && let Some(value) = next_of(&modes) {
        return Some(SettingChange::Mode(value));
    }
    match view.changeable.permission {
        Changeable::Pick => next_of(&permissions()).map(SettingChange::Permission),
        _ => None,
    }
}

/// The value after the current one, (value, current, normal) in order,
/// counting from the normal one when none is current; None with fewer than
/// two.
fn next_of(offered: &[(&str, bool, bool)]) -> Option<String> {
    if offered.len() < 2 {
        return None;
    }
    let at = offered
        .iter()
        .position(|(_, current, _)| *current)
        .or_else(|| offered.iter().position(|(_, _, normal)| *normal));
    let next = at.map_or(0, |at| (at + 1) % offered.len());
    Some(offered[next].0.to_owned())
}

/// Whether a permission that names `models` (none: every model) is taken
/// while `model` runs.
fn takes(models: &[String], model: Option<&str>) -> bool {
    models.is_empty() || model.is_some_and(|model| models.iter().any(|named| named == model))
}

/// The catalogue's models with `current` marked by value, else by the id
/// an alias resolves to; a current model the catalogue lacks is added after
/// them, named by `unlisted_name` when it has a name, else by its value.
fn model_choices(
    offered: &[wire::OfferedModel],
    current: Option<&str>,
    unlisted_name: impl FnOnce() -> String,
) -> Vec<ModelChoice> {
    let at = current.and_then(|current| {
        offered
            .iter()
            .position(|model| model.value == current)
            .or_else(|| {
                offered
                    .iter()
                    .position(|model| model.resolved_model == current)
            })
    });
    let mut models: Vec<ModelChoice> = offered
        .iter()
        .enumerate()
        .map(|(index, model)| ModelChoice {
            value: model.value.clone(),
            display_name: name_or_value(&model.display_name, &model.value),
            description: model.description.clone(),
            efforts: model.efforts.clone(),
            default_effort: model.default_effort.clone(),
            current: at == Some(index),
            unlisted: false,
        })
        .collect();
    if let Some(value) = current
        && at.is_none()
    {
        models.push(ModelChoice {
            value: value.to_owned(),
            display_name: name_or_value(&unlisted_name(), value),
            description: String::new(),
            efforts: Vec::new(),
            default_effort: None,
            current: true,
            unlisted: true,
        });
    }
    models
}

/// `model`'s efforts with `current` marked, one it does not take added
/// after them.
fn effort_choices(model: Option<&ModelChoice>, current: Option<&str>) -> Vec<EffortChoice> {
    let (offered, default) = model
        .map(|model| (model.efforts.as_slice(), model.default_effort.as_deref()))
        .unwrap_or_default();
    let mut efforts: Vec<EffortChoice> = offered
        .iter()
        .map(|effort| EffortChoice {
            value: effort.clone(),
            current: current == Some(effort.as_str()),
            default: default == Some(effort.as_str()),
            unlisted: false,
        })
        .collect();
    if let Some(value) = current
        && !efforts.iter().any(|effort| effort.current)
    {
        efforts.push(EffortChoice {
            value: value.to_owned(),
            current: true,
            default: false,
            unlisted: true,
        });
    }
    efforts
}

/// The `offered` permissions with `current` marked, one they lack added
/// after them; an empty current value is Codex's custom settings. A
/// permission that names its models is settable only while `model` is one
/// of them.
fn permission_choices<'a>(
    offered: impl Iterator<Item = &'a wire::OfferedPermission>,
    current: Option<&str>,
    model: Option<&str>,
) -> Vec<PermissionChoice> {
    let mut permissions: Vec<PermissionChoice> = offered
        .map(|offered| PermissionChoice {
            value: offered.value.clone(),
            display_name: name_or_value(&offered.display_name, &offered.value),
            custom: false,
            current: current == Some(offered.value.as_str()),
            unlisted: false,
            normal: offered.normal,
            never_asks: offered.never_asks,
            settable: offered.settable && takes(&offered.models, model),
        })
        .collect();
    if let Some(value) = current
        && !permissions.iter().any(|permission| permission.current)
    {
        permissions.push(PermissionChoice {
            value: value.to_owned(),
            display_name: value.to_owned(),
            custom: value.is_empty(),
            current: true,
            unlisted: true,
            normal: false,
            never_asks: false,
            settable: false,
        });
    }
    permissions
}

/// The `offered` modes with `current` marked, one they lack added after
/// them.
fn mode_choices<'a>(
    offered: impl Iterator<Item = &'a wire::OfferedMode>,
    current: Option<&str>,
) -> Vec<ModeChoice> {
    let mut modes: Vec<ModeChoice> = offered
        .map(|offered| ModeChoice {
            value: offered.value.clone(),
            display_name: name_or_value(&offered.display_name, &offered.value),
            current: current == Some(offered.value.as_str()),
            unlisted: false,
            normal: offered.normal,
            settable: offered.settable,
        })
        .collect();
    if let Some(value) = current
        && !modes.iter().any(|mode| mode.current)
    {
        modes.push(ModeChoice {
            value: value.to_owned(),
            display_name: value.to_owned(),
            current: true,
            unlisted: true,
            normal: false,
            settable: false,
        });
    }
    modes
}

fn name_or_value(name: &str, value: &str) -> String {
    if name.is_empty() { value } else { name }.to_owned()
}
