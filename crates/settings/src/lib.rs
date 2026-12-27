pub mod agents;
pub mod edit;
pub mod experiments;

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;
pub use wire::HostName;

fn xdg_dir(env_var: &str, default_suffix: &str) -> PathBuf {
    if let Ok(value) = std::env::var(env_var) {
        return PathBuf::from(value);
    }
    // Windows keeps a user's settings under APPDATA, and the rest under
    // LOCALAPPDATA.
    let base = if !cfg!(windows) {
        None
    } else if default_suffix.starts_with(".config") {
        std::env::var("APPDATA").ok()
    } else {
        std::env::var("LOCALAPPDATA")
            .ok()
            .or_else(|| std::env::var("APPDATA").ok())
    };
    if let Some(base) = base {
        return PathBuf::from(base);
    }
    os::paths::home_dir()
        .map(|home| home.join(default_suffix))
        .unwrap_or_else(|| PathBuf::from(default_suffix))
}

fn amux_xdg_dir(env_var: &str, default_suffix: &str) -> PathBuf {
    xdg_dir(env_var, default_suffix).join("amux")
}

fn default_data_dir() -> PathBuf {
    amux_xdg_dir("XDG_DATA_HOME", ".local/share")
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Invalid(String),
    /// A key the edit would go under is set to a value, not a table, so
    /// there is nowhere to put it.
    #[error("{key} = {value} is not a table, so {setting} cannot go under it")]
    InTheWay {
        /// The key in the way, dotted.
        key: String,
        /// What the file sets it to, as TOML.
        value: String,
        /// The key the edit was for.
        setting: String,
    },
}

/// The amux account service a profile signs in to unless told otherwise.
pub const DEFAULT_CLOUD_URL: &str = "https://amux.sh";

/// The name a host goes by when the config names none: the computer's own
/// name ([`os::system::computer_name`]: the Mac's Computer Name where there
/// is one, otherwise the system hostname without its mDNS `.local`
/// suffix). On a Mac this runs a subprocess, so the daemon resolves it
/// once at start. A system name that is no host name (a long one, say) is
/// made the nearest one rather than refused: a host must start with no
/// configuration.
pub fn default_host_name() -> HostName {
    HostName::lossy(&os::system::computer_name().unwrap_or_else(|| "unknown".to_string()))
}

/// The host name a configured `host_name` is, or why it is none.
pub fn validate_host_name(host_name: &str) -> Result<HostName, ConfigError> {
    HostName::parse(host_name).map_err(|error| ConfigError::Invalid(format!("host_name: {error}")))
}

/// The front door's file name in the root.
pub const FRONT_DOOR: &str = "amux.sock";

/// A control-key leader parsed from the `ctrl+<char>` format (e.g. `ctrl+a`).
#[derive(Debug, Clone)]
pub struct LeaderKey {
    /// The lowercase character (e.g. 'a' for ctrl+a)
    pub char: u8,
}

impl LeaderKey {
    fn parse(s: &str) -> std::result::Result<Self, String> {
        let s = s.trim();
        let lower = s.to_ascii_lowercase();
        let ch = lower
            .strip_prefix("ctrl+")
            .ok_or_else(|| format!("invalid leader key '{s}': expected 'ctrl+<a-z>'"))?;
        if ch.len() != 1 {
            return Err(format!(
                "invalid leader key '{s}': expected single character after 'ctrl+'"
            ));
        }
        let byte = ch.as_bytes()[0];
        if !byte.is_ascii_lowercase() {
            return Err(format!("invalid leader key '{s}': expected 'ctrl+<a-z>'"));
        }
        Ok(Self { char: byte })
    }
}

impl Default for LeaderKey {
    fn default() -> Self {
        Self { char: b'a' }
    }
}

impl fmt::Display for LeaderKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ctrl+{}", self.char as char)
    }
}

impl Serialize for LeaderKey {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for LeaderKey {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        LeaderKey::parse(&s).map_err(serde::de::Error::custom)
    }
}

/// Keybind configuration
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Keybinds {
    /// Leader key prefix for keybinds (default: ctrl+a)
    pub leader: LeaderKey,
}

/// Whether the supervisor installs releases itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Updates {
    Auto,
    Manual,
}

/// Which release manifest the supervisor follows. Nightly is main's newest
/// build that passed CI's full run, for people who asked for it, so it is
/// never the default; it sends usage counts and reports
/// ([`InstallationConfig::nightly_needs`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Nightly,
}

/// Local-network discovery.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscoverySettings {
    /// Matched exactly against other daemons' advertised scope: a daemon
    /// lists only candidates in its own scope. Empty for real machines; a
    /// worktree or a test network sets its own so it never meets them.
    pub scope: String,
}

/// How long an idle parentless agent waits before stopping its provider
/// process; the next message resumes it. Zero (`"0"` or `"off"`) disables
/// suspension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuspendAfter(pub Duration);

impl SuspendAfter {
    /// The delay when the config gives none (30 minutes).
    pub const DEFAULT: Self = Self(Duration::from_secs(30 * 60));

    /// Never suspend idle agents.
    pub const OFF: Self = Self(Duration::ZERO);

    /// Parses `"off"`, `"0"`, or a human duration such as `"30m"`, `"1h 30m"`,
    /// `"90s"`, or `"1500ms"`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let trimmed = text.trim();
        if trimmed.eq_ignore_ascii_case("off") || trimmed == "0" {
            return Ok(Self::OFF);
        }
        parse_duration(trimmed).map(Self)
    }

    /// The delay in milliseconds, as `AgentSpec.suspend_after_ms` carries it
    /// (`0` never suspends).
    pub fn after_ms(self) -> u64 {
        u64::try_from(self.0.as_millis()).unwrap_or(u64::MAX)
    }
}

impl Default for SuspendAfter {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for SuspendAfter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_zero() {
            return f.write_str("off");
        }
        if self.0.subsec_nanos() != 0 {
            return write!(f, "{}ms", self.0.as_millis());
        }
        let secs = self.0.as_secs();
        if secs.is_multiple_of(3600) {
            write!(f, "{}h", secs / 3600)
        } else if secs.is_multiple_of(60) {
            write!(f, "{}m", secs / 60)
        } else {
            write!(f, "{secs}s")
        }
    }
}

impl Serialize for SuspendAfter {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for SuspendAfter {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        SuspendAfter::parse(&text).map_err(serde::de::Error::custom)
    }
}

fn parse_duration(text: &str) -> Result<Duration, String> {
    let mut total = Duration::ZERO;
    let mut rest = text.trim();
    if rest.is_empty() {
        return Err("it is empty".to_owned());
    }
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if digits == 0 {
            return Err(format!("{text:?} does not start each part with a number"));
        }
        let number: u64 = rest[..digits]
            .parse()
            .map_err(|_| format!("{text:?} has a number too large"))?;
        rest = rest[digits..].trim_start();
        let letters = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let unit = match &rest[..letters] {
            "ms" | "msec" | "millis" => Duration::from_millis(1),
            "s" | "sec" | "secs" | "second" | "seconds" => Duration::from_secs(1),
            "m" | "min" | "mins" | "minute" | "minutes" => Duration::from_secs(60),
            "h" | "hr" | "hrs" | "hour" | "hours" => Duration::from_secs(60 * 60),
            "d" | "day" | "days" => Duration::from_secs(24 * 60 * 60),
            "" => return Err(format!("{text:?} gives a number without its unit")),
            unit => {
                return Err(format!(
                    "{text:?} has a unit this build does not know: {unit}"
                ));
            }
        };
        let part = u32::try_from(number)
            .ok()
            .and_then(|number| unit.checked_mul(number))
            .ok_or_else(|| format!("{text:?} is too long"))?;
        total = total
            .checked_add(part)
            .ok_or_else(|| format!("{text:?} is too long"))?;
        rest = rest[letters..].trim_start();
    }
    Ok(total)
}

/// What each agent process is started with, copied into its spec at spawn.
/// A change affects the next spawn or resume, never a running agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    /// How long an agent keeps running after its daemon disappears before
    /// it drains and exits. Basis: minutes, enough to ride out a daemon
    /// update or crash restart.
    pub grace_secs: u64,
    /// How long an orphaned agent waits on an open ask while draining.
    /// Basis: minutes, the same order as the grace.
    pub drain_secs: u64,
    /// The interpreter's facts ring: its whole size, split across the two
    /// segments it keeps. Basis: 2–4 MB, enough to replay recent history
    /// into a dump without keeping a second transcript.
    pub facts_ring_mib: u64,
    /// How long an idle parentless agent waits before stopping its provider
    /// process; the next message resumes it. `"0"` or `"off"` disables
    /// suspension.
    pub suspend_after: SuspendAfter,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            grace_secs: 300,
            drain_secs: 300,
            facts_ring_mib: 4,
            suspend_after: SuspendAfter::DEFAULT,
        }
    }
}

/// How a new agent starts on this host. amux ships no model or effort of its
/// own: unset, the provider's own settings decide. A person's pick in amux's
/// chat is kept here, per agent.
///
/// In the file each agent's picks are a table under its provider id:
/// `[new_agent.claude]`, `[new_agent.codex]`, `[new_agent.opencode]`. Model,
/// effort and permission are kept; mode (e.g. plan) is not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewAgentSettings {
    /// Each agent's remembered picks, by its provider id. An agent with
    /// nothing remembered has no entry.
    pub agents: std::collections::BTreeMap<String, NewAgentDefaults>,
}

impl NewAgentSettings {
    /// What a new agent of `provider` starts with: its remembered picks, or
    /// none.
    pub fn of(&self, provider: &str) -> NewAgentDefaults {
        self.agents.get(provider).cloned().unwrap_or_default()
    }

    /// Remembers `defaults` for `provider`, forgetting the agent's entry
    /// once it holds nothing.
    pub fn set(&mut self, provider: &str, defaults: NewAgentDefaults) {
        if defaults == NewAgentDefaults::default() {
            self.agents.remove(provider);
        } else {
            self.agents.insert(provider.to_owned(), defaults);
        }
    }
}

impl Serialize for NewAgentSettings {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        self.agents.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for NewAgentSettings {
    /// Read whole and then entry by entry ([`NewAgentSettings::read`]), so
    /// a value no build reads skips that value with a warning and never
    /// stops amux starting.
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let value = toml::Value::deserialize(deserializer)?;
        Ok(Self::read(&value).0)
    }
}

impl NewAgentSettings {
    /// The picks `[new_agent]` holds, and each key in it this build reads
    /// nothing from, dotted: a value that is not an agent's table, a pick
    /// that is not a string, a mode (never remembered), or any key a later
    /// build may add. Each is skipped by itself.
    fn read(value: &toml::Value) -> (Self, Vec<String>) {
        let mut settings = Self::default();
        let mut ignored = Vec::new();
        let Some(tables) = value.as_table() else {
            ignored.push("new_agent".to_owned());
            return (settings, ignored);
        };
        for (provider, table) in tables {
            // Claude's, Codex's, or any id an ACP agent may have.
            let known = wire::agents::shape_problem(provider).is_none();
            let Some(table) = table.as_table().filter(|_| known) else {
                ignored.push(format!("new_agent.{provider}"));
                continue;
            };
            let mut defaults = NewAgentDefaults::default();
            for (key, value) in table {
                let read = match (key.as_str(), value) {
                    ("model", toml::Value::String(model)) => {
                        defaults.model = Some(model.clone());
                        true
                    }
                    ("effort", toml::Value::String(effort)) => {
                        defaults.effort = Some(effort.clone());
                        true
                    }
                    ("permission", toml::Value::String(permission)) => {
                        defaults.permission = Some(permission.clone());
                        true
                    }
                    _ => false,
                };
                if !read {
                    ignored.push(format!("new_agent.{provider}.{key}"));
                }
            }
            settings.set(provider, defaults);
        }
        (settings, ignored)
    }
}

/// One agent's remembered starting model, effort and permission, in the
/// agent's own words: a Claude alias, a Codex model id or an ACP agent's
/// model value, the effort, and the permission as the agent names them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewAgentDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
}

/// Where the palette comes from: the terminal amux was started in, or a
/// shipped theme name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeSetting {
    /// Derived from what the terminal reports about its own colours, with
    /// the shipped dark palette as the fallback for a terminal that does
    /// not answer.
    #[default]
    Terminal,
    Dark,
    Light,
}

/// The terminal colour capability preference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorSetting {
    #[default]
    Auto,
    TrueColor,
    Ansi,
}

/// Client UI configuration (the TUI; future desktop clients read the same
/// keys).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    /// The palette: the terminal's own colours, or the shipped dark or
    /// light theme.
    pub theme: ThemeSetting,
    /// Whether to detect, force, or disable truecolor output.
    pub color: ColorSetting,
}

/// Preferences shared by every profile in an installation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallationConfig {
    /// What paired hosts and the phone call this machine. Absent means
    /// [`default_host_name`], resolved once by the daemon.
    pub host_name: Option<String>,
    /// The folders new-agent pickers offer first, on this machine and from
    /// every paired device. A leading `~/` is the home directory.
    pub repositories: Vec<PathBuf>,
    /// Whether amux starts when the person logs in: the login item that
    /// runs `amux supervise`, written or removed when this changes. Only an
    /// install with a supervisor has one.
    pub start_at_login: bool,
    /// Whether this install runs the daemon under `amux supervise`. A host
    /// whose service manager runs `amux daemon` directly sets it false.
    pub supervisor: bool,
    /// Whether the supervisor also installs releases. Absent means `auto`
    /// under a supervisor and `manual` without one; `auto` without a
    /// supervisor is an error. Read it through [`InstallationConfig::updates`].
    pub updates: Option<Updates>,
    pub channel: Channel,
    /// Whether amux keeps the machine awake: on power whenever it runs, on
    /// battery only while an agent is working.
    pub keep_awake: bool,
    /// Whether a published build sends product analytics to amux.sh. The
    /// `DO_NOT_TRACK` environment variable turns it off as well.
    pub telemetry: bool,
    /// Whether crashes, and the reports amux writes when one of its checks
    /// breaks, are sent on their own, signed in or not. A report holds the
    /// records of what amux's parts concluded and amux's own masked logs, a
    /// crash only where amux stopped: never what anybody wrote; still, only
    /// a person turns this on.
    pub auto_reports: bool,
    pub ui: UiSettings,
    pub keybinds: Keybinds,
    pub new_agent: NewAgentSettings,
    /// Where the installation keeps its data: profiles, stores, reports.
    pub root: PathBuf,
    /// Where amux keeps the locks that say it is running. Absent means the
    /// root. A sandbox has them in memory: its provider may put another disk
    /// under the root while amux runs, and a lock there would then keep
    /// nobody out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locks: Option<PathBuf>,
    /// Where channel manifests live: the supervisor reads
    /// `<releases_url>/<channel>.json`.
    pub releases_url: String,
    pub discovery: DiscoverySettings,
    pub agent: AgentSettings,
    /// The experiments switched on, and each one's own table. Read when the
    /// daemon starts; a change takes effect at the next start.
    pub experiments: experiments::ExperimentSettings,
    /// The agent programs a person added, or built-in ones they run
    /// differently, as `[agents.<id>]` entries. Read through
    /// [`agents::AgentTables::read`], which skips a broken entry with a
    /// warning.
    #[serde(skip_serializing_if = "agents::AgentTables::is_empty")]
    pub agents: agents::AgentTables,
    #[serde(skip)]
    pub path: Option<PathBuf>,
    /// Keys the file set that this version does not know, as dotted paths.
    /// They are ignored rather than refused, so one file still starts an
    /// older or newer amux; whoever loads the file warns about them.
    #[serde(skip)]
    pub ignored: Vec<String>,
}

impl Default for InstallationConfig {
    fn default() -> Self {
        Self {
            host_name: None,
            repositories: Vec::new(),
            start_at_login: false,
            supervisor: true,
            updates: None,
            channel: Channel::default(),
            keep_awake: true,
            telemetry: true,
            auto_reports: false,
            ui: UiSettings::default(),
            keybinds: Keybinds::default(),
            new_agent: NewAgentSettings::default(),
            root: default_data_dir(),
            locks: None,
            releases_url: format!("{DEFAULT_CLOUD_URL}/releases"),
            discovery: DiscoverySettings::default(),
            agent: AgentSettings::default(),
            experiments: experiments::ExperimentSettings::default(),
            agents: agents::AgentTables::default(),
            path: None,
            ignored: Vec::new(),
        }
    }
}

impl InstallationConfig {
    pub fn default_path() -> PathBuf {
        amux_xdg_dir("XDG_CONFIG_HOME", ".config").join("config.toml")
    }

    /// Parses installation TOML, refusing an impossible supervisor and
    /// updates pair. Unknown keys are collected in
    /// [`ignored`](Self::ignored).
    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        let mut ignored = Vec::new();
        let invalid = |error: toml::de::Error| ConfigError::Invalid(error.to_string());
        let document = toml::Deserializer::parse(text).map_err(invalid)?;
        let mut config: Self =
            serde_ignored::deserialize(document, |key| ignored.push(key.to_string()))
                .map_err(invalid)?;
        // The keys under `[experiments]` are collected whole, so the ones
        // this build reads nothing from are named here.
        ignored.extend(config.experiments.ignored_keys());
        // So is each agent's entry, so a broken one skips only itself.
        ignored.extend(config.agents.ignored_keys());
        // And each agent's remembered picks, for the same reason.
        if let Ok(document) = text.parse::<toml::Table>()
            && let Some(new_agent) = document.get("new_agent")
        {
            ignored.extend(NewAgentSettings::read(new_agent).1);
        }
        ignored.sort();
        config.ignored = ignored;
        config.updates()?;
        Ok(config)
    }

    /// The effective updates mode; `auto` without a supervisor is an error,
    /// since only a supervisor installs releases.
    pub fn updates(&self) -> Result<Updates, ConfigError> {
        match (self.supervisor, self.updates) {
            (false, Some(Updates::Auto)) => Err(ConfigError::Invalid(
                "updates = \"auto\" needs supervisor = true; without a supervisor, updates are deploys (updates = \"manual\")".into(),
            )),
            (_, Some(updates)) => Ok(updates),
            (true, None) => Ok(Updates::Auto),
            (false, None) => Ok(Updates::Manual),
        }
    }

    pub fn from_file(path: &Path) -> Result<Self, ConfigError> {
        let path = absolute_path(path, &std::env::current_dir()?)?;
        let text = std::fs::read_to_string(&path)?;
        let mut config = Self::from_toml(&text)
            .map_err(|error| ConfigError::Invalid(format!("{}: {error}", path.display())))?;
        let base = path.parent().unwrap();
        config.root = absolute_path(&config.root, base)?;
        if let Some(locks) = &mut config.locks {
            *locks = absolute_path(locks, base)?;
        }
        config.path = Some(path);
        config.validate()?;
        Ok(config)
    }

    /// Checks what parsing alone cannot: the supervisor and updates pair
    /// and the host name.
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.updates()?;
        match &self.host_name {
            Some(host_name) => validate_host_name(host_name).map(drop),
            None => Ok(()),
        }
    }

    /// The folder of the supervisor's lock and the daemon's.
    pub fn locks(&self) -> &Path {
        self.locks.as_deref().unwrap_or(&self.root)
    }

    /// The front door, where `InstallationService` answers: `amux.sock` in
    /// the root, so whoever finds the root finds the daemon. A path too long
    /// for a Unix socket address is reached through a short link, and on
    /// Windows the file names the pipe the daemon listens on; both ends
    /// derive the same address from the path
    /// (`agent_dir::local_socket`).
    pub fn front_door(&self) -> PathBuf {
        self.root.join(FRONT_DOOR)
    }

    /// The name this host goes by: the configured one, else
    /// [`default_host_name`]. A configured name [`Self::validate`] refuses
    /// is taken as the nearest host name to it.
    pub fn host_name(&self) -> HostName {
        match &self.host_name {
            Some(host_name) => HostName::lossy(host_name),
            None => default_host_name(),
        }
    }

    /// The repository list with a leading `~/` made the home directory.
    pub fn repositories(&self) -> Vec<PathBuf> {
        let home = os::paths::home_dir();
        self.repositories
            .iter()
            .map(|path| match (path.strip_prefix("~"), &home) {
                (Ok(rest), Some(home)) => home.join(rest),
                _ => path.clone(),
            })
            .collect()
    }

    /// The configured channel as the manifests name it.
    pub fn channel_name(&self) -> &'static str {
        match self.channel {
            Channel::Stable => "stable",
            Channel::Nightly => "nightly",
        }
    }

    /// The manifest the supervisor follows for the configured channel.
    pub fn manifest_url(&self) -> String {
        format!(
            "{}/{}.json",
            self.releases_url.trim_end_matches('/'),
            self.channel_name()
        )
    }

    /// The settings nightly builds need that this config has off, by key;
    /// empty on stable. A nightly is judged by the usage counts and reports
    /// the machines running it send, so the nightly channel is for an
    /// install that sends both. A file edited by hand into breaking this
    /// still reads: only a change through `amux config` or a settings
    /// screen is refused ([`Self::nightly_refusal`]).
    pub fn nightly_needs(&self) -> Vec<&'static str> {
        if self.channel != Channel::Nightly {
            return Vec::new();
        }
        [
            ("telemetry", self.telemetry),
            ("auto_reports", self.auto_reports),
        ]
        .into_iter()
        .filter(|(_, on)| !on)
        .map(|(key, _)| key)
        .collect()
    }

    /// Why a change of the keys `changed` that leaves this config must be
    /// refused, in words that say what to do instead: turning nightly on
    /// with either setting off, or either off while on nightly.
    pub fn nightly_refusal(&self, changed: &[&str]) -> Option<String> {
        let needs = self.nightly_needs();
        if needs.is_empty() || !changed.iter().any(|key| NIGHTLY_KEYS.contains(key)) {
            return None;
        }
        let off: Vec<&str> = needs
            .iter()
            .copied()
            .filter(|key| changed.contains(key))
            .collect();
        // A change that turns nothing the channel needs off (turning one of
        // them on, say) only brings the file nearer to what nightly needs.
        if !changed.contains(&"channel") && off.is_empty() {
            return None;
        }
        Some(if changed.contains(&"channel") {
            let commands: Vec<String> = needs
                .iter()
                .map(|key| format!("`amux config set {key} true`"))
                .collect();
            format!(
                "nightly builds send usage counts and reports, so the nightly channel needs {} \
                 on; turn {} on first ({})",
                needs.join(" and "),
                if needs.len() == 1 { "it" } else { "them" },
                commands.join(", ")
            )
        } else {
            format!(
                "nightly builds send usage counts and reports, so {} stays on while the channel \
                 is nightly; switch to stable first (`amux config set channel stable`)",
                off.join(" and ")
            )
        })
    }
}

/// The keys nightly's rule is about ([`InstallationConfig::nightly_needs`]).
pub const NIGHTLY_KEYS: [&str; 3] = ["channel", "telemetry", "auto_reports"];

/// Whether `key` is an agent's remembered pick, `new_agent.<id>.model` or
/// `new_agent.<id>.effort`: Claude's and Codex's are among
/// [`installation_keys`], and an ACP agent's, for any id an agent may have,
/// is taken too.
pub fn is_new_agent_key(key: &str) -> bool {
    let Some(rest) = key.strip_prefix("new_agent.") else {
        return false;
    };
    match rest.rsplit_once('.') {
        Some((id, "model" | "effort" | "permission")) => wire::agents::shape_problem(id).is_none(),
        _ => false,
    }
}

/// Every key the installation's file takes, dotted as `amux config` names
/// them, in alphabetical order: the leaves of a default config, and the
/// ones absent until set. An ACP agent's remembered picks are keys too, by
/// its id ([`is_new_agent_key`]).
pub fn installation_keys() -> Vec<String> {
    fn leaves(prefix: &str, table: &toml::Table, out: &mut Vec<String>) {
        for (key, value) in table {
            let path = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            match value {
                toml::Value::Table(inner) => leaves(&path, inner, out),
                _ => out.push(path),
            }
        }
    }
    let default = toml::Table::try_from(InstallationConfig::default())
        .expect("the default config serialises");
    let mut keys = vec![
        "host_name".to_owned(),
        "new_agent.claude.effort".to_owned(),
        "new_agent.claude.model".to_owned(),
        "new_agent.claude.permission".to_owned(),
        "new_agent.codex.effort".to_owned(),
        "new_agent.codex.model".to_owned(),
        "new_agent.codex.permission".to_owned(),
        "updates".to_owned(),
    ];
    leaves("", &default, &mut keys);
    keys.sort();
    keys
}

/// Whether a key is about how amux is deployed or developed rather than an
/// everyday preference: the supervisor and updates, where releases and data
/// live, discovery's scope and the agent processes' tunables. They stay in
/// the file and `amux config`, but no settings screen shows them.
pub fn is_deployment_key(key: &str) -> bool {
    matches!(
        key,
        "supervisor" | "updates" | "releases_url" | "discovery.scope" | "root"
    ) || key.starts_with("agent.")
}

// Resolve aliases in the existing ancestor, even before a socket or state file
// exists. This gives /tmp and /private/tmp the same identity on macOS. The
// result is in the plain form (`os::fs::canonical`), never Windows' verbatim
// one, so every path under the root is one people and programs take.
fn absolute_path(path: &Path, base: &Path) -> Result<PathBuf, ConfigError> {
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        base.join(path)
    };
    match os::fs::canonical(&path) {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or_else(|| {
                ConfigError::Invalid(format!("cannot resolve {}", path.display()))
            })?;
            let parent = absolute_path(parent, base)?;
            match path.file_name() {
                Some(name) => Ok(parent.join(name)),
                None => Err(ConfigError::Invalid(format!(
                    "cannot resolve {}",
                    path.display()
                ))),
            }
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installation(text: &str) -> Result<InstallationConfig, ConfigError> {
        InstallationConfig::from_toml(text)
    }

    /// The front door sits in the root the file names, resolved beside the
    /// file like the root itself.
    #[test]
    fn the_front_door_is_in_the_configured_root() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "root = \"install\"\n").unwrap();
        let config = InstallationConfig::from_file(&path).unwrap();
        let root = os::fs::canonical(dir.path()).unwrap().join("install");
        assert_eq!(config.root, root);
        assert_eq!(config.front_door(), root.join("amux.sock"));
    }

    /// The root, and so every path under it, and the file's own path are
    /// in the form people and programs take: never Windows' verbatim
    /// `\\?\C:\…`, which git, `cmd.exe` and the tools an agent runs refuse
    /// or print back oddly.
    #[test]
    fn the_root_is_in_the_plain_form() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "root = \"install\"\n").unwrap();
        let config = InstallationConfig::from_file(&path).unwrap();
        for resolved in [&config.root, config.path.as_ref().unwrap()] {
            assert!(
                !resolved.to_string_lossy().starts_with(r"\\?\"),
                "{} is verbatim",
                resolved.display()
            );
        }
    }

    /// With no file at all, the front door is in the default root.
    #[test]
    fn the_default_front_door_is_in_the_data_dir() {
        assert_eq!(
            InstallationConfig::default().front_door(),
            default_data_dir().join("amux.sock")
        );
    }

    #[test]
    fn the_front_door_follows_the_root() {
        let config = installation("root = \"/srv/amux\"\n").unwrap();
        assert_eq!(config.front_door(), Path::new("/srv/amux/amux.sock"));
    }

    #[test]
    fn an_agent_setting_given_alone_leaves_the_rest_to_the_provider() {
        let config = installation("[new_agent.claude]\nmodel = \"sonnet\"\n").unwrap();
        assert_eq!(
            config.new_agent.of("claude").model.as_deref(),
            Some("sonnet")
        );
        assert_eq!(config.new_agent.of("claude").effort, None);
        assert_eq!(config.new_agent.of("codex"), NewAgentDefaults::default());
    }

    #[test]
    fn root_defaults_to_the_data_dir() {
        assert_eq!(InstallationConfig::default().root, default_data_dir());
        assert_eq!(installation("").unwrap().root, default_data_dir());
    }

    #[test]
    fn leader_key_ctrl_b() {
        let leader = LeaderKey::parse("ctrl+b").unwrap();
        assert_eq!(leader.char, b'b');
    }

    #[test]
    fn leader_key_case_insensitive() {
        let leader = LeaderKey::parse("Ctrl+A").unwrap();
        assert_eq!(leader.char, b'a');
    }

    #[test]
    fn leader_key_invalid() {
        assert!(LeaderKey::parse("alt+a").is_err());
        assert!(LeaderKey::parse("ctrl+1").is_err());
        assert!(LeaderKey::parse("ctrl+ab").is_err());
        assert!(LeaderKey::parse("a").is_err());
    }

    #[test]
    fn config_with_keybinds() {
        let config = installation("[keybinds]\nleader = \"ctrl+b\"\n").unwrap();
        assert_eq!(config.keybinds.leader.char, b'b');
    }

    #[test]
    fn config_without_keybinds_uses_default() {
        let config = installation("host_name = \"test\"\n").unwrap();
        assert_eq!(config.keybinds.leader.char, b'a');
        assert_eq!(config.host_name(), "test");
    }

    #[test]
    fn ui_theme_and_color_defaults_are_terminal_and_auto() {
        let config = InstallationConfig::default();
        assert_eq!(config.ui.theme, ThemeSetting::Terminal);
        assert_eq!(config.ui.color, ColorSetting::Auto);

        let parsed = installation("[ui]\n").unwrap();
        assert_eq!(parsed.ui.theme, ThemeSetting::Terminal);
        assert_eq!(parsed.ui.color, ColorSetting::Auto);
    }

    #[test]
    fn ui_theme_and_color_roundtrip() {
        let config = installation("[ui]\ntheme = \"light\"\ncolor = \"ansi\"\n").unwrap();
        assert_eq!(config.ui.theme, ThemeSetting::Light);
        assert_eq!(config.ui.color, ColorSetting::Ansi);

        let parsed = installation(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(parsed.ui.theme, ThemeSetting::Light);
        assert_eq!(parsed.ui.color, ColorSetting::Ansi);
    }

    #[test]
    fn unknown_ui_color_is_rejected() {
        let error = installation("[ui]\ncolor = \"millions\"\n").unwrap_err();
        assert!(error.to_string().contains("unknown variant"));
    }

    #[test]
    fn unknown_keys_are_ignored_and_named() {
        let config = installation(
            "host_name = \"desk\"\nprevent_idle_sleep = true\n\
             [retention]\nown_budget_mib = 1\n\
             [ui]\nchat_in = \"native\"\n\
             [agent]\nfacts_ring_segments = 3\n\
             [new_agent.claude]\nmodel = \"opus\"\neffort = \"high\"\npermission = \"default\"\nflavour = 1\n\
             kind = \"terminal\"\n",
        )
        .unwrap();
        assert_eq!(config.host_name(), "desk");
        assert_eq!(config.new_agent.of("claude").model.as_deref(), Some("opus"));
        assert_eq!(
            config.new_agent.of("claude").permission.as_deref(),
            Some("default")
        );
        assert_eq!(
            config.ignored,
            [
                "agent.facts_ring_segments",
                "new_agent.claude.flavour",
                "new_agent.claude.kind",
                "prevent_idle_sleep",
                "retention",
                "ui.chat_in",
            ]
        );
        assert!(
            installation("host_name = \"desk\"\n")
                .unwrap()
                .ignored
                .is_empty()
        );
    }

    #[test]
    fn a_yaml_file_is_refused() {
        assert!(installation("host_name: desk\nkeep_awake: off\n").is_err());
    }

    #[test]
    fn validate_rejects_empty_host_name() {
        let config = InstallationConfig {
            host_name: Some(String::new()),
            ..InstallationConfig::default()
        };
        let err = config.validate().unwrap_err();
        assert!(err.to_string().contains("host_name"));
    }

    #[test]
    fn validate_accepts_long_host_name() {
        let config = InstallationConfig {
            host_name: Some("a".repeat(wire::MAX_HOST_NAME_CHARS)),
            ..InstallationConfig::default()
        };
        assert!(config.validate().is_ok());
    }

    #[test]
    fn validate_rejects_oversized_host_name() {
        let config = InstallationConfig {
            host_name: Some("a".repeat(wire::MAX_HOST_NAME_CHARS + 1)),
            ..InstallationConfig::default()
        };
        let err = config.validate().unwrap_err();
        assert!(err.to_string().contains("host_name"));
    }

    #[test]
    fn validate_rejects_a_host_name_with_control_characters() {
        let config = InstallationConfig {
            host_name: Some("desk\u{1b}]52;c;aGk=\u{7}".to_owned()),
            ..InstallationConfig::default()
        };
        let err = config.validate().unwrap_err();
        assert!(err.to_string().contains("control"), "{err}");
    }

    #[test]
    fn an_unnamed_host_goes_by_a_default_name() {
        assert!(
            !InstallationConfig::default()
                .host_name()
                .as_str()
                .is_empty()
        );
    }

    #[test]
    fn supervisor_and_updates_cover_every_cell_of_the_table() {
        // (supervisor, updates) as written -> effective updates, or an error.
        let cells: &[(&str, Option<Updates>)] = &[
            (
                "supervisor = true\nupdates = \"auto\"\n",
                Some(Updates::Auto),
            ),
            (
                "supervisor = true\nupdates = \"manual\"\n",
                Some(Updates::Manual),
            ),
            (
                "supervisor = false\nupdates = \"manual\"\n",
                Some(Updates::Manual),
            ),
            ("supervisor = false\nupdates = \"auto\"\n", None),
            ("supervisor = true\n", Some(Updates::Auto)),
            ("supervisor = false\n", Some(Updates::Manual)),
            ("", Some(Updates::Auto)),
            ("updates = \"manual\"\n", Some(Updates::Manual)),
        ];
        for (text, expected) in cells {
            match (installation(text), expected) {
                (Ok(config), Some(updates)) => {
                    assert_eq!(config.updates().unwrap(), *updates, "{text}");
                }
                (Err(error), None) => {
                    assert!(
                        error
                            .to_string()
                            .contains("updates = \"auto\" needs supervisor = true"),
                        "{text}: {error}"
                    );
                }
                (outcome, expected) => panic!("{text}: {outcome:?}, expected {expected:?}"),
            }
        }
    }

    #[test]
    fn a_constructed_config_with_auto_and_no_supervisor_fails_validation() {
        let config = InstallationConfig {
            supervisor: false,
            updates: Some(Updates::Auto),
            ..InstallationConfig::default()
        };
        assert!(config.validate().is_err());
    }

    /// Nightly needs usage counts and reports on: turning it on without
    /// them, or either off while on it, is refused, saying what to do; a
    /// file that breaks the rule still reads, and a change elsewhere in it
    /// is not refused for it.
    #[test]
    fn nightly_needs_telemetry_and_auto_reports() {
        let nightly = |text: &str| installation(&format!("channel = \"nightly\"\n{text}")).unwrap();
        assert!(nightly("auto_reports = true\n").nightly_needs().is_empty());
        assert_eq!(nightly("").nightly_needs(), ["auto_reports"]);
        let both_off = nightly("telemetry = false\n");
        assert_eq!(both_off.nightly_needs(), ["telemetry", "auto_reports"]);
        assert!(
            installation("telemetry = false\n")
                .unwrap()
                .nightly_needs()
                .is_empty()
        );

        let why = both_off.nightly_refusal(&["channel"]).unwrap();
        assert!(why.contains("telemetry and auto_reports"), "{why}");
        assert!(
            why.contains("`amux config set telemetry true`, `amux config set auto_reports true`"),
            "{why}"
        );
        let why = nightly("auto_reports = true\ntelemetry = false\n")
            .nightly_refusal(&["telemetry"])
            .unwrap();
        assert!(why.contains("telemetry stays on"), "{why}");
        assert!(why.contains("`amux config set channel stable`"), "{why}");
        assert_eq!(both_off.nightly_refusal(&["ui.theme"]), None);
        assert_eq!(
            nightly("telemetry = true\n").nightly_refusal(&["telemetry"]),
            None,
            "turning one on is a step towards what nightly needs"
        );
        assert_eq!(
            nightly("auto_reports = true\n").nightly_refusal(&["channel"]),
            None
        );
    }

    #[test]
    fn supervisor_updates_channel_and_keep_awake_parse_and_default() {
        let defaults = installation("").unwrap();
        assert!(defaults.supervisor);
        assert_eq!(defaults.channel, Channel::Stable);
        assert!(defaults.keep_awake);
        assert!(defaults.telemetry);

        let set = installation(
            "supervisor = false\nchannel = \"nightly\"\nkeep_awake = false\ntelemetry = false\n",
        )
        .unwrap();
        assert!(!set.supervisor);
        assert_eq!(set.channel, Channel::Nightly);
        assert!(!set.keep_awake);
        assert!(!set.telemetry);

        for bad in [
            "supervisor = \"on\"\n",
            "updates = \"sometimes\"\n",
            "channel = \"beta\"\n",
            "keep_awake = \"off\"\n",
            "telemetry = 0\n",
        ] {
            assert!(installation(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn discovery_and_agent_parameters_parse_with_starting_points() {
        let defaults = installation("").unwrap();
        assert_eq!(defaults.discovery.scope, "");
        assert_eq!(defaults.agent, AgentSettings::default());
        assert_eq!(defaults.agent.grace_secs, 300);
        assert_eq!(defaults.agent.drain_secs, 300);
        assert_eq!(defaults.agent.suspend_after, SuspendAfter::DEFAULT);
        assert_eq!(defaults.agent.suspend_after.after_ms(), 30 * 60 * 1000);

        let set = installation(
            "[discovery]\nscope = \"rearchitect\"\n\
             [agent]\ngrace_secs = 60\ndrain_secs = 30\nfacts_ring_mib = 2\nsuspend_after = \"5m\"\n",
        )
        .unwrap();
        assert_eq!(set.discovery.scope, "rearchitect");
        assert_eq!(
            set.agent,
            AgentSettings {
                grace_secs: 60,
                drain_secs: 30,
                facts_ring_mib: 2,
                suspend_after: SuspendAfter(Duration::from_secs(300)),
            }
        );

        let off = installation("[agent]\nsuspend_after = \"off\"\n").unwrap();
        assert_eq!(off.agent.suspend_after.after_ms(), 0);
        let zero = installation("[agent]\nsuspend_after = \"0\"\n").unwrap();
        assert_eq!(zero.agent.suspend_after.after_ms(), 0);
        for (text, secs) in [
            ("30m", 30 * 60),
            ("90s", 90),
            ("1h30m", 90 * 60),
            ("1h 30m", 90 * 60),
            ("2 hours", 2 * 3600),
            ("1d", 86_400),
        ] {
            assert_eq!(
                SuspendAfter::parse(text),
                Ok(SuspendAfter(Duration::from_secs(secs))),
                "{text}"
            );
        }
        assert_eq!(
            SuspendAfter::parse("1500ms"),
            Ok(SuspendAfter(Duration::from_millis(1500)))
        );
        for bad in ["", "soon", "m", "30", "30 fortnights", "-5m", "1.5h"] {
            assert!(SuspendAfter::parse(bad).is_err(), "{bad:?} reads");
        }
    }

    #[test]
    fn an_odd_new_agent_table_never_stops_amux_starting() {
        let set = installation("[new_agent.claude]\nmodel = \"haiku\"\n").unwrap();
        assert_eq!(set.new_agent.of("claude").model.as_deref(), Some("haiku"));
        assert!(set.ignored.is_empty(), "{:?}", set.ignored);
        // It writes back where it was read from.
        let again = installation(&toml::to_string(&set).unwrap()).unwrap();
        assert_eq!(again.new_agent, set.new_agent);

        // A key no build reads, a value that is not a table, and a table
        // that holds no pick this build can read each skip themselves with a
        // warning; the rest still read, and amux still starts.
        let odd = installation(
            "[new_agent]\nfuture_option = true\n\
             [new_agent.claude]\nmodel = 5\neffort = \"high\"\nkind = \"sideways\"\n\
             [new_agent.codex]\nmodel = \"gpt-5\"\n\
             [new_agent.opencode]\nmodel = [\"a\", \"b\"]\nlater = { x = 1 }\n\
             [new_agent.\"Bad Id\"]\nmodel = \"m\"\n",
        )
        .expect("an odd [new_agent] never stops amux starting");
        assert_eq!(odd.new_agent.of("claude").effort.as_deref(), Some("high"));
        assert_eq!(odd.new_agent.of("claude").model, None);
        assert_eq!(odd.new_agent.of("codex").model.as_deref(), Some("gpt-5"));
        assert_eq!(odd.new_agent.of("opencode"), NewAgentDefaults::default());
        assert_eq!(
            odd.ignored,
            [
                "new_agent.Bad Id",
                "new_agent.claude.kind",
                "new_agent.claude.model",
                "new_agent.future_option",
                "new_agent.opencode.later",
                "new_agent.opencode.model",
            ]
        );
        assert!(!installation_keys().contains(&"new_agent.claude.kind".to_owned()));
    }

    /// Each agent's picks are a table under its id: Claude's and Codex's as
    /// a release wrote them, and an ACP agent's beside them. None takes a
    /// kind, a permission or a mode, and the whole map writes back as it
    /// was read.
    #[test]
    fn new_agent_picks_are_kept_per_agent_id() {
        let set = installation(
            "[new_agent.claude]\nmodel = \"opus\"\n\
             [new_agent.codex]\nmodel = \"gpt-5\"\neffort = \"high\"\nkind = \"sdk\"\n\
             [new_agent.opencode]\nmodel = \"anthropic/sonnet\"\nmode = \"plan\"\n",
        )
        .unwrap();
        assert_eq!(set.new_agent.of("claude").model.as_deref(), Some("opus"));
        assert_eq!(set.new_agent.of("codex").effort.as_deref(), Some("high"));
        assert_eq!(
            set.new_agent.of("opencode"),
            NewAgentDefaults {
                model: Some("anthropic/sonnet".into()),
                effort: None,
                permission: None,
            }
        );
        assert_eq!(set.new_agent.of("grok"), NewAgentDefaults::default());
        assert_eq!(
            set.ignored,
            ["new_agent.codex.kind", "new_agent.opencode.mode"],
            "no table says a kind, and no pick of a mode is kept"
        );
        let again = installation(&toml::to_string(&set).unwrap()).unwrap();
        assert_eq!(again.new_agent, set.new_agent);

        assert!(is_new_agent_key("new_agent.opencode.model"));
        assert!(is_new_agent_key("new_agent.opencode.permission"));
        assert!(is_new_agent_key("new_agent.my-agent.effort"));
        assert!(is_new_agent_key("new_agent.claude.model"));
        assert!(!is_new_agent_key("new_agent.opencode.mode"));
        assert!(!is_new_agent_key("new_agent.Bad Id.model"));
        assert!(!is_new_agent_key("ui.model"));
    }

    #[test]
    fn repositories_and_start_at_login_parse_and_default() {
        let defaults = installation("").unwrap();
        assert!(defaults.repositories.is_empty());
        assert!(!defaults.start_at_login);
        let set =
            installation("repositories = [\"/srv/app\", \"~/code\"]\nstart_at_login = true\n")
                .unwrap();
        assert!(set.start_at_login);
        let repositories = set.repositories();
        assert_eq!(repositories[0], Path::new("/srv/app"));
        assert!(repositories[1].is_absolute() && repositories[1].ends_with("code"));
        assert!(
            installation("repository_roots = [\"/srv\"]\n")
                .unwrap()
                .ignored
                == ["repository_roots"]
        );
    }

    #[test]
    fn deployment_keys_are_told_from_everyday_ones() {
        for key in [
            "supervisor",
            "updates",
            "releases_url",
            "discovery.scope",
            "root",
            "agent.grace_secs",
        ] {
            assert!(is_deployment_key(key), "{key}");
        }
        for key in [
            "host_name",
            "repositories",
            "keep_awake",
            "telemetry",
            "ui.theme",
            "channel",
        ] {
            assert!(!is_deployment_key(key), "{key}");
        }
        for key in installation_keys() {
            assert!(
                is_deployment_key(&key) || !key.starts_with("agent."),
                "{key}"
            );
        }
    }

    #[test]
    fn new_agent_defaults_parse_per_agent() {
        let set = installation(
            "[new_agent.claude]\nmodel = \"haiku\"\neffort = \"low\"\npermission = \"default\"\n",
        )
        .unwrap();
        assert_eq!(set.new_agent.of("claude").model.as_deref(), Some("haiku"));
        assert_eq!(
            set.new_agent.of("claude").permission.as_deref(),
            Some("default")
        );
        assert_eq!(set.new_agent.of("codex"), NewAgentDefaults::default());
    }

    #[test]
    fn nothing_is_shipped_for_a_new_agent() {
        let shipped = NewAgentSettings::default();
        assert!(shipped.agents.is_empty());
        let written = toml::to_string(&InstallationConfig::default()).unwrap();
        assert!(!written.contains("model ="), "{written}");
        assert!(!written.contains("effort ="), "{written}");
    }
}
