//! Bare `amux`: the terminal client on the selected profile; and `amux
//! attach`, which opens it on one agent's chat. Built for Unix alone: the
//! terminal client is not offered on Windows.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context as _, Result};
use settings::{InstallationConfig, ThemeSetting, UiSettings};
use tui::{
    Ended, SelfUpdate, TerminalColors, Theme, TuiConfig, detect_color_mode, query_terminal_colors,
};

/// How long to wait for a terminal to say what colours it paints with.
/// Terminals that answer do so in a few milliseconds; the bound is for the
/// ones that never will, over a slow remote connection.
const TERMINAL_COLOR_QUERY: Duration = Duration::from_millis(250);

/// How long the client waits with no input before it restarts into a newer
/// amux: long enough that the person has stepped away, so nothing they are
/// in the middle of is cut short.
const IDLE_BEFORE_RESTART: Duration = Duration::from_secs(10 * 60);

/// Shortens [`IDLE_BEFORE_RESTART`] to this many seconds, so a test can see
/// the client restart.
const IDLE_BEFORE_RESTART_ENV: &str = "AMUX_TEST_IDLE_RESTART_SECS";

/// Set by a client restarting into a newer amux, for the new one: the agent
/// id, in hex, of the chat to open, or empty for home. It overrides the
/// chat the command line names (`amux attach`), as the person had since
/// moved. Best effort: a value the new client cannot read opens home, so
/// what it holds may change between versions.
const RESUME_CHAT_ENV: &str = "AMUX_RESUME_CHAT";

/// Bare `amux`: the config at `config_path` read, the terminal client on
/// the selected profile, setting up first when the profile asks.
pub fn main(
    config_path: Option<PathBuf>,
    profile: Option<String>,
    cloud_url: String,
) -> Result<()> {
    crate::block_on(async move {
        let config = crate::connect::load_config(config_path.as_deref())?;
        let profile = crate::connect::profile(&config, profile.as_deref()).await?;
        open(&config, &profile, None, cloud_url).await
    })
}

/// `amux attach`: the terminal client, open on the agent's chat.
pub async fn attach(config: &InstallationConfig, profile: Option<&str>, agent: &str) -> Result<()> {
    let profile = crate::connect::profile(config, profile).await?;
    // A restart reopens where the person was, which need not be this agent,
    // nor one that is still there.
    let initial_chat = if std::env::var_os(RESUME_CHAT_ENV).is_some() {
        None
    } else {
        let client = crate::connect::client_of(&profile).await?;
        Some(crate::verbs::resolve(&client, agent).await?.agent_id)
    };
    open(config, &profile, initial_chat, String::new()).await
}

async fn open(
    config: &InstallationConfig,
    profile: &wire::Profile,
    initial_chat: Option<Vec<u8>>,
    service: String,
) -> Result<()> {
    // Read before anything could replace it, to tell when an update has.
    let binary = std::env::current_exe().context("finding the amux binary")?;
    let self_update = SelfUpdate::new(binary.clone());
    let initial_chat = match std::env::var(RESUME_CHAT_ENV) {
        Ok(resume) => unhex(&resume),
        Err(_) => initial_chat,
    };
    let installation = crate::connect::front_door(config).await?;
    // Asked before the alternate screen is entered, because the answers
    // arrive on stdin and nothing else may be reading it yet.
    let terminal = match config.ui.theme {
        ThemeSetting::Terminal => query_terminal_colors(TERMINAL_COLOR_QUERY),
        _ => None,
    };
    let theme = resolve_theme(&config.ui, &ColorEnv::capture(), terminal);
    let folder = std::env::current_dir()?.to_string_lossy().into_owned();
    let tui_config = TuiConfig {
        theme,
        term: app_term::TermConfig {
            manner: app_term::manner(Some(folder)),
            leader: char::from(config.keybinds.leader.char),
            profile: Some(profile.id.clone()),
            service,
            open: initial_chat,
            idle_before_restart: i64::try_from(idle_before_restart().as_millis())
                .unwrap_or(i64::MAX),
        },
        version: node::version().to_owned(),
        kept: config.root.join("tui"),
        system_clipboard: std::env::var_os("SSH_TTY").is_none()
            && std::env::var_os("SSH_CONNECTION").is_none(),
        self_update: Some(self_update),
    };
    match tui::run(installation, tui_config).await? {
        Ended::Quit => Ok(()),
        Ended::Restart { chat } => {
            Err(restart(&binary, chat.as_deref())).context("starting the updated amux")
        }
    }
}

fn idle_before_restart() -> Duration {
    std::env::var(IDLE_BEFORE_RESTART_ENV)
        .ok()
        .and_then(|secs| secs.parse().ok())
        .map_or(IDLE_BEFORE_RESTART, Duration::from_secs)
}

/// Replaces this process with `binary`, run with this one's arguments, open
/// on `chat` or home. Returns only if it could not.
fn restart(binary: &std::path::Path, chat: Option<&[u8]>) -> std::io::Error {
    let mut command = std::process::Command::new(binary);
    command
        .args(std::env::args_os().skip(1))
        .env(RESUME_CHAT_ENV, chat.map(hex).unwrap_or_default());
    match os::process::exec_or_spawn(command, &[]) {
        // An exec returns only when it fails; the terminal client is
        // Unix's alone.
        Ok(_) => std::io::Error::other("the updated amux started beside this one"),
        Err(error) => error,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The bytes `text` spells in hex; none for anything else, the empty
/// string included.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() || !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// The colour facts the environment states, read once at the edge.
pub struct ColorEnv {
    pub colorterm: Option<String>,
    pub term: Option<String>,
    pub no_color: bool,
}

impl ColorEnv {
    fn capture() -> ColorEnv {
        ColorEnv {
            colorterm: std::env::var("COLORTERM").ok(),
            term: std::env::var("TERM").ok(),
            no_color: std::env::var_os("NO_COLOR").is_some(),
        }
    }
}

/// The palette for this session. `terminal` is what the terminal reported
/// about its own colours, when it was asked and answered; the `terminal`
/// setting derives from that and falls back to the shipped dark palette.
pub fn resolve_theme(
    settings: &UiSettings,
    env: &ColorEnv,
    terminal: Option<TerminalColors>,
) -> Theme {
    let mode = detect_color_mode(
        settings.color,
        env.colorterm.as_deref(),
        env.term.as_deref(),
        env.no_color,
    );
    match &settings.theme {
        ThemeSetting::Terminal => match terminal {
            Some(colors) => Theme::from_terminal(colors, mode),
            None => Theme::dark(mode),
        },
        ThemeSetting::Dark => Theme::dark(mode),
        ThemeSetting::Light => Theme::light(mode),
    }
}
