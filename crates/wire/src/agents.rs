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
    /// The command that does it, for a person to run on another device.
    pub sign_in_command: &'static str,
    pub signs_in: SignsIn,
    /// How sandboxes come by its sign-in.
    pub in_sandboxes: SandboxSignIn,
    /// The command of its own that updates it.
    pub update: &'static str,
    /// Where a person installs it, the provider's own page; setup opens it
    /// when the program is not found. amux installs nothing itself. Empty
    /// for an ACP agent, which a host lists only once its program is found.
    pub install_url: &'static str,
    /// The provider's own page where a person ends the sign-in of a device
    /// they lost, and what to do there. Empty where amux knows of none.
    pub sign_out_url: &'static str,
    pub sign_out_hint: &'static str,
    /// What it is drawn in where a chart tells providers apart, as sRGB
    /// `0xRRGGBB`: at least 3:1 against a light and a dark card.
    pub colour: u32,
}

/// What a person meets when amux runs a program's own sign-in for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignsIn {
    /// A page, and a code to give it.
    Code,
    /// A page, which may end with a code to bring back.
    Page,
    /// Questions only a terminal can ask: they run its command.
    Terminal,
}

/// How sandboxes come by a program's sign-in. It turns on what the provider
/// lets several machines do with one, which only trying it tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxSignIn {
    /// All of them have the one made for them.
    Shared,
    /// All of them have it but for what gets the next one, which can be used
    /// once: the computer it was made on does that.
    Renewed,
    /// Each signs in by itself, from its chat, and nothing is shared.
    Each,
    /// They have the API keys the program reads, where there are any, and it
    /// works without.
    Keys,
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
        sign_in_command: "claude auth login",
        signs_in: SignsIn::Page,
        in_sandboxes: SandboxSignIn::Shared,
        update: "update",
        install_url: "https://code.claude.com/docs/en/setup",
        sign_out_url: "https://claude.ai/settings/account",
        sign_out_hint: "Sign out everywhere on Claude’s page, then sign in again here.",
        colour: 0xD97757,
    },
    Provider {
        id: CODEX,
        kind: Kind::Codex,
        name: "Codex",
        command: "codex",
        args: &[],
        sign_in_hint: "Run codex login.",
        sign_in_command: "codex login",
        signs_in: SignsIn::Code,
        in_sandboxes: SandboxSignIn::Renewed,
        update: "update",
        install_url: "https://developers.openai.com/codex/cli",
        sign_out_url: "https://chatgpt.com/#settings/Security",
        sign_out_hint: "Sign out of all devices on ChatGPT’s page, then sign in again here.",
        colour: 0x338CF0,
    },
    Provider {
        id: "antigravity",
        kind: Kind::Acp,
        name: "Antigravity",
        command: "agy",
        args: &["acp"],
        sign_in_hint: "Run `agy login`.",
        sign_in_command: "agy login",
        signs_in: SignsIn::Page,
        in_sandboxes: SandboxSignIn::Shared,
        update: "update",
        install_url: "",
        sign_out_url: "https://myaccount.google.com/connections",
        sign_out_hint: "Remove Antigravity’s access on Google’s page, then sign in again here.",
        colour: 0x00A380,
    },
    Provider {
        id: "opencode",
        kind: Kind::Acp,
        name: "OpenCode",
        command: "opencode",
        args: &["acp"],
        sign_in_hint: "Run `opencode auth login`.",
        sign_in_command: "opencode auth login",
        signs_in: SignsIn::Terminal,
        in_sandboxes: SandboxSignIn::Keys,
        update: "upgrade",
        install_url: "",
        sign_out_url: "",
        sign_out_hint: "",
        colour: 0x9A72E0,
    },
    Provider {
        id: "grok",
        kind: Kind::Acp,
        name: "Grok",
        command: "grok",
        args: &["agent", "stdio"],
        sign_in_hint: "Run `grok login`.",
        sign_in_command: "grok login",
        signs_in: SignsIn::Code,
        in_sandboxes: SandboxSignIn::Shared,
        update: "update",
        install_url: "",
        sign_out_url: "",
        sign_out_hint: "",
        colour: 0xB83280,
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

/// A model's id read as a name, where no provider names it:
/// "claude-opus-4-1-20250805" reads "Opus 4.1", "claude-opus-5[1m]" reads
/// "Opus 5" and "gpt-5.1-codex-max" reads "GPT-5.1 Codex Max". Claude's
/// family prefix, a trailing date and a bracketed variant go, and version
/// numbers join with dots. An id of no recognisable shape, a path such as
/// "opencode/big-pickle" among them, stays as it is.
pub fn model_name(id: &str) -> String {
    let digits = |part: &str| part.chars().all(|c| c.is_ascii_digit());
    let numeric = |part: &str| part.chars().all(|c| c.is_ascii_digit() || c == '.');
    let base = match id.split_once('[') {
        Some((base, _)) if id.ends_with(']') => base,
        _ => id,
    };
    let mut parts: Vec<&str> = base.split('-').filter(|part| !part.is_empty()).collect();
    if parts
        .last()
        .is_some_and(|last| last.len() == 8 && digits(last))
    {
        parts.pop();
    }
    let mut words: Vec<String> = Vec::new();
    match parts.as_slice() {
        [] => return id.to_owned(),
        _ if id.contains('/') => return id.to_owned(),
        ["claude", _, ..] => {
            parts.remove(0);
        }
        ["gpt", version, ..] if numeric(version) => {
            words.push(format!("GPT-{version}"));
            parts.drain(..2);
        }
        ["gpt", ..] => {
            words.push("GPT".to_owned());
            parts.remove(0);
        }
        _ => {}
    }
    for part in parts {
        match words.last_mut() {
            Some(last) if numeric(part) && last.ends_with(|c: char| c.is_ascii_digit()) => {
                last.push('.');
                last.push_str(part);
            }
            // OpenAI's o-series is written small.
            _ if part.strip_prefix('o').is_some_and(digits) => words.push(part.to_owned()),
            _ => {
                let mut chars = part.chars();
                let first = chars.next().map(|first| first.to_ascii_uppercase());
                words.push(first.into_iter().chain(chars).collect());
            }
        }
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_ids_read_as_names() {
        for (id, name) in [
            ("claude-opus-4-1-20250805", "Opus 4.1"),
            ("claude-opus-5[1m]", "Opus 5"),
            ("claude-haiku-4-5-20251001", "Haiku 4.5"),
            ("opus", "Opus"),
            ("gpt-5-codex", "GPT-5 Codex"),
            ("gpt-5.1-codex-max", "GPT-5.1 Codex Max"),
            ("gemini-3.8-flash-high", "Gemini 3.8 Flash High"),
            ("o3", "o3"),
            ("opencode/big-pickle", "opencode/big-pickle"),
            ("", ""),
        ] {
            assert_eq!(model_name(id), name);
        }
    }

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

/// An argument after `--` that amux sets itself, and what to write instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReservedArg {
    /// The argument as given, without any value.
    pub given: String,
    /// The `amux new` flag that does what the argument meant.
    pub use_instead: &'static str,
}

impl ReservedArg {
    /// The refusal every client shows.
    pub fn words(&self) -> String {
        format!(
            "amux sets {} itself, since it owns the agent's conversation: {}",
            self.given, self.use_instead
        )
    }
}

/// The first of `args`, given for `provider`'s program, that amux sets
/// itself: Claude's session flags, in either `--flag value` or
/// `--flag=value` form. Codex's and ACP agents' arguments carry no session.
pub fn reserved_provider_arg(provider: &str, args: &[String]) -> Option<ReservedArg> {
    if provider != CLAUDE {
        return None;
    }
    args.iter().find_map(|arg| {
        let flag = arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag);
        let use_instead = match flag {
            "--resume" | "-r" => "continue a chat with `amux new claude --resume SESSION_ID`",
            "--continue" | "-c" => "continue the folder's newest chat with `amux new claude --continue`",
            "--session-id" | "--fork-session" => {
                "amux names each agent's session; continue a chat with `amux new claude --resume SESSION_ID`"
            }
            _ => return None,
        };
        Some(ReservedArg {
            given: flag.to_owned(),
            use_instead,
        })
    })
}

#[cfg(test)]
mod reserved_tests {
    use super::*;

    fn args(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    /// Every session flag of Claude's, in both spellings, is refused with
    /// the `amux new` flag that does what it meant; anything else passes.
    #[test]
    fn claudes_session_flags_are_amuxs_own() {
        for (given, flag, instead) in [
            (&["--resume", "abc"][..], "--resume", "--resume SESSION_ID"),
            (&["-r", "abc"], "-r", "--resume SESSION_ID"),
            (&["--resume=abc"], "--resume", "--resume SESSION_ID"),
            (&["--model", "x", "--continue"], "--continue", "--continue"),
            (&["-c"], "-c", "--continue"),
            (&["--session-id=1"], "--session-id", "--resume SESSION_ID"),
            (&["--fork-session"], "--fork-session", "--resume SESSION_ID"),
        ] {
            let reserved = reserved_provider_arg(CLAUDE, &args(given)).unwrap();
            assert_eq!(reserved.given, flag);
            assert!(reserved.words().contains(instead), "{}", reserved.words());
        }
        assert_eq!(
            reserved_provider_arg(CLAUDE, &args(&["--model", "opus", "--verbose"])),
            None
        );
    }

    /// Codex's `-c` sets a config key, and ACP agents take no arguments
    /// here: neither is a session flag.
    #[test]
    fn other_providers_have_no_reserved_args() {
        assert_eq!(
            reserved_provider_arg(CODEX, &args(&["-c", "model=x"])),
            None
        );
    }
}
