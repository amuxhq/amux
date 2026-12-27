//! `amux supervise`: the daemon's parent under a desktop install.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
/// The supervisor's log file under the data dir.
pub use node::SUPERVISOR_LOG;
use node::supervisor::{Inherited, Params, SuperviseOptions, UpdatePolicy, UpdateSource};
use settings::{InstallationConfig, Updates};

/// What the config says the supervisor may install. A build that trusts no
/// release key for the configured feed installs nothing.
fn policy(config: &InstallationConfig) -> Result<UpdatePolicy> {
    let auto = config.updates()? == Updates::Auto;
    let manifest_url = config.manifest_url();
    let source =
        node::release::feed_keys(&manifest_url, config.channel_name()).map(|keys| UpdateSource {
            channel: config.channel_name().to_owned(),
            manifest_url,
            keys,
        });
    Ok(UpdatePolicy { auto, source })
}

/// Lets the browsers on this machine start the amux extension's bridge,
/// when this is the installed binary. A failure only costs the extension
/// its way in, so it is logged and the supervisor carries on.
fn register_browsers(config_path: Option<&Path>) {
    let named = config_path.filter(|path| *path != InstallationConfig::default_path());
    let Some(hosts) = crate::browser_host::installed(named) else {
        return;
    };
    match hosts.register() {
        Ok(written) => {
            for file in written {
                tracing::info!(file = %file.display(), "registered the browser extension's host");
            }
        }
        Err(error) => tracing::warn!(%error, "registering the browser extension's host"),
    }
}

pub fn run(
    config: &InstallationConfig,
    config_path: Option<&Path>,
    inherit: Option<&str>,
) -> Result<()> {
    if !config.supervisor {
        bail!(
            "this install has no supervisor (supervisor = false): the service manager runs amux daemon"
        );
    }
    let inherited = inherit
        .map(|state| Inherited::parse(state).context("--inherit is not a handed-over state"))
        .transpose()?;
    crate::server::log_to(&config.root.join(SUPERVISOR_LOG))?;
    // As the daemon says it: a background supervisor shows no window.
    tracing::info!(window = os::process::console_window(), "console");
    register_browsers(config_path);
    let started = policy(config)?;
    if started.source.is_none() {
        tracing::warn!(
            "this build trusts no release key for its feed: it restarts the daemon but installs nothing"
        );
    }
    // The config is read again before every check, so `amux config set
    // channel` takes effect without a restart.
    let reread = config_path.map(Path::to_owned);
    let updates = Arc::new(move || {
        match crate::connect::load_config(reread.as_deref()).and_then(|config| policy(&config)) {
            Ok(policy) => policy,
            Err(error) => {
                tracing::warn!(%error, "reading the config for an update check");
                started.clone()
            }
        }
    });
    let mut args: Vec<OsString> = Vec::new();
    if let Some(path) = config_path {
        args.push("--config".into());
        // Absolute: the daemon runs in the root, not here.
        args.push(std::path::absolute(path)?.into_os_string());
    }
    let options = SuperviseOptions {
        binary: std::env::current_exe().context("finding the amux binary")?,
        args,
        data_dir: config.root.clone(),
        locks: config.locks().to_owned(),
        running: node::version()
            .parse()
            .context("this build's version is not semver")?,
        target: node::release::TARGET.to_owned(),
        updates,
        keep_awake: {
            // Read again as it changes, so turning it off in settings lets
            // the machine sleep without a restart. A file that no longer
            // reads keeps the last answer.
            let reread = config_path
                .map(Path::to_owned)
                .unwrap_or_else(InstallationConfig::default_path);
            let last = std::sync::atomic::AtomicBool::new(config.keep_awake);
            Arc::new(move || {
                use std::sync::atomic::Ordering;
                match InstallationConfig::from_file(&reread) {
                    Ok(config) => last.store(config.keep_awake, Ordering::Relaxed),
                    Err(settings::ConfigError::Io(error))
                        if error.kind() == std::io::ErrorKind::NotFound =>
                    {
                        last.store(InstallationConfig::default().keep_awake, Ordering::Relaxed);
                    }
                    Err(_) => {}
                }
                last.load(Ordering::Relaxed)
            })
        },
        clock: Arc::new(agent_dir::SystemClock),
        params: Params::default(),
        inherited,
    };
    tracing::info!(
        version = node::version(),
        manifest = %config.manifest_url(),
        "supervising"
    );
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(node::supervisor::supervise(options))
        .context("supervising the daemon")
}
