//! Bare `amux`: the terminal client on the selected profile; and `amux
//! attach`, which opens it on one agent's chat. Built for Unix alone: the
//! terminal client is not offered on Windows.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use settings::{InstallationConfig, ThemeSetting, UiSettings};
use tui::{TerminalColors, Theme, TuiConfig, detect_color_mode, query_terminal_colors};

/// How long to wait for a terminal to say what colours it paints with.
/// Terminals that answer do so in a few milliseconds; the bound is for the
/// ones that never will, over a slow remote connection.
const TERMINAL_COLOR_QUERY: Duration = Duration::from_millis(250);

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
        let desk = desk(&config, &profile, &cloud_url, true).await;
        open(&config, &profile, None, desk).await
    })
}

/// Onboarding and the settings screen, through the front door; none when
/// it does not answer, and the client runs without them.
async fn desk(
    config: &InstallationConfig,
    profile: &wire::Profile,
    cloud_url: &str,
    opens: bool,
) -> Option<tui::DeskConfig> {
    let installation =
        client::Installation::connect(&config.front_door(), client::Surface::Terminal)
            .await
            .ok()?;
    Some(tui::DeskConfig {
        installation,
        profile: profile.clone(),
        machine: if cfg!(target_os = "macos") {
            "Mac"
        } else {
            "device"
        }
        .to_owned(),
        cloud_url: cloud_url.to_owned(),
        opens,
    })
}

/// `amux attach`: the terminal client, open on the agent's chat.
pub async fn attach(config: &InstallationConfig, profile: Option<&str>, agent: &str) -> Result<()> {
    let profile = crate::connect::profile(config, profile).await?;
    let client = crate::connect::client_of(&profile).await?;
    let agent = crate::verbs::resolve(&client, agent).await?;
    let desk = desk(config, &profile, "", false).await;
    open(config, &profile, Some(agent.agent_id), desk).await
}

async fn open(
    config: &InstallationConfig,
    profile: &wire::Profile,
    initial_chat: Option<Vec<u8>>,
    desk: Option<tui::DeskConfig>,
) -> Result<()> {
    let node = crate::connect::client_of(profile).await?;
    // Asked before the alternate screen is entered, because the answers
    // arrive on stdin and nothing else may be reading it yet.
    let terminal = match config.ui.theme {
        ThemeSetting::Terminal => query_terminal_colors(TERMINAL_COLOR_QUERY),
        _ => None,
    };
    let theme = resolve_theme(&config.ui, &ColorEnv::capture(), terminal);
    let tui_config = TuiConfig {
        working_dir: std::env::current_dir()?,
        leader: char::from(config.keybinds.leader.char),
        theme,
        initial_chat,
        version: node::version().to_owned(),
        local_host: profile.id.clone(),
        layout: Some(config.root.join("tui").join("layout.json")),
        system_clipboard: std::env::var_os("SSH_TTY").is_none()
            && std::env::var_os("SSH_CONNECTION").is_none(),
    };
    tui::run(node, tui_config, desk).await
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
