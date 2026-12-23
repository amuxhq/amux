//! Words for what the agent reports, in the phone's words (its
//! `ChatWords`): the shared views carry facts, and each client words them.

use app_core::{ControlsSummary, ModeChoice, PermissionChoice, PermissionGrant, Scope};

/// A permission or mode by the name a person reads, lowercase as the
/// terminal's own words are: the catalogue's name, else the provider's
/// value as it is.
pub(crate) fn named(display_name: &str, value: &str) -> String {
    if display_name.is_empty() {
        value.to_owned()
    } else {
        display_name.to_lowercase()
    }
}

/// A permission as the terminal names it: a catalogue's name lowercase,
/// as the terminal's own words are, a provider's value as it is, and Codex
/// settings that match no named permission "custom".
pub(crate) fn permission_words(permission: &PermissionChoice) -> String {
    if permission.custom {
        "custom".to_owned()
    } else {
        lowercase_name(&permission.display_name, &permission.value)
    }
}

/// A mode as the terminal names it, as a permission is.
pub(crate) fn mode_words(mode: &ModeChoice) -> String {
    lowercase_name(&mode.display_name, &mode.value)
}

fn lowercase_name(name: &str, value: &str) -> String {
    if name == value {
        name.to_owned()
    } else {
        name.to_lowercase()
    }
}

/// The permission and mode as the composer's edge names them, "full access
/// · plan": the view hands over only those that are not the agent's normal
/// ones.
pub(crate) fn control_words(controls: &ControlsSummary) -> Option<String> {
    let words: Vec<String> = controls
        .permission
        .iter()
        .map(permission_words)
        .chain(controls.mode.iter().map(mode_words))
        .collect();
    (!words.is_empty()).then(|| words.join(" · "))
}

/// Why a typed name will not do.
pub(crate) fn name_problem(problem: wire::AgentNameProblem) -> String {
    match problem {
        wire::AgentNameProblem::Empty => "a name cannot be empty".to_owned(),
        wire::AgentNameProblem::TooLong => {
            format!("a name is at most {} characters", wire::AGENT_NAME_MOST)
        }
        wire::AgentNameProblem::Characters => {
            // Short enough to sit beside its way out on an 80-column hint
            // line.
            "a name is lowercase letters, digits and hyphens, starting with a letter or digit".to_owned()
        }
    }
}

/// An effort as the composer's foot names it: "High", "XHigh".
pub(crate) fn effort_name(value: &str) -> String {
    if value == "xhigh" {
        return "XHigh".to_owned();
    }
    let mut rest = value.chars();
    rest.next()
        .map(|first| first.to_uppercase().chain(rest).collect())
        .unwrap_or_default()
}

pub(crate) fn scope_words(scope: &Scope) -> String {
    match scope {
        Scope::Session => "for this session".into(),
        Scope::Project => "in this project".into(),
        Scope::ProjectShared => "in this project, for everyone".into(),
        Scope::User => "in every project".into(),
        Scope::Other(other) => other.clone(),
    }
}

/// What a decided permission allowed from then on, in words: "always
/// allowed cargo test in this project", "allowed commands starting with
/// curl".
pub(crate) fn grant_words(granted: &PermissionGrant) -> String {
    match granted {
        PermissionGrant::Claude {
            subjects,
            directories,
            mode,
            mode_name,
            destination,
        } => {
            if !subjects.is_empty() {
                format!(
                    "always allowed {} {}",
                    subjects.join(", "),
                    scope_words(destination)
                )
            } else if !directories.is_empty() {
                format!(
                    "allowed access to {} {}",
                    directories.join(", "),
                    scope_words(destination)
                )
            } else if !mode.is_empty() {
                format!("switched to {}", named(mode_name, mode))
            } else {
                format!("always allowed {}", scope_words(destination))
            }
        }
        PermissionGrant::Session => "allowed for this session".into(),
        PermissionGrant::Always => "always allowed in every project".into(),
        PermissionGrant::CommandPrefix { words } => {
            format!("allowed commands starting with {}", words.join(" "))
        }
        PermissionGrant::NetworkHosts { hosts } if hosts.is_empty() => {
            "allowed network access".into()
        }
        PermissionGrant::NetworkHosts { hosts } => {
            format!("allowed network access to {}", hosts.join(", "))
        }
    }
}

/// "write target/, read ~/.cargo · the network (api.github.com)": what an
/// access grant asks for.
pub(crate) fn access_words(
    read: &[String],
    write: &[String],
    network: bool,
    hosts: &[String],
) -> String {
    let mut parts = Vec::new();
    if !write.is_empty() {
        parts.push(format!("write {}", write.join(", ")));
    }
    if !read.is_empty() {
        parts.push(format!("read {}", read.join(", ")));
    }
    if network {
        parts.push(if hosts.is_empty() {
            "the network".to_owned()
        } else {
            format!("the network ({})", hosts.join(", "))
        });
    }
    if parts.is_empty() {
        "more access".to_owned()
    } else {
        parts.join(" · ")
    }
}
