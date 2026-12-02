//! Shared Claude Code process launch construction.

use std::path::Path;

use anyhow::{Context, Result};
use serde_json::Value;

/// The variable naming the folder Claude reads an organization's managed
/// settings from, in place of the platform's own.
pub const MANAGED_SETTINGS_PATH_ENV: &str = "CLAUDE_CODE_MANAGED_SETTINGS_PATH";

/// Whether an organization manages Claude's MCP servers: a
/// `managed-mcp.json` in the managed-settings folder, the one `folder`
/// names (from [`MANAGED_SETTINGS_PATH_ENV`]) or else the platform's.
/// Claude then refuses `--strict-mcp-config` and any server added on its
/// command line, and does not start.
pub fn managed_mcp(folder: Option<&Path>) -> bool {
    let platform = if cfg!(target_os = "macos") {
        Some(Path::new("/Library/Application Support/ClaudeCode"))
    } else if cfg!(windows) {
        Some(Path::new(r"C:\Program Files\ClaudeCode"))
    } else if cfg!(unix) {
        Some(Path::new("/etc/claude-code"))
    } else {
        None
    };
    folder
        .or(platform)
        .is_some_and(|folder| folder.join("managed-mcp.json").exists())
}

/// Claude variables inherited from a parent Claude session that must not
/// reach a newly hosted session.
pub const CHILD_SESSION_ENV_SCRUB: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "AI_AGENT",
    "TRACEPARENT",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_BRIDGE_SESSION_ID",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
];

/// Read each user `--settings` source relative to `cwd` and merge it in order.
pub fn load_user_settings(cwd: &Path, sources: &[String]) -> Result<Option<Value>> {
    let mut merged = Value::Object(serde_json::Map::new());
    for source in sources {
        deep_merge(&mut merged, read_settings(cwd, source)?);
    }
    Ok((!sources.is_empty()).then_some(merged))
}

/// Merge the permission rules amux pins, `allow`, after the user's settings,
/// so a user setting adds to them rather than replacing them: the result
/// is Claude's one `--settings` value.
pub fn merged_settings(user: Option<Value>, allow: &[String]) -> Value {
    let mut merged = user.unwrap_or_else(|| Value::Object(serde_json::Map::new()));
    if !allow.is_empty() {
        deep_merge(
            &mut merged,
            serde_json::json!({"permissions": {"allow": allow}}),
        );
    }
    merged
}

/// Remove and return every user settings source from an argument list.
pub fn take_settings_args(args: &mut Vec<String>) -> Result<Vec<String>> {
    let mut retained = Vec::with_capacity(args.len());
    let mut settings = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--settings" => {
                let value = args
                    .get(index + 1)
                    .filter(|value| !value.starts_with('-'))
                    .context("Claude --settings requires a JSON string or file path")?;
                settings.push(value.clone());
                index += 2;
            }
            arg if arg.starts_with("--settings=") => {
                settings.push(arg["--settings=".len()..].to_string());
                index += 1;
            }
            _ => {
                retained.push(args[index].clone());
                index += 1;
            }
        }
    }
    *args = retained;
    Ok(settings)
}

fn read_settings(cwd: &Path, source: &str) -> Result<Value> {
    let value: Value = match serde_json::from_str(source) {
        Ok(value) => value,
        Err(json_error) => {
            let path = Path::new(source);
            let path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                cwd.join(path)
            };
            let contents = std::fs::read_to_string(&path).with_context(|| {
                format!(
                    "Claude --settings value is neither JSON ({json_error}) nor a readable file at {}",
                    path.display()
                )
            })?;
            serde_json::from_str(&contents).with_context(|| {
                format!(
                    "failed to parse Claude settings file {} as JSON",
                    path.display()
                )
            })?
        }
    };
    if !value.is_object() {
        anyhow::bail!("Claude --settings must contain a JSON object");
    }
    Ok(value)
}

fn deep_merge(destination: &mut Value, addition: Value) {
    match (destination, addition) {
        (Value::Object(destination), Value::Object(addition)) => {
            for (key, value) in addition {
                match destination.get_mut(&key) {
                    Some(existing) => deep_merge(existing, value),
                    None => {
                        destination.insert(key, value);
                    }
                }
            }
        }
        (Value::Array(destination), Value::Array(mut addition)) => {
            destination.append(&mut addition);
        }
        (destination, addition) => *destination = addition,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_settings_keep_the_users_and_add_amuxs_rules_to_theirs() {
        let user = serde_json::json!({
            "theme": "dark",
            "permissions": {"allow": ["Bash(ls)"]},
        });
        let settings = merged_settings(Some(user), &["Read(/managed/artifacts/**)".into()]);
        assert_eq!(settings["theme"], "dark");
        assert_eq!(
            settings["permissions"]["allow"],
            serde_json::json!(["Bash(ls)", "Read(/managed/artifacts/**)"])
        );
        assert!(settings.get("crossSessionInbound").is_none());
        assert!(settings.get("hooks").is_none());
    }

    #[test]
    fn user_settings_load_inline_and_relative_files_in_order() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"nested":{"file":true},"choice":"file"}"#,
        )
        .unwrap();
        let sources = vec![
            r#"{"nested":{"inline":true},"choice":"inline"}"#.to_string(),
            "settings.json".to_string(),
        ];
        let loaded = load_user_settings(dir.path(), &sources).unwrap().unwrap();
        assert_eq!(loaded["nested"]["inline"], true);
        assert_eq!(loaded["nested"]["file"], true);
        assert_eq!(loaded["choice"], "file");
    }

    #[test]
    fn scrub_is_explicit_and_preserves_user_configuration() {
        assert!(CHILD_SESSION_ENV_SCRUB.contains(&"CLAUDE_CODE_CHILD_SESSION"));
        assert!(CHILD_SESSION_ENV_SCRUB.contains(&"CLAUDE_CODE_MESSAGING_TOKEN"));
        assert!(!CHILD_SESSION_ENV_SCRUB.contains(&"CLAUDE_CONFIG_DIR"));
    }
}
