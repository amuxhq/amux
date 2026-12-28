//! What an agent may ask for when it starts a subagent, and how the
//! subagent's host fits what it asked onto what its provider offers.
//!
//! Three things a start can choose are kept apart because they differ in
//! kind. Authority (the permission) is capped: a subagent may do no more
//! without a person than its parent may. The parent names one of the child
//! provider's own permissions, or none, which is the same as its own. The
//! mind (model and effort) is cost and capability, not authority, so a
//! parent picks it freely from what the subagent's host offers, and it is
//! never kept as the person's pick for later agents. Isolation (a new
//! workspace) widens nothing. Arguments for the provider itself and a mode
//! stay the person's.
//!
//! The subagent's host settles all of it, against what the parent's own
//! host states of the parent on the call (the provider it runs and its
//! permission, read from the parent's own row as the call leaves, never
//! from a copy here that may lag), and its own provider's catalogue. It
//! compares permissions across providers with an ordering of its own
//! ([`Reach`]), which nothing outside this module sees.
//!
//! A subagent in a sandbox of its own is held to nothing of its parent's:
//! what it may do without a person it does to a machine made for it. The
//! parent's own host settles what was asked for that one ([`in_sandbox`]),
//! before there is a machine to refuse anything.

use wire::permissions::Offered;
use wire::{AgentSettings, Catalogue, CreateAgentRequest};

use crate::create::Starts;
use crate::runtime::RegistryError;

/// A refusal in words the calling model can act on.
fn refused(words: impl Into<String>) -> RegistryError {
    RegistryError::Delegation(words.into())
}

fn not_yours(words: impl Into<String>) -> RegistryError {
    RegistryError::NotYours(words.into())
}

/// How much a permission lets an agent do without a person, narrowest
/// first, by how each provider's permission behaves rather than what it is
/// called. It holds a subagent to its parent across providers and picks a
/// subagent's permission where the parent's own is another provider's.
/// Nobody asks in it or is shown it: a parent names its child provider's
/// own permission, and refusals name those. Since it is only compared, it
/// has a step for each behaviour that differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Reach {
    /// Asks a person before each edit and command, or, as Codex's
    /// read-only, before anything beyond reading.
    Asks,
    /// Edits in its workspace without asking; asks before commands.
    Edits,
    /// Edits and runs commands without asking inside a sandbox around its
    /// workspace; asks a person to go beyond it.
    Sandboxed,
    /// Works unattended: something other than a person approves or blocks
    /// what is risky.
    Unattended,
    /// Does anything without asking.
    Unrestricted,
}

/// Where `permission`, one of `provider`'s own (an ACP agent's mode that is
/// a permission), reaches; None for one with no place, and for every
/// permission of a provider this does not know. Codex's read-only asks to
/// do anything but read, as Claude's default asks before each edit and
/// command. Codex's default runs commands inside its sandbox without
/// asking, which Claude's acceptEdits asks before, so it sits above it.
/// Plan is no permission: an agent that plans is held by the permission
/// it goes back to.
fn reach(provider: &str, permission: &str) -> Option<Reach> {
    Some(match (provider, permission) {
        ("claude", "default") | ("codex", "read-only") | ("antigravity", "default") => Reach::Asks,
        ("claude", "acceptEdits") | ("antigravity", "accept-edits") => Reach::Edits,
        ("codex", "default") => Reach::Sandboxed,
        ("claude", "auto") | ("codex", "auto") | ("antigravity", "auto") => Reach::Unattended,
        ("claude", "bypassPermissions")
        | ("codex", "full-access")
        | ("antigravity" | "grok" | "opencode", "yolo") => Reach::Unrestricted,
        _ => return None,
    })
}

/// The parent of a subagent, as its own host stated it on the call: the
/// provider it runs and its permission by that provider's value, None
/// while not known.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parent<'a> {
    pub(crate) provider: &'a str,
    pub(crate) permission: Option<&'a str>,
}

/// What a subagent's provider offers to start it on here.
#[derive(Clone, Copy)]
struct Offers<'a> {
    /// What it offers on the subagent's model.
    offered: &'a [Offered],
    /// What it offers on any model, with the models each is limited to.
    any_model: &'a [Offered],
    /// The subagent's model, where this host names it.
    model: Option<&'a str>,
    /// Whether these came from a catalogue.
    listed: bool,
}

/// The permission a subagent of `child` starts on: the one `asked`, or,
/// left out, the same as its parent's. That is the parent's own for a child
/// of the parent's provider, else the widest `child` offers that reaches no
/// further. A wider one than the parent's is refused, naming the parent's
/// and the widest the child may have.
///
/// Where a child of the parent's provider cannot have the parent's own (its
/// model does not take it, or this host does not offer it), a start that
/// names none is refused rather than given a narrower one, which would
/// leave the child asking a person for what its parent does unasked; the
/// parent picks a model that takes it, or names a narrower one itself.
///
/// Without a catalogue (`Offers::listed` false), any permission amux knows
/// `child` has may be asked for, or copied from a parent of the same
/// provider. A parent whose own permission has no place (Grok, an ACP
/// agent a person added) or was not stated cannot be compared with
/// another provider's, so it starts only a child of its own provider, on
/// exactly its own permission. A provider none of whose permissions has a
/// place (OpenCode, Grok, an ACP agent a person added) cannot be held
/// below anything, so only a parent that may do anything starts one, on
/// its own default (None).
///
/// A parent that plans is held by the permission it goes back to, which
/// is the one its host states.
///
/// With no `parent` to hold it to, any its provider offers may be asked for,
/// and none asked for is left to the host it runs on.
fn permission(
    child: &str,
    asked: Option<&str>,
    parent: Option<Parent<'_>>,
    offers: Offers<'_>,
    host: &str,
) -> Result<Option<String>, RegistryError> {
    let Offers {
        offered,
        any_model,
        model,
        listed,
    } = offers;
    let placed = |value: &str| reach(child, value);
    let takes = |value: &str| {
        offered.iter().any(|offered| offered.value == value)
            || (!listed
                && wire::permissions::known_of(child)
                    .iter()
                    .any(|known| known.value == value))
    };
    // The widest offered that reaches no further than `most`: the
    // provider's ordinary one where several reach as far, else the first.
    let widest = |most: Reach| -> Option<String> {
        let best = offered
            .iter()
            .filter_map(|offered| placed(&offered.value))
            .filter(|reach| *reach <= most)
            .max()?;
        let at: Vec<&Offered> = offered
            .iter()
            .filter(|offered| placed(&offered.value) == Some(best))
            .collect();
        at.iter()
            .find(|offered| offered.normal)
            .or(at.first())
            .map(|offered| offered.value.clone())
    };
    let values = |most: Reach| -> Vec<&str> {
        offered
            .iter()
            .filter(|offered| placed(&offered.value).is_some_and(|reach| reach <= most))
            .map(|offered| offered.value.as_str())
            .collect()
    };
    let every: Vec<&str> = offered
        .iter()
        .map(|offered| offered.value.as_str())
        .collect();
    let none_placed = offered
        .iter()
        .all(|offered| placed(&offered.value).is_none());
    if let Some(asked) = asked
        && !takes(asked)
    {
        return Err(refused(match every.as_slice() {
            [] => format!("{child} on {host} offers no permission to choose; leave permission out"),
            _ => format!(
                "{child} on {host} offers no permission {asked:?}; it offers {}",
                list(&every)
            ),
        }));
    }
    let Some(parent) = parent else {
        return Ok(asked.map(str::to_owned));
    };
    let theirs = parent
        .permission
        .and_then(|mine| reach(parent.provider, mine).map(|most| (mine, most)));
    let Some((mine, most)) = theirs else {
        return uncompared(child, asked, parent, takes, host);
    };
    let narrower = || match widest(most) {
        Some(widest) => format!("the widest {child} permission you can give is {widest}"),
        None => format!("{child} on {host} offers none that narrow"),
    };
    match asked {
        Some(asked) => match placed(asked) {
            Some(reach) if reach <= most => Ok(Some(asked.to_owned())),
            Some(_) => Err(not_yours(format!(
                "permission {asked} is wider than yours, {mine}: an agent you start gets at \
                 most your own; {}",
                narrower()
            ))),
            None if most == Reach::Unrestricted => Ok(Some(asked.to_owned())),
            None => Err(not_yours(format!(
                "{asked} is a {child} permission amux cannot compare with yours, {mine}, so only \
                 an agent that may do anything gives it; {}",
                narrower()
            ))),
        },
        // The same provider's own permission is the same as the parent's,
        // with nothing to translate.
        None if child == parent.provider => match takes(mine) {
            true => Ok(Some(mine.to_owned())),
            false => Err(refused(not_the_same(
                child,
                mine,
                any_model,
                model,
                &values(most),
                host,
            ))),
        },
        None if none_placed => match most {
            Reach::Unrestricted => Ok(None),
            _ => Err(not_yours(format!(
                "{child} on {host} has no permission amux can compare with yours, {mine}, so \
                 nothing could hold it to yours: only an agent that may do anything starts it"
            ))),
        },
        None => widest(most).map(Some).ok_or_else(|| {
            refused(format!(
                "{child} on {host} offers no permission that does no more than yours, {mine}; \
                 it offers {}",
                list(&every)
            ))
        }),
    }
}

/// The permission a subagent of `child` starts on where its parent's own
/// cannot be compared with any other: exactly the parent's, for a child of
/// the parent's provider, and nothing for another provider's, since no
/// permission of that provider could be held to the parent's. Each
/// refusal says what the parent can start instead.
fn uncompared(
    child: &str,
    asked: Option<&str>,
    parent: Parent<'_>,
    takes: impl Fn(&str) -> bool,
    host: &str,
) -> Result<Option<String>, RegistryError> {
    let theirs = wire::agents::name_or_id(parent.provider);
    let yours = match parent.permission {
        Some(mine) => format!("your own permission, {mine}, is not one amux can compare"),
        None => format!("amux knows no permission of yours, as {theirs} runs you, to compare"),
    };
    if child != parent.provider {
        return Err(not_yours(format!(
            "{yours} with a {child} permission, so nothing could hold a {child} agent to \
             yours: start a {} agent instead, which gets your own permission",
            parent.provider
        )));
    }
    match (asked, parent.permission) {
        (Some(asked), Some(mine)) if asked == mine => Ok(Some(mine.to_owned())),
        (Some(asked), _) => Err(not_yours(format!(
            "{yours}, so a {child} agent you start gets exactly your own; {asked} is refused: leave \
             permission out"
        ))),
        (None, Some(mine)) if takes(mine) => Ok(Some(mine.to_owned())),
        (None, Some(mine)) => Err(refused(format!(
            "{yours}, so a {child} agent you start gets exactly your own, and {child} on {host} does \
             not offer {mine}"
        ))),
        (None, None) => Ok(None),
    }
}

/// Why a subagent of the parent's own provider cannot start on `mine`, the
/// parent's permission, when none is named: the models that take it where
/// only some do, else that this host does not offer it; and the narrower
/// ones, `narrower`, the parent may name instead.
fn not_the_same(
    child: &str,
    mine: &str,
    any_model: &[Offered],
    model: Option<&str>,
    narrower: &[&str],
    host: &str,
) -> String {
    let only_on = any_model
        .iter()
        .find(|offered| offered.value == mine)
        .map(|offered| &offered.models)
        .filter(|models| !models.is_empty());
    let why = match (only_on, model) {
        (Some(models), Some(model)) => {
            let models: Vec<&str> = models.iter().map(String::as_str).collect();
            format!(
                "your own permission, {mine}, cannot be given to a {child} agent on {model}: \
                 {child} on {host} offers {mine} only on {}; name one of those models",
                list(&models)
            )
        }
        _ => format!(
            "your own permission, {mine}, cannot be given to a {child} agent: {child} on \
             {host} does not offer it"
        ),
    };
    match narrower {
        [] => format!("{why}; it offers no narrower permission"),
        _ if only_on.is_some() && model.is_some() => format!(
            "{why}, or ask for a narrower permission by name: {}",
            list(narrower)
        ),
        _ => format!(
            "{why}; ask for a narrower permission by name: {}",
            list(narrower)
        ),
    }
}

/// Refuses what only the person chooses: the provider's own arguments, a
/// mode, and keeping the model, effort or permission as the host's pick for
/// later agents.
pub(crate) fn only_picks(request: &CreateAgentRequest) -> Result<(), RegistryError> {
    if request.remember_model || request.remember_effort || request.remember_permission {
        return Err(not_yours(
            "an agent's picks for one it starts are never kept as the person's",
        ));
    }
    if request.continue_from.is_some() {
        return Err(not_yours(
            "continuing a chat from outside amux is a person's act",
        ));
    }
    if !request.args.is_empty() || request.settings().mode.is_some() {
        return Err(not_yours(
            "an agent's provider arguments and mode are the person's to choose; its \
             permission is asked for by one of its provider's own values",
        ));
    }
    Ok(())
}

/// What a subagent's host made of what its parent asked: the settings it
/// starts on, as the start's answer reports them.
pub(crate) struct Fitted {
    pub(crate) settings: AgentSettings,
}

/// The model `catalogue` lists as `name`, or by the model an alias stands for.
fn model_named<'a>(catalogue: &'a Catalogue, name: &str) -> Option<&'a wire::OfferedModel> {
    let mut models = catalogue.models.iter();
    models.find(|offered| offered.value == name || offered.resolved_model == name)
}

/// Fits a subagent's model, effort and permission onto what its provider
/// offers on this host, `catalogue`, writing the permission it starts on
/// into `settings` ([`permission`]). A model or effort the catalogue does
/// not list is refused, listing what it does; one asked of a provider whose
/// catalogue this host has not read is refused too, since nothing can say
/// it exists. Left out, they are the ones this host starts a new agent on,
/// where its catalogue names them. A permission the catalogue offers only
/// on other models than the subagent's is not offered to it.
pub(crate) fn fit(
    provider: &str,
    settings: &mut AgentSettings,
    parent: Option<Parent<'_>>,
    catalogue: Option<&Catalogue>,
    host: &str,
) -> Result<Fitted, RegistryError> {
    let provider = provider.to_owned();
    let AgentSettings {
        model,
        effort,
        permission: asked,
        mode,
    } = settings;
    let listed = |what: &str| {
        refused(format!(
            "{host} has not listed what {provider} offers yet, so its {what} cannot be checked; \
             leave {what} out and it starts on its default"
        ))
    };
    let entry = match model.as_deref() {
        Some(asked) => {
            let catalogue = catalogue.ok_or_else(|| listed("model"))?;
            match model_named(catalogue, asked) {
                Some(found) => Some(found),
                None => {
                    let names: Vec<&str> = catalogue
                        .models
                        .iter()
                        .map(|offered| offered.value.as_str())
                        .collect();
                    return Err(refused(format!(
                        "{provider} on {host} offers no model {asked:?}; it offers {}",
                        list(&names)
                    )));
                }
            }
        }
        // Left out, the model is the one this host starts a new agent on,
        // as a person's client fills it in: named in the start, since the
        // provider's own default may be another.
        None => {
            let starting = catalogue.and_then(|catalogue| {
                let starting = catalogue.new_agent.as_ref()?.model.as_deref()?;
                model_named(catalogue, starting).map(|entry| (starting.to_owned(), entry))
            });
            starting.map(|(starting, entry)| {
                *model = Some(starting);
                entry
            })
        }
    };
    if let Some(asked) = effort.as_deref() {
        let catalogue = catalogue.ok_or_else(|| listed("effort"))?;
        let takes: Vec<&str> = match entry {
            Some(entry) => entry.efforts.iter().map(String::as_str).collect(),
            None => {
                let mut every: Vec<&str> = catalogue
                    .models
                    .iter()
                    .flat_map(|offered| offered.efforts.iter().map(String::as_str))
                    .collect();
                every.sort_unstable();
                every.dedup();
                every
            }
        };
        let whose = entry.map_or_else(|| provider.clone(), |entry| entry.value.clone());
        if takes.is_empty() {
            return Err(refused(format!(
                "{whose} on {host} takes no effort; leave effort out"
            )));
        }
        if !takes.contains(&asked) {
            return Err(refused(format!(
                "{whose} on {host} takes no effort {asked:?}; it takes {}",
                list(&takes)
            )));
        }
    }
    // A permission some models take only, as Claude's auto, is offered to
    // a subagent on one of them, or on a model this host cannot name.
    let offered: Vec<Offered> = wire::permissions::offered(&provider, catalogue)
        .into_iter()
        .filter(|offered| match entry {
            None => offered.takes(None),
            Some(entry) => {
                offered.takes(Some(&entry.value)) || offered.takes(Some(&entry.resolved_model))
            }
        })
        .collect();
    let any_model = wire::permissions::offered(&provider, catalogue);
    let offers = Offers {
        offered: &offered,
        any_model: &any_model,
        model: entry.map(|entry| entry.value.as_str()),
        listed: catalogue.is_some_and(|catalogue| !catalogue.permissions.is_empty()),
    };
    *asked = permission(&provider, asked.as_deref(), parent, offers, host)?;
    // No subagent starts planning, whatever its provider's own default:
    // only a person makes an agent wait for approval of its plan.
    *mode = catalogue
        .and_then(|catalogue| catalogue.modes.iter().find(|mode| mode.plans))
        .map(|plan| plan.not_planning.clone())
        .filter(|not_planning| !not_planning.is_empty());
    let defaults = catalogue.and_then(|catalogue| catalogue.new_agent.as_ref());
    // Left out, the effort is the new-agent one where the model takes it,
    // named for the same reason; else the provider's default for the model.
    if effort.is_none()
        && let Some(entry) = entry
        && let Some(starting) = defaults.and_then(|defaults| defaults.effort.as_ref())
        && entry.efforts.contains(starting)
    {
        *effort = Some(starting.clone());
    }
    let starting_effort = effort
        .clone()
        .or_else(|| entry.and_then(|entry| entry.default_effort.clone()));
    Ok(Fitted {
        settings: AgentSettings {
            model: model
                .clone()
                .or_else(|| defaults.and_then(|defaults| defaults.model.clone())),
            effort: starting_effort,
            permission: asked.clone(),
            mode: mode.clone(),
        },
    })
}

/// The model an ACP agent's session takes for `asked`, a model named at
/// its start, and the effort the name carries, if it carries one. An ACP
/// agent drops a model its session does not offer and runs on its own
/// default, saying nothing, so a name is matched onto what the host's copy
/// lists before the agent starts: the value itself; else, ignoring case,
/// a value or display name; else a value or display name with an effort
/// the model takes, as Antigravity's own `agy models` spells its models
/// (`gemini-3.8-flash-low`, "Gemini 3.8 Flash (Low)") where its sessions
/// take the model `gemini-3.8-flash` and the effort `low` apart. Err with
/// the values it takes where no model matches, or more than one does.
pub(crate) fn acp_model(
    catalogue: &Catalogue,
    asked: &str,
) -> Result<(String, Option<String>), Vec<String>> {
    let models = &catalogue.models;
    if let Some(exact) = models.iter().find(|offered| offered.value == asked) {
        return Ok((exact.value.clone(), None));
    }
    let same = |name: &str| !name.is_empty() && name.eq_ignore_ascii_case(asked);
    let mut found: Vec<(String, Option<String>)> = models
        .iter()
        .filter(|offered| same(&offered.value) || same(&offered.display_name))
        .map(|offered| (offered.value.clone(), None))
        .collect();
    if found.is_empty() {
        found = models
            .iter()
            .flat_map(|offered| {
                offered.efforts.iter().filter_map(move |effort| {
                    let spelled = [
                        format!("{}-{effort}", offered.value),
                        format!("{} ({effort})", offered.display_name),
                    ];
                    spelled
                        .iter()
                        .any(|spelled| same(spelled))
                        .then(|| (offered.value.clone(), Some(effort.clone())))
                })
            })
            .collect();
    }
    found.dedup();
    match <[_; 1]>::try_from(found) {
        Ok([one]) => Ok(one),
        Err(_) => Err(models.iter().map(|offered| offered.value.clone()).collect()),
    }
}

/// Names an ACP agent's model as its session takes it ([`acp_model`]),
/// for a person's start and an agent's alike, setting the effort the
/// name carries where none was asked. A model the host's copy does not
/// list is refused with what it lists; one named with an effort that
/// another asked effort contradicts is refused too. Where the copy
/// lists no models (an agent a person added, before a conversation),
/// the name passes through as given.
pub(crate) async fn name_acp_model(
    host: &impl Starts,
    kind: wire::Kind,
    request: &mut CreateAgentRequest,
) -> Result<(), RegistryError> {
    if kind != wire::Kind::Acp {
        return Ok(());
    }
    let agent = request.provider.clone();
    let acp = request.settings.get_or_insert_with(AgentSettings::default);
    let Some(asked) = acp.model.clone() else {
        return Ok(());
    };
    let catalogue = match host.offered(&agent) {
        Some(held) => Some(held),
        None => host.ask_offered(&agent).await,
    };
    let Some(catalogue) = catalogue.filter(|catalogue| !catalogue.models.is_empty()) else {
        return Ok(());
    };
    let here = host.name_of(host.id());
    let (model, effort) = acp_model(&catalogue, &asked).map_err(|offered| {
        let offered: Vec<&str> = offered.iter().map(String::as_str).collect();
        RegistryError::UnknownModel(format!(
            "{agent} on {here} offers no model {asked:?}; it offers {}",
            list(&offered)
        ))
    })?;
    if let Some(effort) = effort {
        match acp.effort.as_deref() {
            None => acp.effort = Some(effort),
            Some(asked_effort) if asked_effort == effort => {}
            Some(asked_effort) => {
                return Err(RegistryError::UnknownModel(format!(
                    "{asked:?} is {model} at effort {effort}, but effort {asked_effort} \
                     was asked; name the model {model} with the effort you want"
                )));
            }
        }
    }
    acp.model = Some(model);
    Ok(())
}

/// Words listed as a person would say them: `a, b or c`, or `nothing`.
fn list(words: &[&str]) -> String {
    match words {
        [] => "nothing".to_owned(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// Settles what an agent, `parent`, asked for its subagent on this
/// host: only the picks an agent may make; the model, effort and
/// permission fitted to what the provider offers here, the permission
/// held to `running`, the parent's own as its host stated it on the
/// call; and a fork only of the parent's own conversation, on this
/// host, by the same provider. Answers the settings the subagent starts
/// on and the conversation it forks.
pub(crate) async fn delegate(
    host: &impl Starts,
    request: &mut CreateAgentRequest,
    parent: crate::api::CallingAgent,
    running: Parent<'_>,
) -> Result<(Fitted, Option<wire::ForkFrom>), RegistryError> {
    only_picks(request)?;
    let here = host.name_of(host.id());
    let provider = request.provider.clone();
    let settings = request.settings.get_or_insert_with(AgentSettings::default);
    // What the provider offers here, asked of it now when this host
    // holds no copy: every start settles a permission against it.
    let catalogue = match host.offered(&provider) {
        Some(held) => Some(held),
        None => host.ask_offered(&provider).await,
    };
    let fitted = fit(
        &provider,
        settings,
        Some(running),
        catalogue.as_ref(),
        &here,
    )?;
    let fork = match request.fork {
        true => {
            if parent.host != host.id() {
                return Err(refused(
                    "fork copies your conversation, which lives on your own host: start \
                     the agent there, or leave fork out",
                ));
            }
            let parent_row = host
                .read(move |store| store.agent_by_id(parent.agent.as_bytes()))
                .await?
                .ok_or(RegistryError::NotFound(parent.agent))?;
            Some(fork_of(&parent_row, &provider)?)
        }
        false => None,
    };
    Ok((fitted, fork))
}

/// Settles what an agent on this host asked for one in a sandbox of its
/// own, by what the provider offers here: the sandbox runs the same program.
/// Where this host has not got it, or has an older one that does not list the
/// model, model and effort are the sandbox's to find out about, as they are for
/// a person who starts one with no computer.
pub(crate) async fn in_sandbox(
    host: &impl Starts,
    request: &mut CreateAgentRequest,
) -> Result<AgentSettings, RegistryError> {
    only_picks(request)?;
    if request.fork {
        return Err(refused(
            "fork copies your conversation, which stays on this computer: a subagent in a sandbox \
             starts with task alone, so leave fork out and say there all it needs",
        ));
    }
    let provider = request.provider.clone();
    let settings = request.settings.get_or_insert_default();
    let catalogue = match host.offered(&provider) {
        Some(held) => Some(held),
        None => host.ask_offered(&provider).await,
    };
    let here = host.name_of(host.id());
    let is_unknown = match (&catalogue, settings.model.as_deref()) {
        (Some(catalogue), Some(model)) => model_named(catalogue, model).is_none(),
        (Some(_), None) => false,
        (None, model) => model.is_some() || settings.effort.is_some(),
    };
    if is_unknown {
        return Ok(settings.clone());
    }
    fit(&provider, settings, None, catalogue.as_ref(), &here).map(|fitted| fitted.settings)
}

/// The conversation of `parent`, one of this host's agents, that a
/// fork by `provider` copies: the provider session its newest snapshot
/// names, and the folder it runs in. Refused for another provider's
/// conversation, by a provider that cannot fork, and before the parent
/// has a conversation.
fn fork_of(parent: &store::AgentRow, provider: &str) -> Result<wire::ForkFrom, RegistryError> {
    let theirs = parent.provider.as_str();
    if provider != theirs {
        return Err(refused(format!(
            "fork copies your conversation, which only {} can read: start a {theirs} \
             agent, or leave fork out",
            wire::agents::name_or_id(theirs),
        )));
    }
    let session = parent
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.conversation.clone())
        .filter(|session| !session.is_empty())
        .ok_or_else(|| {
            refused(
                "your conversation has not started yet, so there is nothing to fork; leave \
                 fork out",
            )
        })?;
    let forks = parent
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.capabilities.as_ref())
        .is_some_and(|capabilities| capabilities.forks);
    if !forks {
        return Err(refused(format!(
            "{} cannot start a conversation from a copy of another; leave fork out",
            wire::agents::name_or_id(provider)
        )));
    }
    Ok(wire::ForkFrom {
        session,
        outside: false,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use wire::OfferedModel;

    use super::*;

    /// An ACP agent's model named as Antigravity's own CLI prints it is the
    /// model and effort its session takes apart; a name in another case is
    /// the value it means; a value itself stands; anything else is refused
    /// with the values the session takes, never passed on to be dropped.
    #[test]
    fn an_acp_model_is_named_as_its_session_takes_it() {
        let model = |value: &str, name: &str, efforts: &[&str]| OfferedModel {
            value: value.into(),
            display_name: name.into(),
            efforts: efforts.iter().map(|effort| (*effort).to_owned()).collect(),
            ..Default::default()
        };
        let efforts = ["low", "medium", "high", "xhigh"];
        let catalogue = Catalogue {
            models: vec![
                model("gemini-3.8-flash", "Gemini 3.8 Flash", &efforts),
                model("gemini-4-neon", "Gemini 4 Neon", &efforts),
                model("gpt-oss-120b-medium", "GPT-OSS 120B (Medium)", &efforts),
            ],
            ..Default::default()
        };
        let named = |asked: &str| acp_model(&catalogue, asked);
        assert_eq!(named("gemini-4-neon"), Ok(("gemini-4-neon".into(), None)));
        assert_eq!(
            named("gemini-3.8-flash-low"),
            Ok(("gemini-3.8-flash".into(), Some("low".into())))
        );
        assert_eq!(
            named("Gemini 4 Neon (XHigh)"),
            Ok(("gemini-4-neon".into(), Some("xhigh".into())))
        );
        assert_eq!(named("GEMINI-4-NEON"), Ok(("gemini-4-neon".into(), None)));
        assert_eq!(
            named("Gemini 3.8 Flash"),
            Ok(("gemini-3.8-flash".into(), None))
        );
        // A value that looks like another's spelling is itself.
        assert_eq!(
            named("gpt-oss-120b-medium"),
            Ok(("gpt-oss-120b-medium".into(), None))
        );
        let refused = named("gemini-9-ultra").unwrap_err();
        assert_eq!(
            refused,
            ["gemini-3.8-flash", "gemini-4-neon", "gpt-oss-120b-medium"]
        );
        // An effort the model does not take is not its spelling.
        assert!(named("gemini-4-neon-max").is_err());
    }

    /// Settings naming a model and effort.
    fn mind(model: Option<&str>, effort: Option<&str>) -> AgentSettings {
        AgentSettings {
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
            ..AgentSettings::default()
        }
    }

    /// A parent running `provider` with `permission`.
    fn parent<'a>(provider: &'a str, permission: &'a str) -> Parent<'a> {
        Parent {
            provider,
            permission: Some(permission),
        }
    }

    /// Provider arguments, a mode, and keeping a pick are the person's; a
    /// permission by the provider's own value is the agent's to ask for.
    #[test]
    fn only_an_agents_own_picks_pass() {
        let codex =
            |settings: AgentSettings| CreateAgentRequest::of("codex").with_settings(settings);
        assert!(only_picks(&codex(mind(Some("m"), Some("low")))).is_ok());
        assert!(
            only_picks(&codex(AgentSettings {
                permission: Some("read-only".into()),
                ..Default::default()
            }))
            .is_ok()
        );
        assert!(
            only_picks(&codex(AgentSettings {
                mode: Some("plan".into()),
                ..Default::default()
            }))
            .is_err()
        );
        let mut remembered = codex(AgentSettings::default());
        remembered.remember_model = true;
        assert!(only_picks(&remembered).is_err());
        let claude = CreateAgentRequest {
            args: vec!["--dangerously-skip-permissions".into()],
            ..CreateAgentRequest::of("claude")
        };
        assert!(only_picks(&claude).is_err());
    }

    fn offering(values: &[&str]) -> wire::Catalogue {
        Catalogue {
            permissions: values
                .iter()
                .map(|value| wire::OfferedPermission {
                    value: (*value).into(),
                    normal: *value == "default",
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    /// Claude's permissions as Claude lists them, auto on the
    /// models that take it.
    fn claude_catalogue() -> Catalogue {
        let mut catalogue = offering(&["default", "acceptEdits", "auto", "bypassPermissions"]);
        catalogue.permissions[2].models = vec!["sonnet".into(), "claude-sonnet-5".into()];
        catalogue.models = ["sonnet", "haiku"]
            .into_iter()
            .map(|value| OfferedModel {
                value: value.into(),
                ..Default::default()
            })
            .collect();
        catalogue
    }

    fn codex_catalogue() -> Catalogue {
        Catalogue {
            models: vec![
                OfferedModel {
                    value: "gpt-6-luna".into(),
                    efforts: vec!["low".into(), "high".into()],
                    default_effort: Some("low".into()),
                    ..Default::default()
                },
                OfferedModel {
                    value: "gpt-6-sol".into(),
                    efforts: vec!["medium".into()],
                    ..Default::default()
                },
            ],
            permissions: wire::codex::PERMISSIONS
                .iter()
                .map(|named| wire::OfferedPermission {
                    value: named.value.into(),
                    normal: named.normal,
                    ..Default::default()
                })
                .collect(),
            new_agent: Some(mind(Some("gpt-6-sol"), Some("medium"))),
            ..Default::default()
        }
    }

    /// The permission a subagent of `child` on `model` starts on, asked
    /// `asked` by `parent`, with `catalogue` read.
    fn started(
        child: &str,
        model: Option<&str>,
        asked: Option<&str>,
        parent: Parent<'_>,
        catalogue: Option<&Catalogue>,
    ) -> Result<Option<String>, RegistryError> {
        let mut settings = AgentSettings {
            model: model.map(str::to_owned),
            permission: asked.map(str::to_owned),
            ..AgentSettings::default()
        };
        let fitted = fit(child, &mut settings, Some(parent), catalogue, "laptop")?;
        assert_eq!(fitted.settings.permission, settings.permission);
        Ok(settings.permission)
    }

    /// A subagent of its parent's own provider gets the parent's very
    /// permission, with nothing translated: Claude's auto stays auto and
    /// acceptEdits stays acceptEdits, with or without a catalogue to read.
    #[test]
    fn a_child_of_the_same_provider_gets_the_parents_own_permission() {
        let claude = claude_catalogue();
        for mine in ["auto", "acceptEdits", "default", "bypassPermissions"] {
            assert_eq!(
                started(
                    "claude",
                    Some("sonnet"),
                    None,
                    parent("claude", mine),
                    Some(&claude)
                )
                .unwrap()
                .as_deref(),
                Some(mine)
            );
            assert_eq!(
                started("claude", None, None, parent("claude", mine), None)
                    .unwrap()
                    .as_deref(),
                Some(mine),
                "with no catalogue"
            );
        }
        assert_eq!(
            started("codex", None, None, parent("codex", "default"), None)
                .unwrap()
                .as_deref(),
            Some("default")
        );
        // A model that does not take auto is not started in it, and not
        // in a narrower one either, which would ask a person for what the
        // parent does unasked: the start is refused, naming the models
        // that take it and the narrower ones to name instead.
        let refused = started(
            "claude",
            Some("haiku"),
            None,
            parent("claude", "auto"),
            Some(&claude),
        )
        .unwrap_err();
        assert!(matches!(refused, RegistryError::Delegation(_)), "{refused}");
        assert!(
            refused.to_string().contains(
                "your own permission, auto, cannot be given to a claude agent on haiku: \
                 claude on laptop offers auto only on sonnet or claude-sonnet-5; name one of \
                 those models, or ask for a narrower permission by name: default or \
                 acceptEdits"
            ),
            "{refused}"
        );
        // Named, a narrower one is what it starts on.
        assert_eq!(
            started(
                "claude",
                Some("haiku"),
                Some("acceptEdits"),
                parent("claude", "auto"),
                Some(&claude)
            )
            .unwrap()
            .as_deref(),
            Some("acceptEdits")
        );
        // A host that does not offer the parent's own refuses it too.
        let refused = started(
            "claude",
            None,
            None,
            parent("claude", "bypassPermissions"),
            Some(&offering(&["default", "acceptEdits"])),
        )
        .unwrap_err()
        .to_string();
        assert!(
            refused.contains(
                "your own permission, bypassPermissions, cannot be given to a claude agent: \
                 claude on laptop does not offer it; ask for a narrower permission by name: \
                 default or acceptEdits"
            ),
            "{refused}"
        );
    }

    fn antigravity_catalogue() -> Catalogue {
        offering(&["default", "accept-edits", "auto"])
    }

    /// What a subagent of each built-in provider starts on, its parent
    /// naming none, every permission offered: its permission, "" for its
    /// provider's own default, or "refused".
    fn children_of(parent: Parent<'_>) -> [String; 4] {
        let catalogues = [
            ("claude", Some("sonnet"), claude_catalogue()),
            ("codex", None, codex_catalogue()),
            ("antigravity", None, antigravity_catalogue()),
            // OpenCode has no permission to set.
            ("opencode", None, Catalogue::default()),
        ];
        catalogues.map(|(child, model, catalogue)| {
            match started(child, model, None, parent, Some(&catalogue)) {
                Ok(permission) => permission.unwrap_or_default(),
                Err(_) => "refused".to_owned(),
            }
        })
    }

    /// A subagent gets the widest permission its provider offers that does
    /// no more than its parent's, and a child of the parent's own provider
    /// the parent's very one. Codex's read-only asks before anything but
    /// reading, as Claude's and Antigravity's default ask before each edit
    /// and command; Codex's default runs commands in its sandbox unasked,
    /// which accepting edits asks before. OpenCode, with no permission
    /// amux can set, is started only by a parent that may do anything.
    #[test]
    fn every_default_does_no_more_than_the_parents_permission() {
        // Parents, by provider and permission, and what each child starts on.
        type Row = (&'static [(&'static str, &'static str)], [&'static str; 4]);
        let rows: [Row; 5] = [
            (
                &[
                    ("claude", "default"),
                    ("codex", "read-only"),
                    ("antigravity", "default"),
                ],
                ["default", "read-only", "default", "refused"],
            ),
            (
                &[("claude", "acceptEdits"), ("antigravity", "accept-edits")],
                ["acceptEdits", "read-only", "accept-edits", "refused"],
            ),
            (
                &[("codex", "default")],
                ["acceptEdits", "default", "accept-edits", "refused"],
            ),
            (
                &[
                    ("claude", "auto"),
                    ("codex", "auto"),
                    ("antigravity", "auto"),
                ],
                ["auto", "auto", "auto", "refused"],
            ),
            (
                &[("claude", "bypassPermissions"), ("codex", "full-access")],
                ["bypassPermissions", "full-access", "auto", "yolo"],
            ),
        ];
        for (parents, children) in rows {
            for (provider, mine) in parents {
                assert_eq!(
                    children_of(parent(provider, mine)),
                    children,
                    "{provider} {mine}"
                );
            }
        }
        let refused = started(
            "opencode",
            None,
            None,
            parent("claude", "auto"),
            Some(&Catalogue::default()),
        )
        .unwrap_err();
        assert!(
            refused.to_string().contains(
                "opencode on laptop offers no permission that does no more than yours, auto"
            ),
            "{refused}"
        );
        // With no catalogue, only what Claude always offers.
        assert_eq!(
            started("claude", None, None, parent("codex", "full-access"), None)
                .unwrap()
                .as_deref(),
            Some("bypassPermissions")
        );
        assert_eq!(
            started("antigravity", None, None, parent("claude", "default"), None)
                .unwrap()
                .as_deref(),
            Some("default")
        );
        // Nothing that narrow is refused, naming what is offered.
        let refused = started(
            "claude",
            None,
            None,
            parent("codex", "read-only"),
            Some(&offering(&["acceptEdits", "bypassPermissions"])),
        )
        .unwrap_err()
        .to_string();
        assert!(
            refused.contains(
                "claude on laptop offers no permission that does no more than yours, read-only; \
                 it offers acceptEdits or bypassPermissions"
            ),
            "{refused}"
        );
    }

    /// No subagent starts planning: it starts on the mode that does not
    /// plan wherever its host's catalogue offers one that plans, its
    /// permission held to the one a planning parent goes back to, which is
    /// the one its host states. A catalogue with no planning mode leaves the
    /// mode to the provider.
    #[test]
    fn no_subagent_starts_planning() {
        let mode = |child: &str, catalogue: &Catalogue, mine: Parent<'_>| {
            let mut settings = AgentSettings::default();
            let fitted = fit(child, &mut settings, Some(mine), Some(catalogue), "laptop").unwrap();
            assert_eq!(fitted.settings.mode, settings.mode);
            (settings.permission, settings.mode)
        };
        // The modes as each interpreter lists them: one that does not plan,
        // and plan naming it.
        let planning_beside = |mut catalogue: Catalogue, not_planning: &str| {
            catalogue.modes = vec![
                wire::OfferedMode {
                    value: not_planning.into(),
                    ..Default::default()
                },
                wire::OfferedMode {
                    value: "plan".into(),
                    plans: true,
                    not_planning: not_planning.into(),
                    ..Default::default()
                },
            ];
            catalogue
        };
        let some = |permission: &str, mode: &str| (Some(permission.into()), Some(mode.into()));
        let planning = parent("claude", "acceptEdits");
        assert_eq!(
            mode(
                "claude",
                &planning_beside(claude_catalogue(), "default"),
                planning
            ),
            some("acceptEdits", "default")
        );
        assert_eq!(
            mode(
                "antigravity",
                &planning_beside(antigravity_catalogue(), "default"),
                planning
            ),
            some("accept-edits", "default")
        );
        assert_eq!(
            mode(
                "codex",
                &planning_beside(codex_catalogue(), "default"),
                planning
            ),
            some("read-only", "default")
        );
        assert_eq!(
            mode(
                "opencode",
                &planning_beside(Catalogue::default(), "build"),
                parent("claude", "bypassPermissions")
            ),
            (Some("yolo".into()), Some("build".into()))
        );
        assert_eq!(
            mode("claude", &claude_catalogue(), planning),
            (Some("acceptEdits".into()), None)
        );
    }

    /// A narrower permission may be asked for; a wider one is refused,
    /// naming the parent's and the widest the child may have; one the
    /// provider does not offer, an old scale's word among them, is refused
    /// naming what it offers.
    #[test]
    fn a_wider_permission_is_refused_naming_yours_and_the_widest_you_can_give() {
        let claude = claude_catalogue();
        let codex = codex_catalogue();
        assert_eq!(
            started(
                "claude",
                Some("sonnet"),
                Some("default"),
                parent("claude", "auto"),
                Some(&claude)
            )
            .unwrap()
            .as_deref(),
            Some("default")
        );
        assert_eq!(
            started(
                "codex",
                None,
                Some("default"),
                parent("claude", "auto"),
                Some(&codex)
            )
            .unwrap()
            .as_deref(),
            Some("default")
        );
        let wider = started(
            "claude",
            Some("sonnet"),
            Some("bypassPermissions"),
            parent("claude", "acceptEdits"),
            Some(&claude),
        )
        .unwrap_err();
        assert!(matches!(wider, RegistryError::NotYours(_)), "{wider}");
        let wider = wider.to_string();
        assert!(
            wider.contains(
                "permission bypassPermissions is wider than yours, acceptEdits: an agent you start \
                 gets at most your own; the widest claude permission you can give is acceptEdits"
            ),
            "{wider}"
        );
        let across = started(
            "codex",
            None,
            Some("default"),
            parent("claude", "acceptEdits"),
            Some(&codex),
        )
        .unwrap_err()
        .to_string();
        assert!(
            across.contains(
                "permission default is wider than yours, acceptEdits: an agent you start \
                 gets at most your own; the widest codex permission you can give is read-only"
            ),
            "{across}"
        );
        // Plan is a mode, never a permission to ask for.
        for word in ["plan", "read-only", "ask", "full"] {
            let unknown = started(
                "claude",
                Some("sonnet"),
                Some(word),
                parent("claude", "auto"),
                Some(&claude),
            )
            .unwrap_err();
            assert!(matches!(unknown, RegistryError::Delegation(_)), "{unknown}");
            assert!(
                unknown.to_string().contains(&format!(
                    "claude on laptop offers no permission {word:?}; it offers default, \
                     acceptEdits, auto or bypassPermissions"
                )),
                "{unknown}"
            );
        }
        // On a model that does not take auto, auto is not offered.
        assert!(
            started(
                "claude",
                Some("haiku"),
                Some("auto"),
                parent("claude", "auto"),
                Some(&claude)
            )
            .is_err()
        );
    }

    /// A parent whose own permission has no place, or was not stated,
    /// starts a child of its own provider on exactly its own permission,
    /// and no child of another provider, the refusal saying which it can
    /// start instead.
    #[test]
    fn a_parent_amux_cannot_compare_starts_only_its_own_provider_on_its_own() {
        let claude = claude_catalogue();
        let unstated = Parent {
            provider: "claude",
            permission: None,
        };
        let grok = Parent {
            provider: "grok",
            permission: None,
        };
        let mine = parent("my-agent", "anything");
        // Of its own provider: exactly its own, or its provider's own
        // default where it states none.
        assert_eq!(
            started("my-agent", None, None, mine, Some(&offering(&["anything"]))).unwrap(),
            Some("anything".into())
        );
        assert_eq!(
            started(
                "my-agent",
                None,
                Some("anything"),
                mine,
                Some(&offering(&["anything", "else"]))
            )
            .unwrap(),
            Some("anything".into())
        );
        assert_eq!(started("grok", None, None, grok, None).unwrap(), None);
        assert_eq!(
            started("claude", Some("sonnet"), None, unstated, Some(&claude)).unwrap(),
            None
        );
        let other = started(
            "my-agent",
            None,
            Some("else"),
            mine,
            Some(&offering(&["anything", "else"])),
        )
        .unwrap_err();
        assert!(matches!(other, RegistryError::NotYours(_)), "{other}");
        assert!(
            other.to_string().contains(
                "your own permission, anything, is not one amux can compare, so a my-agent \
                 agent you start gets exactly your own; else is refused: leave permission out"
            ),
            "{other}"
        );
        let missing = started(
            "claude",
            Some("sonnet"),
            None,
            parent("claude", "dontAsk"),
            Some(&claude),
        )
        .unwrap_err();
        assert!(
            missing.to_string().contains(
                "your own permission, dontAsk, is not one amux can compare, so a claude \
                 agent you start gets exactly your own, and claude on laptop does not offer dontAsk"
            ),
            "{missing}"
        );
        // Of another provider: refused, naming the one it can start.
        for (unknown, words) in [
            (
                mine,
                "your own permission, anything, is not one amux can compare with a codex \
                 permission, so nothing could hold a codex agent to yours: start a my-agent \
                 agent instead, which gets your own permission",
            ),
            (
                grok,
                "amux knows no permission of yours, as Grok runs you, to compare with a codex \
                 permission, so nothing could hold a codex agent to yours: start a grok \
                 agent instead, which gets your own permission",
            ),
            (
                unstated,
                "amux knows no permission of yours, as Claude runs you, to compare with a \
                 codex permission",
            ),
        ] {
            for asked in [None, Some("read-only")] {
                let refused = started("codex", None, asked, unknown, None).unwrap_err();
                assert!(matches!(refused, RegistryError::NotYours(_)), "{refused}");
                assert!(refused.to_string().contains(words), "{refused}");
            }
        }
    }

    /// A provider none of whose permissions has a place (OpenCode, Grok,
    /// an ACP agent a person added) is started only by a parent that may do
    /// anything, on its own default.
    #[test]
    fn a_provider_amux_cannot_compare_is_started_only_by_an_unrestricted_parent() {
        for child in ["grok", "my-agent", "opencode"] {
            for mine in ["default", "acceptEdits", "auto"] {
                let refused = started(child, None, None, parent("claude", mine), None).unwrap_err();
                if child == "my-agent" {
                    assert!(matches!(refused, RegistryError::NotYours(_)), "{mine}");
                    assert!(
                        refused.to_string().contains(&format!(
                            "{child} on laptop has no permission amux can compare with yours, {mine}"
                        )),
                        "{refused}"
                    );
                } else {
                    assert!(
                        refused.to_string().contains(&format!(
                            "{child} on laptop offers no permission that does no more than yours, {mine}"
                        )),
                        "{refused}"
                    );
                }
            }
            let expected = if child == "my-agent" {
                None
            } else {
                Some("yolo".to_owned())
            };
            assert_eq!(
                started(
                    child,
                    None,
                    None,
                    parent("claude", "bypassPermissions"),
                    None
                )
                .unwrap(),
                expected
            );
            assert!(
                started(
                    child,
                    None,
                    None,
                    Parent {
                        provider: "claude",
                        permission: None
                    },
                    None
                )
                .is_err()
            );
            assert!(
                started(
                    child,
                    None,
                    Some("plan"),
                    parent("claude", "bypassPermissions"),
                    None
                )
                .is_err(),
                "it offers no permission to choose"
            );
        }
    }

    /// The model and effort are checked against the catalogue, and the
    /// settings answered are what the subagent starts on.
    #[test]
    fn a_subagent_is_fitted_to_what_its_host_offers() {
        let catalogue = codex_catalogue();
        let mine = parent("codex", "auto");
        let mut config = AgentSettings {
            permission: Some("read-only".into()),
            ..mind(Some("gpt-6-luna"), Some("high"))
        };
        let fitted = fit("codex", &mut config, Some(mine), Some(&catalogue), "laptop").unwrap();
        assert_eq!(config.permission.as_deref(), Some("read-only"));
        assert_eq!(
            fitted.settings,
            AgentSettings {
                model: Some("gpt-6-luna".into()),
                effort: Some("high".into()),
                permission: Some("read-only".into()),
                mode: None,
            }
        );

        // Left out, the model and effort are the host's new-agent ones,
        // named in the start rather than left to the provider.
        let mut config = AgentSettings::default();
        let fitted = fit("codex", &mut config, Some(mine), Some(&catalogue), "laptop").unwrap();
        assert_eq!(
            (config.model.as_deref(), config.effort.as_deref()),
            (Some("gpt-6-sol"), Some("medium"))
        );
        assert_eq!(fitted.settings.model.as_deref(), Some("gpt-6-sol"));
        assert_eq!(fitted.settings.permission.as_deref(), Some("auto"));

        let mut unknown = mind(Some("gpt-9"), None);
        let refused = fit(
            "codex",
            &mut unknown,
            Some(mine),
            Some(&catalogue),
            "laptop",
        )
        .err()
        .unwrap()
        .to_string();
        assert!(
            refused.contains("offers no model \"gpt-9\"; it offers gpt-6-luna or gpt-6-sol"),
            "{refused}"
        );

        // The default model takes only medium.
        let mut effort = mind(None, Some("high"));
        let refused = fit("codex", &mut effort, Some(mine), Some(&catalogue), "laptop")
            .err()
            .unwrap()
            .to_string();
        assert!(
            refused.contains("gpt-6-sol on laptop takes no effort \"high\""),
            "{refused}"
        );

        // Without a catalogue a model cannot be checked, and is refused.
        let mut blind = mind(Some("gpt-6-luna"), None);
        assert!(fit("codex", &mut blind, Some(mine), None, "laptop").is_err());
    }

    /// Every permission amux knows a provider has has a place in the
    /// ordering, so none is left to the unrestricted parent alone by
    /// oversight.
    #[test]
    fn every_known_permission_has_a_place() {
        for provider in ["claude", "codex", "antigravity", "opencode"] {
            for known in wire::permissions::known_of(provider) {
                // Grok and OpenCode's non-yolo "default" defers to the user's
                // local tool config and is intentionally incomparable so a
                // restricted parent cannot accidentally delegate past its cap.
                if matches!(provider, "grok" | "opencode") && known.value == "default" {
                    assert_eq!(reach(provider, known.value), None);
                    continue;
                }
                assert!(
                    reach(provider, known.value).is_some(),
                    "{provider} {}",
                    known.value
                );
            }
        }
    }
}
