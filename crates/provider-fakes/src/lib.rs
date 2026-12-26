//! Scripted stand-ins for the provider binaries amux hosts.
//!
//! Three binaries speak the real protocols, each over stdio:
//! `fake-claude` (Claude's stream-JSON), `fake-codex` (the app
//! server) and `fake-acp` (an Agent Client Protocol agent).
//! Each plays an authored [`Script`] named by [`SCRIPT_ENV`], so tests run
//! whole agents offline and deterministically, or plays a recorded session
//! back verbatim ([`PLAYBACK_ENV`]).
//!
//! Two properties hold each fake to its provider. Every recording in the
//! Claude, Codex and ACP corpora plays back through the fake binary
//! over stdio byte for byte ([`conformance`]), so the fake's
//! transports and a recording's expressiveness as a script are the
//! provider's. And every frame the fake composes for an authored script
//! has a shape some recorded frame of the same kind has ([`shape`]), so a
//! fake that invents or drops fields drifts from its corpus and fails.

pub mod acp;
pub mod binaries;
pub mod claude;
pub mod codex;
pub mod conformance;
pub mod dispatch;
pub mod lines;
pub mod mcp;
pub mod playback;
pub mod script;
pub mod shape;
pub mod sign_in;

pub use conformance::{Drift, conformance};
/// Filesystem faults a test injects, one call on every OS: the `os`
/// crate's, here for the tests that already take the fakes.
pub use os::testing::faults;
/// Processes found or ended by their command line, one call on every OS:
/// the `os` crate's, here for the same tests.
pub use os::testing::processes;
pub use script::{
    AcpAgent, Ask, Call, Diff, INPUT_LOG_ENV, MidTurn, Offer, OfferedCommand, OfferedModel,
    Outcome, PLAYBACK_ENV, SCRIPT_ENV, Script, ScriptError, Step, Tool, ToolClass, ToolServerCall,
};

/// Which provider a fake stands in for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Claude,
    Codex,
    /// Any agent speaking the Agent Client Protocol.
    Acp,
}

impl Kind {
    pub fn binary_name(self) -> &'static str {
        match self {
            Kind::Claude => "fake-claude",
            Kind::Codex => "fake-codex",
            Kind::Acp => "fake-acp",
        }
    }
}

/// What a fake binary does, decided from its environment. A fake decides
/// it once, at its start, so a script's size beside a playback's costs
/// nothing.
#[allow(clippy::large_enum_variant)]
pub enum Mode {
    Script(Script),
    Playback(playback::Process),
}

/// Read the mode from [`PLAYBACK_ENV`] or [`SCRIPT_ENV`]; neither set is an
/// empty script, a provider that answers its handshake and never speaks.
/// First, where [`script::ENV_LOG_ENV`] names a file, the fake's
/// environment is written there.
pub fn mode_from_env() -> Result<Mode, String> {
    script::log_env();
    if let Some(selector) = std::env::var_os(PLAYBACK_ENV) {
        let (dir, transport) = playback::parse_selector(&selector.to_string_lossy());
        let process = if transport.is_empty() {
            playback::load(&dir)
                .map_err(|error| error.to_string())?
                .into_iter()
                .next()
                .ok_or_else(|| format!("{} has no process", dir.display()))?
        } else {
            playback::process(&dir, &transport).map_err(|error| error.to_string())?
        };
        return Ok(Mode::Playback(process));
    }
    match std::env::var_os(SCRIPT_ENV) {
        Some(path) => Script::load(std::path::Path::new(&path))
            .map(Mode::Script)
            .map_err(|error| error.to_string()),
        None => Ok(Mode::Script(Script::default())),
    }
}

/// The version the script in [`SCRIPT_ENV`] names, else `own`.
pub fn scripted_version(own: &str) -> String {
    std::env::var_os(SCRIPT_ENV)
        .and_then(|path| Script::load(std::path::Path::new(&path)).ok())
        .and_then(|script| script.version)
        .unwrap_or_else(|| own.to_owned())
}

/// The resets redeemed of the script in [`SCRIPT_ENV`], each with the
/// idempotency key that did, kept beside it for the next process.
pub(crate) struct Redeemed(Option<std::path::PathBuf>);

impl Redeemed {
    pub(crate) fn of_script() -> Self {
        Self(std::env::var_os(SCRIPT_ENV).map(|path| {
            let mut path = std::path::PathBuf::from(path);
            path.set_extension("redeemed");
            path
        }))
    }

    pub(crate) fn read(&self) -> Vec<(String, String)> {
        let text = self
            .0
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_default();
        let pairs = text.lines().filter_map(|line| line.split_once(' '));
        pairs
            .map(|(credit, key)| (credit.to_owned(), key.to_owned()))
            .collect()
    }

    pub(crate) fn add(&self, credit: &str, key: &str) {
        let mut all = self.read();
        all.push((credit.to_owned(), key.to_owned()));
        let text: String = all
            .iter()
            .map(|(credit, key)| format!("{credit} {key}\n"))
            .collect();
        if let Some(path) = &self.0 {
            let _ = std::fs::write(path, text);
        }
    }
}

/// Exit status a fake uses when the host did not do what the recording or
/// protocol says it must.
pub const DRIFT_EXIT: i32 = 70;
