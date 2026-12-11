//! `amux config`: one setting at a time in the installation's config file.
//!
//! A key is a dotted path into the file (`ui.theme`, `new_agent.claude.model`),
//! one of [`settings::installation_keys`]. A value is read as TOML where it
//! is one (`true`, `300`, `["~/source"]`) and as a string otherwise, so
//! `amux config set channel nightly` needs no quotes. A write changes that
//! key alone, comments and layout kept, and only when the file still reads
//! after it. The daemon and the supervisor read the file as they need each
//! setting; what a running one picks up when is the setting's own.
//!
//! An experiment's own settings (`experiments.suspension.after`) are its
//! module's: the module says what a key's value in effect is and what may be
//! written, and an experiment or key this build does not have is refused
//! with what there is.

use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, anyhow, bail};
use settings::edit::{edit as edited_text, typed};
use settings::experiments::{Experiment, ExperimentKey};
use settings::{InstallationConfig, installation_keys, is_deployment_key};

/// `amux config get`: the value in effect, the default when the file does
/// not set it.
pub fn get(path: &Path, key: &str) -> Result<()> {
    println!("{}", value(path, key)?);
    Ok(())
}

/// The value `amux config get` prints.
fn value(path: &Path, key: &str) -> Result<String> {
    let setting = known(key)?;
    let config = if path.exists() {
        InstallationConfig::from_file(path)?
    } else {
        InstallationConfig::default()
    };
    // The two settings that are absent until set resolve as the daemon
    // resolves them.
    let value = match (setting, key) {
        (Setting::Experiment(experiment, setting), _) => {
            (setting.value)(config.experiments.table(experiment))
        }
        (Setting::File, "host_name") => toml::Value::String(config.host_name().into()),
        (Setting::File, "updates") => toml::Value::try_from(config.updates()?)?,
        (Setting::File, _) => {
            let table = toml::Value::try_from(&config)?;
            key.split('.')
                .try_fold(&table, |value, part| value.get(part))
                .cloned()
                .ok_or_else(|| anyhow!("{key} has no value"))?
        }
    };
    Ok(match value {
        toml::Value::String(text) => text,
        other => other.to_string(),
    })
}

/// `amux config set`: writes one key, refusing a value the file would not
/// read with.
pub fn set(path: &Path, key: &str, raw: &str) -> Result<()> {
    let setting = known(key)?;
    let text = read(path)?;
    let mut candidates = Vec::new();
    match setting {
        // The experiment's module reads what was typed, and says why not.
        Setting::Experiment(_, setting) => {
            let value =
                (setting.parse)(raw).map_err(|why| anyhow!("{key} cannot be {raw}: {why}"))?;
            candidates.push(value.to_string().parse::<toml_edit::Value>()?);
        }
        // As TOML first, then as the string it is when that is refused: a
        // host named `true` is still a name.
        Setting::File => {
            if let Some(typed) = typed(raw) {
                candidates.push(typed);
            }
            candidates.push(toml_edit::Value::from(raw));
        }
    }
    let mut first_refusal = None;
    for value in candidates {
        match edited_text(&text, &[(key, Some(value.clone()))]) {
            Ok((edited, config)) => {
                if let Some(why) = config.nightly_refusal(&[key]) {
                    bail!("{key} cannot be {raw}: {why}")
                }
                write(path, &edited)?;
                println!("{key} = {}", value.to_string().trim());
                applied(path, key)?;
                if let Some(note) = note(&edited, key) {
                    println!("{note}");
                }
                return Ok(());
            }
            // No value can go there: the file must change first.
            Err(error @ settings::ConfigError::InTheWay { .. }) => {
                bail!("{error}; `amux config edit` opens the file to change it")
            }
            Err(error) => {
                first_refusal.get_or_insert(error);
            }
        }
    }
    // A parse error quotes the file it read, which here is the edited copy;
    // its last line is the reason.
    match first_refusal {
        Some(error) => {
            let error = error.to_string();
            let reason = error
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or(&error);
            bail!("{key} cannot be {raw}: {reason}")
        }
        None => unreachable!("there is always a candidate"),
    }
}

/// `amux config unset`: removes one key, so its default applies.
pub fn unset(path: &Path, key: &str) -> Result<()> {
    known(key)?;
    let text = read(path)?;
    if !settings::edit::is_set(&text, key) {
        println!(
            "{key} is not set in {}; its default applies.",
            path.display()
        );
        return Ok(());
    }
    let (edited, config) = edited_text(&text, &[(key, None)])?;
    if let Some(why) = config.nightly_refusal(&[key]) {
        bail!("{key} cannot go back to its default: {why}")
    }
    write(path, &edited)?;
    println!("{key} is no longer set; its default applies.");
    applied(path, key)?;
    if let Some(note) = note(&edited, key) {
        println!("{note}");
    }
    Ok(())
}

/// What a key does beyond the file the moment it is written: the login
/// item follows `start_at_login` whether or not amux is running.
fn applied(path: &Path, key: &str) -> Result<()> {
    if key == "start_at_login" {
        let config = InstallationConfig::from_file(path)?;
        crate::setup::start_at_login(&config, Some(path))?;
    }
    Ok(())
}

/// `amux config edit`: the file in the person's editor, read back after so
/// a mistake is said at once rather than when amux next starts.
pub fn edit(path: &Path) -> Result<()> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        std::fs::write(path, "").with_context(|| format!("creating {}", path.display()))?;
    }
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| if cfg!(windows) { "notepad" } else { "vi" }.to_owned());
    // An editor is often given with its arguments (`code --wait`), so a
    // shell reads it, as git does.
    let status = if cfg!(windows) {
        Command::new(&editor).arg(path).status()
    } else {
        Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("{editor} \"$@\""))
            .arg(&editor)
            .arg(path)
            .status()
    }
    .with_context(|| format!("starting {editor}"))?;
    if !status.success() {
        bail!("{editor} exited with {status}; the file is as it left it");
    }
    let config = InstallationConfig::from_file(path).with_context(|| {
        format!(
            "{} does not read; `amux config edit` opens it again",
            path.display()
        )
    })?;
    for key in &config.ignored {
        eprintln!("amux: {key} is not a setting this amux knows, so it is ignored");
    }
    for name in config.experiments.unknown_names() {
        eprintln!("amux: this amux has no experiment named {name:?}, so it is ignored");
    }
    for warning in node::agents::configured(&config).1 {
        eprintln!("amux: {warning}");
    }
    Ok(())
}

/// Where a key's value lives.
#[derive(Clone, Copy)]
enum Setting {
    /// The config file's own schema.
    File,
    /// An experiment's own table, as its module reads it.
    Experiment(&'static Experiment, &'static ExperimentKey),
}

/// Every key is accepted, but an unknown one is answered with the everyday
/// ones only: how amux is deployed is for whoever deploys it, who knows the
/// keys from the parameters page. A key under an experiment's own table is
/// that experiment's to know.
fn known(key: &str) -> Result<Setting> {
    let keys = installation_keys();
    // An ACP agent's remembered picks are keyed by its id, which no fixed
    // list can hold.
    if keys.iter().any(|known| known == key) || settings::is_new_agent_key(key) {
        return Ok(Setting::File);
    }
    if let Some(rest) = key.strip_prefix("experiments.") {
        let (name, setting) = rest.split_once('.').unwrap_or((rest, ""));
        return settings::experiments::key(name, setting)
            .map(|(experiment, setting)| Setting::Experiment(experiment, setting))
            .map_err(|why| anyhow!("{key} is not a setting: {why}"));
    }
    let everyday: Vec<&str> = keys
        .iter()
        .map(String::as_str)
        .filter(|key| !is_deployment_key(key))
        .collect();
    bail!(
        "{key} is not a setting; the settings are {}",
        everyday.join(", ")
    )
}

fn read(path: &Path) -> Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    node::write_durably(path, text.as_bytes())
        .with_context(|| format!("writing {}", path.display()))
}

/// What a running amux says as it restarts to apply an experiment change.
const APPLYING: &str = "A running amux restarts to apply it once the work it has under way settles; agents keep running.";

/// When a running amux picks the change up, for the settings where that is
/// not simply the next time it reads them; `edited` is the file as written.
fn note(edited: &str, key: &str) -> Option<&'static str> {
    match key {
        "channel" => {
            Some("The supervisor follows it from its next check; `amux update` checks now.")
        }
        "telemetry" => Some(
            "A running daemon follows it at once: it stops sending, or starts, and nothing \
             recorded while it was off is sent.",
        ),
        "auto_reports" => Some(
            "A running daemon follows it from its next report. Reports go to the account each \
             profile is signed in to, and hold the records of what amux's parts concluded and \
             amux's own masked logs, never what anybody wrote.",
        ),
        "supervisor" | "updates" | "root" => {
            Some("amux uses it from its next start: `amux server stop`, then any amux command.")
        }
        "experiments.enabled" => Some(APPLYING),
        // An experiment's own setting: a running amux restarts for it only
        // while the experiment is on, since otherwise it changes nothing.
        _ if let Some(rest) = key.strip_prefix("experiments.") => {
            let on = rest
                .split('.')
                .next()
                .and_then(settings::experiments::named)
                .zip(InstallationConfig::from_toml(edited).ok())
                .is_some_and(|(experiment, config)| config.experiments.is_on(experiment));
            Some(if on {
                APPLYING
            } else {
                "The experiment is off, so this applies once it is switched on."
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, text).unwrap();
        (dir, path)
    }

    /// A running amux restarts for an experiment's own setting only while
    /// the experiment is on, and says so.
    #[test]
    fn an_experiments_setting_says_it_applies_while_the_experiment_is_on() {
        let on = "[experiments]\nenabled = [\"suspension\"]\n";
        assert_eq!(note(on, "experiments.suspension.after"), Some(APPLYING));
        assert_eq!(note(on, "experiments.enabled"), Some(APPLYING));
        assert_eq!(
            note("", "experiments.suspension.after"),
            Some("The experiment is off, so this applies once it is switched on.")
        );
    }

    #[test]
    fn a_set_keeps_the_rest_of_the_file_and_types_the_value() {
        let (_dir, path) = file("# mine\nchannel = \"stable\"\n\n[ui]\ntheme = \"dark\" # kept\n");
        set(&path, "keep_awake", "false").unwrap();
        set(&path, "telemetry", "false").unwrap();
        set(&path, "ui.color", "ansi").unwrap();
        set(&path, "new_agent.claude.model", "sonnet").unwrap();
        set(&path, "new_agent.opencode.model", "anthropic/sonnet").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# mine\nchannel = \"stable\"\n"), "{text}");
        assert!(text.contains("keep_awake = false"), "{text}");
        assert!(text.contains("theme = \"dark\" # kept"), "{text}");
        assert!(text.contains("color = \"ansi\""), "{text}");
        assert!(text.contains("telemetry = false"), "{text}");
        let config = InstallationConfig::from_file(&path).unwrap();
        assert_eq!(
            config.new_agent.of("claude").model.as_deref(),
            Some("sonnet")
        );
        assert_eq!(
            config.new_agent.of("opencode").model.as_deref(),
            Some("anthropic/sonnet")
        );
        assert!(!config.telemetry);
    }

    /// Nightly is refused while usage counts or reports are off, and they
    /// are refused off while on nightly, each saying what to run first, with
    /// the file left alone.
    #[test]
    fn nightly_needs_telemetry_and_auto_reports_on() {
        let (_dir, path) = file("telemetry = false\n");
        let error = set(&path, "channel", "nightly").unwrap_err().to_string();
        assert!(
            error.contains("needs telemetry and auto_reports on"),
            "{error}"
        );
        assert!(
            error.contains("amux config set auto_reports true"),
            "{error}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "telemetry = false\n"
        );

        set(&path, "telemetry", "true").unwrap();
        set(&path, "auto_reports", "true").unwrap();
        set(&path, "channel", "nightly").unwrap();
        for key in ["telemetry", "auto_reports"] {
            let before = std::fs::read_to_string(&path).unwrap();
            let error = set(&path, key, "false").unwrap_err().to_string();
            assert!(error.contains(&format!("{key} stays on")), "{error}");
            assert!(error.contains("amux config set channel stable"), "{error}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        }
        // Unset, auto_reports is off: so it stays set.
        assert!(unset(&path, "auto_reports").is_err());

        set(&path, "channel", "stable").unwrap();
        set(&path, "telemetry", "false").unwrap();
        let config = InstallationConfig::from_file(&path).unwrap();
        assert!(!config.telemetry && config.auto_reports);
    }

    #[test]
    fn a_value_that_reads_as_toml_but_not_for_the_key_is_taken_as_a_string() {
        let (_dir, path) = file("");
        set(&path, "host_name", "true").unwrap();
        assert_eq!(
            InstallationConfig::from_file(&path)
                .unwrap()
                .host_name
                .as_deref(),
            Some("true")
        );
    }

    #[test]
    fn a_bad_value_or_an_unknown_key_leaves_the_file_alone() {
        let (_dir, path) = file("channel = \"stable\"\n");
        let error = set(&path, "channel", "weekly").unwrap_err().to_string();
        assert!(error.contains("channel cannot be weekly"), "{error}");
        let error = set(&path, "theme", "dark").unwrap_err().to_string();
        assert!(error.contains("theme is not a setting"), "{error}");
        assert!(error.contains("ui.theme"), "{error}");
        assert!(
            !error.contains("releases_url") && !error.contains("agent.grace_secs"),
            "the deployment keys stay out of the everyday list: {error}"
        );
        // They are still settings.
        set(&path, "agent.grace_secs", "60").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "channel = \"stable\"\n\n[agent]\ngrace_secs = 60\n"
        );
    }

    #[test]
    fn an_experiments_own_setting_is_read_and_written_by_its_module() {
        use settings::experiments::SUSPENSION;
        use settings::experiments::suspension::Suspension;

        let (_dir, path) = file("[experiments]\nenabled = [\"suspension\"]\n");
        let after = "experiments.suspension.after";
        assert_eq!(value(&path, after).unwrap(), "30m", "unset, the default");
        set(&path, after, "1h 30m").unwrap();
        assert_eq!(value(&path, after).unwrap(), "1h 30m");
        let config = InstallationConfig::from_file(&path).unwrap();
        assert_eq!(
            Suspension::read(config.experiments.table(&SUSPENSION))
                .0
                .after,
            std::time::Duration::from_secs(90 * 60),
            "the daemon reads what was written"
        );

        // A value the experiment cannot use is refused, the file left alone.
        let before = std::fs::read_to_string(&path).unwrap();
        let error = set(&path, after, "soon").unwrap_err().to_string();
        assert!(
            error.contains("experiments.suspension.after cannot be soon"),
            "{error}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);

        unset(&path, after).unwrap();
        assert_eq!(value(&path, after).unwrap(), "30m");
        assert_eq!(
            value(&path, "experiments.enabled").unwrap(),
            "[\"suspension\"]",
            "the switch is still the file's own key"
        );
    }

    #[test]
    fn an_unknown_experiment_or_experiment_setting_says_what_there_is() {
        let (_dir, path) = file("");
        let error = value(&path, "experiments.teleport.range")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("no experiment named \"teleport\""),
            "{error}"
        );
        assert!(error.contains("workspaces, suspension"), "{error}");
        let error = set(&path, "experiments.suspension.before", "3")
            .unwrap_err()
            .to_string();
        assert!(error.contains("no setting \"before\""), "{error}");
        assert!(error.contains("experiments.suspension.after"), "{error}");
        let error = value(&path, "experiments.suspension")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("the suspension experiment's settings are experiments.suspension.after"),
            "{error}"
        );
        let error = value(&path, "experiments.workspaces.where")
            .unwrap_err()
            .to_string();
        assert!(error.contains("has no settings of its own"), "{error}");
        assert!(std::fs::read_to_string(&path).unwrap().is_empty());
    }

    /// The reader ignores an experiment's table that is not a table, so its
    /// settings read as their defaults; a set under it is refused, saying
    /// which key is in the way, with the file left alone.
    #[test]
    fn a_set_under_a_key_that_is_no_table_says_which_key_is_in_the_way() {
        let text = "[experiments]\nsuspension = 7\n";
        let (_dir, path) = file(text);
        let after = "experiments.suspension.after";
        assert_eq!(value(&path, after).unwrap(), "30m");
        let error = set(&path, after, "1h").unwrap_err().to_string();
        assert!(error.contains("experiments.suspension = 7"), "{error}");
        assert!(error.contains("amux config edit"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn unset_removes_the_key_alone() {
        let (_dir, path) = file("channel = \"stable\"\n[ui]\ntheme = \"dark\"\ncolor = \"ansi\"\n");
        unset(&path, "ui.theme").unwrap();
        unset(&path, "ui.theme").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "channel = \"stable\"\n[ui]\ncolor = \"ansi\"\n"
        );
    }
}
