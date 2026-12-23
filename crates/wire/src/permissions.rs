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
    /// The explicit name a person reads.
    pub display_name: &'static str,
    /// How it behaves, in a few words, for an agent that picks one.
    pub does: &'static str,
    /// The same for the person who picks it, short enough for a menu.
    pub to_you: &'static str,
    /// Offered whatever the model or the person's settings: what amux can
    /// count on with no catalogue to read.
    pub always: bool,
    /// Under it the agent acts without asking first.
    pub never_asks: bool,
}

const fn known(
    value: &'static str,
    display_name: &'static str,
    does: &'static str,
    to_you: &'static str,
    always: bool,
) -> Known {
    Known {
        value,
        display_name,
        does,
        to_you,
        always,
        never_asks: false,
    }
}

const fn yolo_known(value: &'static str, does: &'static str, always: bool) -> Known {
    Known {
        value,
        display_name: YOLO_NAME,
        does,
        to_you: "Acts without asking",
        always,
        never_asks: true,
    }
}

const CLAUDE: &[Known] = &[
    known(
        "default",
        ASK_NAME,
        "asks a person before each edit and most commands",
        "Asks before edits and most commands",
        true,
    ),
    known(
        "acceptEdits",
        "Accept edits",
        "edits files in its workspace without asking; asks a person before most commands",
        "Edits freely, asks before most commands",
        true,
    ),
    // Only some models take auto.
    known(
        "auto",
        "Auto",
        "works unattended: a safety check, not a person, lets each action through or blocks it",
        "A safety check decides, not you",
        false,
    ),
    yolo_known("bypassPermissions", "does anything without asking", true),
];

const CODEX: &[Known] = &[
    known(
        "read-only",
        "Read only",
        "reads in a read-only sandbox; asks a person to do more",
        "Only reads, asks to do more",
        true,
    ),
    known(
        "default",
        ASK_NAME,
        "edits and runs commands inside its workspace sandbox without asking; asks a person to go \
         beyond it",
        "Works in its folder, asks to go beyond",
        true,
    ),
    known(
        "auto",
        "Auto",
        "works unattended in its workspace sandbox; Codex's reviewer, not a person, decides on \
         going beyond it",
        "Works in its folder; a reviewer decides on more, not you",
        true,
    ),
    yolo_known(
        "full-access",
        "does anything without asking, with no sandbox",
        true,
    ),
];

/// The modes of the built-in ACP agents whose modes are permissions. Their
/// interpreter lists these modes among the agent's permissions, not its
/// modes. A plan mode is a way of working, not a permission, so it is not
/// here: a catalogue marks the mode that plans (`OfferedMode.plans`).
const ACP_MODES: &[(&str, &[Known])] = &[(
    "antigravity",
    &[
        known(
            "default",
            ASK_NAME,
            "asks a person before each edit and command",
            "Asks before edits and commands",
            true,
        ),
        known(
            "accept-edits",
            "Accept edits",
            "edits files in its workspace without asking; asks a person before commands",
            "Edits freely, asks before commands",
            true,
        ),
        known(
            "auto",
            "Auto",
            "edits and runs safe commands without asking; asks a person before irreversible or \
             high-risk ones",
            "Asks only before risky actions",
            true,
        ),
    ],
)];

const ANTIGRAVITY: &[Known] = &[
    known(
        "default",
        ASK_NAME,
        "asks a person before each edit and command",
        "Asks before edits and commands",
        true,
    ),
    known(
        "accept-edits",
        "Accept edits",
        "edits files in its workspace without asking; asks a person before commands",
        "Edits freely, asks before commands",
        true,
    ),
    known(
        "auto",
        "Auto",
        "edits and runs safe commands without asking; asks a person before irreversible or \
         high-risk ones",
        "Asks only before risky actions",
        true,
    ),
    yolo_known(YOLO, "does anything without asking", true),
];

const ACP_DEFAULT_AND_YOLO: &[Known] = &[
    known(
        "default",
        ASK_NAME,
        "asks a person for tool approvals",
        "Asks before it acts",
        true,
    ),
    yolo_known(YOLO, "does anything without asking", true),
];

/// What the ordinary asking permission is called.
pub const ASK_NAME: &str = "Ask";
/// The permission value for an ACP agent's dangerous/unrestricted mode.
pub const YOLO: &str = "yolo";
/// What every provider's dangerous/never-asks permission is called.
pub const YOLO_NAME: &str = "Yolo";

/// What a not-planning and a planning mode are called, as Codex names its
/// own.
pub const NORMAL_NAME: &str = "Normal";
pub const PLAN_NAME: &str = "Plan";

/// The mode that plans, by every provider's value that amux knows.
pub const PLAN: &str = "plan";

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

/// The explicit display name for an ACP permission value, replacing generic
/// `"Default"` labels with `"Ask"`.
pub fn acp_permission_name<'a>(agent: &str, value: &str, fallback: &'a str) -> &'a str {
    if let Some(known) = known_of(agent).iter().find(|known| known.value == value) {
        return known.display_name;
    }
    if value == "default" || fallback.eq_ignore_ascii_case("default") {
        return ASK_NAME;
    }
    if value == YOLO {
        return YOLO_NAME;
    }
    fallback
}

/// The permissions amux knows `provider` has; empty for a custom provider
/// amux does not know by name.
pub fn known_of(provider: &str) -> &'static [Known] {
    match provider {
        crate::agents::CLAUDE => CLAUDE,
        crate::agents::CODEX => CODEX,
        "antigravity" => ANTIGRAVITY,
        "grok" | "opencode" => ACP_DEFAULT_AND_YOLO,
        _ => &[],
    }
}

/// The permissions an ACP agent offers before a session opens (and when its
/// session reports no native permission modes).
pub fn acp_permissions(agent: &str) -> &'static [Known] {
    match known_of(agent) {
        [] => ACP_DEFAULT_AND_YOLO,
        known => known,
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

/// The same in the words for the person who picks it.
pub fn to_you(provider: &str, value: &str) -> Option<&'static str> {
    known_of(provider)
        .iter()
        .find(|known| known.value == value)
        .map(|known| known.to_you)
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

/// The permissions `provider` offers to be started on: its catalogue's,
/// in the catalogue's order. With no catalogue to read, or
/// one that lists none, the ones amux knows it always offers.
pub fn offered(provider: &str, catalogue: Option<&Catalogue>) -> Vec<Offered> {
    if let Some(catalogue) = catalogue.filter(|catalogue| !catalogue.permissions.is_empty()) {
        return catalogue
            .permissions
            .iter()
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

    /// A catalogue's permissions are what is offered, in its order; without one, what amux knows the provider always offers.
    #[test]
    fn a_catalogue_says_what_is_offered_and_the_tables_fill_in() {
        let catalogue = Catalogue {
            permissions: vec![
                OfferedPermission {
                    value: "default".into(),
                    normal: true,
                    ..OfferedPermission::default()
                },
                OfferedPermission {
                    value: "auto".into(),
                    models: vec!["sonnet".into()],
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
        assert_eq!(
            always("claude"),
            ["default", "acceptEdits", "bypassPermissions"]
        );
        assert_eq!(
            always("codex"),
            ["read-only", "default", "auto", "full-access"]
        );
        assert_eq!(
            always("antigravity"),
            ["default", "accept-edits", "auto", "yolo"]
        );
        assert_eq!(always("grok"), ["default", "yolo"]);
        assert_eq!(always("opencode"), ["default", "yolo"]);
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
                assert!(!known.to_you.is_empty(), "{provider} {}", known.value);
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

    /// Plan is a mode beside a not-planning one, never a permission.
    #[test]
    fn plan_is_a_mode_not_a_permission() {
        for provider in ["claude", "codex", "antigravity", "opencode"] {
            assert_eq!(does(provider, "plan"), None, "{provider}");
        }
        assert!(!is_acp_permission("antigravity", "plan"));
        assert!(!is_acp_permission("opencode", "build"));
    }
}
