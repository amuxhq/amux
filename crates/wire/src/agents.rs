//! The providers amux knows without being told: Claude and Codex, which it
//! runs through their own integrations, and the ACP agents it ships. Each
//! one's id, kind, the name people see, the program that runs it and what a
//! person does to sign in. This is the one list: the daemon's catalogue,
//! the config's reserved ids and the names a client shows where no host's
//! entry names a provider all read it. How a provider's messages read is
//! its interpreter's, never this list's.
//!
//! A host offers a built-in ACP agent only when its command is found; a
//! person's own `[agents.<id>]` entry in the config adds an agent or, under
//! a built-in's id, replaces it. Claude's and Codex's ids no entry takes.
//!
//! The ACP agents' commands are the ones their makers publish for ACP
//! clients, as listed in the official ACP registry. The registry's own
//! Antigravity entry downloads a separate server binary; the `agy` command
//! people already have serves ACP itself, so that is the one used.

use crate::Kind;

/// One provider amux can run without configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Provider {
    /// Its id: the provider string on the wire, the key of its remembered
    /// picks and, for an ACP agent, of its `[agents.<id>]` config entry.
    pub id: &'static str,
    /// How its agents run, and so how a host asks what it offers with no
    /// agent running: through Claude's or Codex's own integration, or as an
    /// ACP agent asked `initialize`.
    pub kind: Kind,
    /// What people call it.
    pub name: &'static str,
    /// The program, looked up on the daemon's PATH.
    pub command: &'static str,
    /// The arguments that make an ACP agent's program serve ACP on its
    /// stdio. None for Claude and Codex, whose arguments the agent process
    /// chooses each time it starts one.
    pub args: &'static [&'static str],
    /// What a person does to sign in. For an ACP agent, for when the
    /// agent's own sign-in methods do not say: each checked against the
    /// program's own help.
    pub sign_in_hint: &'static str,
}

/// Claude Code's provider id.
pub const CLAUDE: &str = "claude";
/// Codex's provider id.
pub const CODEX: &str = "codex";

/// Every provider amux knows: Claude, Codex, then the built-in ACP agents
/// in the order a host lists them.
pub static PROVIDERS: [Provider; 5] = [
    Provider {
        id: CLAUDE,
        kind: Kind::Claude,
        name: "Claude",
        command: "claude",
        args: &[],
        sign_in_hint: "Run claude and sign in with /login.",
    },
    Provider {
        id: CODEX,
        kind: Kind::Codex,
        name: "Codex",
        command: "codex",
        args: &[],
        sign_in_hint: "Run codex login.",
    },
    Provider {
        id: "antigravity",
        kind: Kind::Acp,
        name: "Antigravity",
        command: "agy",
        args: &["acp"],
        // `agy --help` lists no sign-in command: the program asks for one
        // when it starts signed out.
        sign_in_hint: "Run agy and sign in when it asks.",
    },
    Provider {
        id: "opencode",
        kind: Kind::Acp,
        name: "OpenCode",
        command: "opencode",
        args: &["acp"],
        sign_in_hint: "Run `opencode auth login`.",
    },
    Provider {
        id: "grok",
        kind: Kind::Acp,
        name: "Grok",
        command: "grok",
        args: &["agent", "stdio"],
        sign_in_hint: "Run `grok login`.",
    },
];

/// The provider amux knows by this id, if it knows one.
pub fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|provider| provider.id == id)
}

/// Claude's entry.
pub fn claude() -> &'static Provider {
    &PROVIDERS[0]
}

/// Codex's entry.
pub fn codex() -> &'static Provider {
    &PROVIDERS[1]
}

/// Claude and Codex: the providers amux runs through their own
/// integrations, which every host lists and no config entry replaces.
pub fn own() -> impl Iterator<Item = &'static Provider> {
    PROVIDERS
        .iter()
        .filter(|provider| provider.kind != Kind::Acp)
}

/// Claude's or Codex's entry by its id; None for any other.
pub fn own_provider(id: &str) -> Option<&'static Provider> {
    provider(id).filter(|provider| provider.kind != Kind::Acp)
}

/// The kind a host runs the provider with this id as: Claude and Codex by
/// their own, any other as an ACP agent.
pub fn kind_of(id: &str) -> Kind {
    own_provider(id).map_or(Kind::Acp, |own| own.kind)
}

/// The ACP agents amux ships.
pub fn built_ins() -> impl Iterator<Item = &'static Provider> {
    PROVIDERS
        .iter()
        .filter(|provider| provider.kind == Kind::Acp)
}

/// The built-in ACP agent with this id, if there is one.
pub fn built_in(id: &str) -> Option<&'static Provider> {
    provider(id).filter(|provider| provider.kind == Kind::Acp)
}

/// The most characters an agent's id has.
pub const ID_MOST: usize = 64;

/// Why `id` is not shaped as an agent's id can be, if it is not: what a
/// config entry's key and a spawn call's agent are both held to.
pub fn shape_problem(id: &str) -> Option<String> {
    let characters = id.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
    });
    let starts = id
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    (!characters || !starts || id.len() > ID_MOST).then(|| {
        format!(
            "an agent's id is at most {ID_MOST} lowercase letters, digits, hyphens and \
             underscores, starting with a letter or digit"
        )
    })
}

/// The name people see for a provider amux knows by its id, for when no
/// host's entry names it: a client relaunched with the agent's host gone,
/// or one whose host has not listed its agents yet. None for an id amux
/// does not know, such as one a person's config added.
pub fn display_name(id: &str) -> Option<&'static str> {
    provider(id).map(|provider| provider.name)
}

/// What people call `id` where no host's entry names it: its known name,
/// else the id itself.
pub fn name_or_id(id: &str) -> &str {
    display_name(id).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every provider has a name people see; an id a person's config added
    /// is its own name.
    #[test]
    fn known_ids_have_display_names() {
        assert_eq!(name_or_id(CLAUDE), "Claude");
        assert_eq!(name_or_id(CODEX), "Codex");
        for provider in &PROVIDERS {
            assert_eq!(display_name(provider.id), Some(provider.name));
        }
        assert_eq!(display_name("my-own-agent"), None);
        assert_eq!(name_or_id("my-own-agent"), "my-own-agent");
    }

    /// Claude's and Codex's entries are found by their ids and kinds, and
    /// are the only ones not run as ACP agents; every id is one an agent
    /// may have, and no two are alike.
    #[test]
    fn the_list_is_consistent() {
        assert_eq!((claude().id, claude().kind), (CLAUDE, Kind::Claude));
        assert_eq!((codex().id, codex().kind), (CODEX, Kind::Codex));
        assert_eq!(
            own().map(|provider| provider.id).collect::<Vec<_>>(),
            [CLAUDE, CODEX]
        );
        assert_eq!(
            built_ins().map(|provider| provider.id).collect::<Vec<_>>(),
            ["antigravity", "opencode", "grok"]
        );
        assert!(own_provider("grok").is_none() && built_in(CLAUDE).is_none());
        for (at, provider) in PROVIDERS.iter().enumerate() {
            assert_eq!(shape_problem(provider.id), None, "{}", provider.id);
            assert!(
                PROVIDERS[..at]
                    .iter()
                    .all(|before| before.id != provider.id),
                "{} is listed twice",
                provider.id
            );
            assert_eq!(
                provider.args.is_empty(),
                provider.kind != Kind::Acp,
                "{}: only an ACP agent's program is started with arguments the list gives",
                provider.id
            );
        }
    }
}
