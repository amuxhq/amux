//! The permissions amux knows each provider has, by the provider's own
//! values, with a few words on how each behaves. An agent that starts a
//! subagent names one of the child provider's own permissions; `list_hosts`
//! lists them with these words so it can choose. Where a catalogue can be
//! read, it says what a provider offers; these tables fill in where it
//! cannot, say how a value behaves, and tell the ACP interpreter which of a
//! built-in agent's modes are permissions. The daemon, which links no
//! interpreter, reads the same tables.
//!
//! How the permissions of different providers compare is not here: only
//! the host starting a subagent compares them, privately, to hold the child
//! to its parent.

use crate::Catalogue;

/// A permission amux knows a provider has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    /// The provider's own value.
    pub value: &'static str,
    /// How it behaves, in a few words.
    pub does: &'static str,
    /// Offered whatever the model or the person's settings: what amux can
    /// count on with no catalogue to read.
    pub always: bool,
}

const fn known(value: &'static str, does: &'static str, always: bool) -> Known {
    Known {
        value,
        does,
        always,
    }
}

const CLAUDE: &[Known] = &[
    known(
        "default",
        "asks a person before each edit and most commands",
        true,
    ),
    known(
        "acceptEdits",
        "edits files in its workspace without asking; asks a person before most commands",
        true,
    ),
    // Only some models take auto.
    known(
        "auto",
        "works unattended: a safety check, not a person, lets each action through or blocks it",
        false,
    ),
    // A person's settings may turn it off.
    known("bypassPermissions", "does anything without asking", false),
];

const CODEX: &[Known] = &[
    known(
        "read-only",
        "reads in a read-only sandbox; asks a person to do more",
        true,
    ),
    known(
        "default",
        "edits and runs commands inside its workspace sandbox without asking; asks a person to go \
         beyond it",
        true,
    ),
    known(
        "auto",
        "works unattended in its workspace sandbox; Codex's reviewer, not a person, decides on \
         going beyond it",
        true,
    ),
    known(
        "full-access",
        "does anything without asking, with no sandbox",
        true,
    ),
];

/// The modes of the built-in ACP agents whose modes are permissions. Their
/// interpreter lists these modes among the agent's permissions, not its
/// modes. A plan mode is a way of working, not a permission, so it is not
/// here ([`planning`]). Grok's modes choose how hard it thinks, not what it
/// may do, and OpenCode's (build, plan) are agents that run tools as the
/// person's OpenCode config allows, so neither has a permission amux sets.
const ACP_MODES: &[(&str, &[Known])] = &[(
    "antigravity",
    &[
        known(
            "default",
            "asks a person before each edit and command",
            true,
        ),
        known(
            "accept-edits",
            "edits files in its workspace without asking; asks a person before commands",
            true,
        ),
        known(
            "auto",
            "edits and runs safe commands without asking; asks a person before irreversible or \
             high-risk ones",
            true,
        ),
    ],
)];

/// How a provider plans: it proposes what it will do and waits for a
/// person to approve the plan before acting. That is a way of working, a
/// mode beside the one that does not plan, never a permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planning {
    /// The mode that plans.
    pub plan: &'static str,
    /// The mode that does not: the provider's ordinary one.
    pub normal: &'static str,
    /// The provider holds plan and its permission in one setting (Claude's
    /// permission mode, Antigravity's ACP mode): planning puts the
    /// permission aside, leaving plan goes back to it, and choosing a
    /// permission leaves plan.
    pub shares_permission: bool,
    /// Where plan falls in the provider's own cycle through its permissions
    /// (Claude's Shift+Tab): after this permission. Empty where it shares
    /// no cycle with them.
    pub after: &'static str,
}

/// What a not-planning and a planning mode are called, as Codex names its
/// own.
pub const NORMAL_NAME: &str = "Normal";
pub const PLAN_NAME: &str = "Plan";

/// The mode that plans, by every provider's value that amux knows.
pub const PLAN: &str = "plan";

/// How `provider` plans, where amux knows: Claude and the built-in ACP
/// agents that plan. Codex's collaboration mode is its own table, and is
/// apart from its permission already.
pub fn planning(provider: &str) -> Option<Planning> {
    let (normal, shares_permission, after) = match provider {
        crate::agents::CLAUDE => ("default", true, "acceptEdits"),
        "antigravity" => ("default", true, "accept-edits"),
        "opencode" => ("build", false, ""),
        _ => return None,
    };
    Some(Planning {
        plan: PLAN,
        normal,
        shares_permission,
        after,
    })
}

/// The known permission modes of the ACP agent `agent`: empty for an agent
/// a person added and for a built-in whose modes are not permissions.
pub fn acp_modes(agent: &str) -> &'static [Known] {
    ACP_MODES
        .iter()
        .find(|(known, _)| *known == agent)
        .map_or(&[], |(_, modes)| modes)
}

/// Whether `mode`, one of the ACP agent `agent`'s modes, is a permission.
pub fn is_acp_permission(agent: &str, mode: &str) -> bool {
    acp_modes(agent).iter().any(|known| known.value == mode)
}

/// The permissions amux knows `provider` has (for an ACP agent, its modes
/// that are permissions); empty for a provider it knows none of.
pub fn known_of(provider: &str) -> &'static [Known] {
    match provider {
        crate::agents::CLAUDE => CLAUDE,
        crate::agents::CODEX => CODEX,
        agent => acp_modes(agent),
    }
}

/// How `value`, a permission of `provider`, behaves; None for one amux does
/// not know.
pub fn does(provider: &str, value: &str) -> Option<&'static str> {
    known_of(provider)
        .iter()
        .find(|known| known.value == value)
        .map(|known| known.does)
}

/// One permission a provider offers to be started on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub value: String,
    /// The provider's ordinary one.
    pub normal: bool,
    /// Empty: every model. Otherwise only these, by value or by the model
    /// a value stands for.
    pub models: Vec<String>,
}

impl Offered {
    /// Whether a start on `model` (None: not known) can take it.
    pub fn takes(&self, model: Option<&str>) -> bool {
        self.models.is_empty() || model.is_none_or(|model| self.models.iter().any(|m| m == model))
    }
}

/// The permissions `provider` offers to be started on: its catalogue's
/// settable ones, in the catalogue's order. With no catalogue to read, or
/// one that lists none, the ones amux knows it always offers.
pub fn offered(provider: &str, catalogue: Option<&Catalogue>) -> Vec<Offered> {
    if let Some(catalogue) = catalogue.filter(|catalogue| !catalogue.permissions.is_empty()) {
        return catalogue
            .permissions
            .iter()
            .filter(|offered| offered.settable)
            .map(|offered| Offered {
                value: offered.value.clone(),
                normal: offered.normal,
                models: offered.models.clone(),
            })
            .collect();
    }
    known_of(provider)
        .iter()
        .filter(|known| known.always)
        .map(|known| Offered {
            value: known.value.to_owned(),
            normal: known.value == "default",
            models: Vec::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OfferedPermission;

    /// A catalogue's settable permissions are what is offered, in its
    /// order; without one, what amux knows the provider always offers.
    #[test]
    fn a_catalogue_says_what_is_offered_and_the_tables_fill_in() {
        let catalogue = Catalogue {
            permissions: vec![
                OfferedPermission {
                    value: "default".into(),
                    settable: true,
                    normal: true,
                    ..OfferedPermission::default()
                },
                OfferedPermission {
                    value: "auto".into(),
                    settable: true,
                    models: vec!["sonnet".into()],
                    ..OfferedPermission::default()
                },
                OfferedPermission {
                    value: "cycled".into(),
                    settable: false,
                    ..OfferedPermission::default()
                },
            ],
            ..Catalogue::default()
        };
        let listed = offered("claude", Some(&catalogue));
        let values: Vec<&str> = listed
            .iter()
            .map(|offered| offered.value.as_str())
            .collect();
        assert_eq!(values, ["default", "auto"]);
        assert!(listed[1].takes(Some("sonnet")) && !listed[1].takes(Some("haiku")));
        assert!(listed[1].takes(None));

        let always = |provider| -> Vec<String> {
            offered(provider, None)
                .into_iter()
                .map(|offered| offered.value)
                .collect()
        };
        assert_eq!(always("claude"), ["default", "acceptEdits"]);
        assert_eq!(
            always("codex"),
            ["read-only", "default", "auto", "full-access"]
        );
        assert_eq!(always("antigravity"), ["default", "accept-edits", "auto"]);
        assert!(always("grok").is_empty());
        assert!(always("opencode").is_empty());
        assert!(always("my-agent").is_empty());
    }

    /// Every permission amux knows says how it behaves, and Codex's table
    /// here is the one its interpreter names.
    #[test]
    fn every_known_permission_says_how_it_behaves() {
        for provider in ["claude", "codex", "antigravity", "opencode"] {
            for known in known_of(provider) {
                assert!(!known.does.is_empty(), "{provider} {}", known.value);
                assert_eq!(does(provider, known.value), Some(known.does));
            }
        }
        let codex: Vec<&str> = crate::codex::PERMISSIONS
            .iter()
            .map(|named| named.value)
            .collect();
        let known: Vec<&str> = CODEX.iter().map(|known| known.value).collect();
        assert_eq!(codex, known);
        assert!(is_acp_permission("antigravity", "accept-edits"));
        assert!(!is_acp_permission("grok", "plan"));
        assert_eq!(does("my-agent", "plan"), None);
    }

    /// Plan is a mode beside a not-planning one, never a permission, and
    /// only Claude and Antigravity hold it in the same setting as their
    /// permission.
    #[test]
    fn plan_is_a_mode_not_a_permission() {
        for provider in ["claude", "codex", "antigravity", "opencode"] {
            assert_eq!(does(provider, "plan"), None, "{provider}");
        }
        assert!(!is_acp_permission("antigravity", "plan"));
        assert!(!is_acp_permission("opencode", "build"));
        let shares = |provider| {
            planning(provider).map(|planning| (planning.normal, planning.shares_permission))
        };
        assert_eq!(shares("claude"), Some(("default", true)));
        assert_eq!(shares("antigravity"), Some(("default", true)));
        assert_eq!(shares("opencode"), Some(("build", false)));
        assert_eq!(shares("codex"), None);
        assert_eq!(shares("grok"), None);
    }
}
