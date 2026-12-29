//! Putting the sign-ins a sandbox was given where its programs look, and
//! taking away what it is no longer given.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use prost::Message as _;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use sign_ins::inside::{ANTIGRAVITY_SETTINGS, FILES};
use wire::shared_sign_in::SignIn;
use wire::{SharedSignIn, SharedValue};

use crate::scripts::hex;

pub(crate) const SIGN_IN: &str = "sign-in/";

/// Where things are on this machine.
pub struct Places {
    /// The home of whom the agents run as.
    pub home: PathBuf,
    /// A private folder of the daemon's. The daemon and all it starts have
    /// [`Places::given`] in [`agent_dir::given::FILE_VARIABLE`].
    pub private: PathBuf,
    /// The Git settings every program here reads: `/etc/gitconfig`.
    pub git_settings: PathBuf,
}

impl Places {
    /// The variables given to every agent, terminal and script started here.
    pub fn given(&self) -> PathBuf {
        self.private.join("given")
    }

    fn github_token(&self) -> PathBuf {
        self.private.join("github-token")
    }

    /// The hash of each file last put here, by its path from the home.
    fn put(&self) -> PathBuf {
        self.private.join("put")
    }
}

/// Makes this machine's sign-ins what `values` holds of them, and no others.
/// Programs already running keep what they started with, but for Codex and
/// Git, which look again. With no values at all, nothing is left of any.
///
/// A program's own file is written when what it was given changed, and taken
/// away only where it was put here: what the program made of it since is
/// newer, and one it signed in to by itself is nobody else's.
///
/// Whether a program has something else now than it was started with.
pub fn apply(places: &Places, values: &[SharedValue]) -> io::Result<bool> {
    let mut inside = sign_ins::inside::inside(held(values));
    // Agents run as root here. Claude Code refuses root any launch that may
    // come to skip permissions, as every one of amux's may, unless it is told
    // that the machine is a sandbox.
    inside.variables.insert("IS_SANDBOX".into(), "1".into());
    os::fs::create_private_dir(&places.private)?;
    let given = std::fs::read(places.given()).ok();
    agent_dir::given::write(&places.given(), &inside.variables)?;
    let mut changed = given != std::fs::read(places.given()).ok();
    let token = inside.github_token.as_deref();
    put(&places.github_token(), token.map(str::as_bytes))?;

    let before: Option<Value> = std::fs::read(places.put())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let mut now = json!({});
    for file in FILES {
        let path = places.home.join(file);
        let was = before.as_ref().and_then(|before| before[file].as_str());
        let Some(contents) = inside.files.get(file) else {
            if was.is_some() {
                changed = true;
                put(&path, None)?;
            }
            continue;
        };
        let hash = hex(Sha256::digest(contents));
        if was != Some(&hash) || !path.exists() {
            changed = true;
            put(&path, Some(contents))?;
        }
        now[file] = json!(hash);
    }
    put(&places.put(), Some(now.to_string().as_bytes()))?;
    let settings = places.home.join(ANTIGRAVITY_SETTINGS);
    if !settings.exists() && !inside.antigravity_by_key {
        return Ok(changed);
    }
    change_json(&settings, |state| {
        if inside.antigravity_by_key {
            state["modelProvider"] = json!("gemini");
        } else if let Some(state) = state.as_object_mut() {
            // Else it would look for a key, whatever it is signed in to.
            state.remove("modelProvider");
        }
    })?;
    Ok(changed)
}

/// Changes what the JSON file at `path` holds, an object, which it is made
/// as where there is none.
fn change_json(path: &Path, change: impl FnOnce(&mut Value)) -> io::Result<()> {
    let mut state: Value = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error),
    };
    change(&mut state);
    put(path, Some(state.to_string().as_bytes()))
}

fn held(values: &[SharedValue]) -> BTreeMap<String, SignIn> {
    values
        .iter()
        .filter_map(|value| {
            let program = value.name.strip_prefix(SIGN_IN)?;
            let sign_in = SharedSignIn::decode(value.value.as_deref()?).ok()?;
            Some((program.to_owned(), sign_in.sign_in?))
        })
        .collect()
}

fn put(path: &Path, contents: Option<&[u8]>) -> io::Result<()> {
    match contents {
        Some(contents) => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            os::fs::write_durably(path, contents)
        }
        None => match std::fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
    }
}

/// Sets this machine's programs up to use the sign-ins, once for a disk:
/// nothing here is a secret, and a copy of the disk may keep it. `project` is
/// where the repository is.
///
/// Git asks a helper that reads the token as it is then, and reaches GitHub
/// over HTTPS however an address is written, because the token is no use
/// over SSH. Claude Code is told that its first questions were answered:
/// without that it shows them and ignores the token.
pub fn prepare(places: &Places, project: &Path) -> io::Result<()> {
    let token = places.github_token();
    let token = token.display();
    let helper = format!(
        "!f() {{ [ \"$1\" = get ] && [ -s '{token}' ] && \
         printf 'username=x-access-token\\npassword=%s\\n' \"$(cat '{token}')\"; }}; f"
    );
    set_git(places, "credential.https://github.com.helper", &[&helper])?;
    set_git(
        places,
        "url.https://github.com/.insteadOf",
        &["git@github.com:", "ssh://git@github.com/"],
    )?;

    let path = places.home.join(".claude.json");
    change_json(&path, |state| {
        state["hasCompletedOnboarding"] = json!(true);
        let project = project.display().to_string();
        state["projects"][project]["hasTrustDialogAccepted"] = json!(true);
    })
}

/// Makes `values` all that `name` holds.
fn set_git(places: &Places, name: &str, values: &[&str]) -> io::Result<()> {
    let git = |args: &[&str]| {
        let mut git = Command::new("git");
        git.arg("config").arg("--file").arg(&places.git_settings);
        git.args(args).output()
    };
    // Fails where it holds nothing yet, which is as good.
    git(&["--unset-all", name])?;
    for value in values {
        let set = git(&["--add", name, value])?;
        if !set.status.success() {
            let why = String::from_utf8_lossy(&set.stderr).trim().to_owned();
            return Err(io::Error::other(format!("setting Git's {name}: {why}")));
        }
    }
    Ok(())
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use std::process::Stdio;

    use wire::shared_sign_in::Variables;

    use super::*;

    fn given(program: &str, sign_in: SignIn) -> SharedValue {
        let sign_in = SharedSignIn {
            sign_in: Some(sign_in),
            ..Default::default()
        };
        SharedValue {
            name: format!("{SIGN_IN}{program}"),
            stamp: None,
            value: Some(sign_in.encode_to_vec()),
        }
    }

    /// Git is signed in to GitHub however its address is written, with the
    /// token of the moment, and signed out once the sandbox is given none;
    /// then nothing here holds what it was given.
    #[test]
    fn git_uses_the_token_of_the_moment_and_nothing_is_left_after() {
        let dir = tempfile::tempdir().unwrap();
        let places = Places {
            home: dir.path().join("home dir"),
            private: dir.path().join("private"),
            git_settings: dir.path().join("gitconfig"),
        };
        std::fs::create_dir_all(&places.home).unwrap();
        std::fs::write(places.home.join(".claude.json"), r#"{"kept":1}"#).unwrap();
        // Twice, as after every wake.
        for _ in 0..2 {
            prepare(&places, Path::new("/work/shop")).unwrap();
        }
        let git = |args: &[&str]| {
            let mut git = Command::new("git");
            git.args(args)
                // None of this computer's own settings, or its keychain.
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", &places.git_settings)
                .env("GIT_TERMINAL_PROMPT", "0")
                .env_remove("GIT_ASKPASS")
                .env_remove("SSH_ASKPASS")
                .current_dir(dir.path())
                .stdin(Stdio::from(
                    std::fs::File::open(dir.path().join("ask")).unwrap(),
                ));
            String::from_utf8(git.output().unwrap().stdout).unwrap()
        };
        std::fs::write(
            dir.path().join("ask"),
            "protocol=https\nhost=github.com\n\n",
        )
        .unwrap();
        for token in ["gho_first", "gho_second"] {
            apply(&places, &[given("github", SignIn::Token(token.to_owned()))]).unwrap();
            let filled = git(&["credential", "fill"]);
            assert!(filled.contains(&format!("password={token}\n")));
        }
        for address in [
            "git@github.com:acme/shop.git",
            "ssh://git@github.com/acme/shop.git",
        ] {
            let reached = git(&["ls-remote", "--get-url", address]);
            assert_eq!(reached, "https://github.com/acme/shop.git\n");
        }

        apply(
            &places,
            &[
                given("codex", SignIn::ApiKey("sk-PLANTED".into())),
                given("claude", SignIn::ApiKey("sk-PLANTED".into())),
            ],
        )
        .unwrap();
        let codex_auth = places.home.join(".codex/auth.json");
        assert!(codex_auth.exists());
        assert!(!git(&["credential", "fill"]).contains("password"));
        apply(&places, &[]).unwrap();
        let given = std::fs::read_to_string(places.given()).unwrap();
        assert!(given.contains("IS_SANDBOX=1\0"), "{given:?}");
        for file in [
            places.given(),
            places.git_settings.clone(),
            places.home.join(".claude.json"),
        ] {
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(
                !text.contains("PLANTED") && !text.contains("gho_"),
                "{file:?}"
            );
        }
        assert!(!codex_auth.exists() && !places.github_token().exists());
        let state = std::fs::read(places.home.join(".claude.json")).unwrap();
        let state: Value = serde_json::from_slice(&state).unwrap();
        let expected = json!({
            "kept": 1,
            "hasCompletedOnboarding": true,
            "projects": { "/work/shop": { "hasTrustDialogAccepted": true } },
        });
        assert_eq!(state, expected);
    }

    /// What a program renewed is not undone by being told the same again, and
    /// a sign-in made here is not taken away for being shared with nobody.
    #[test]
    fn a_programs_own_file_changes_only_with_what_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let places = Places {
            home: dir.path().join("home"),
            private: dir.path().join("private"),
            git_settings: dir.path().join("gitconfig"),
        };
        let auth = places.home.join(".grok/auth.json");
        let read = || std::fs::read_to_string(&auth).ok();
        std::fs::create_dir_all(auth.parent().unwrap()).unwrap();
        std::fs::write(&auth, "its own").unwrap();
        apply(&places, &[]).unwrap();
        assert_eq!(read().as_deref(), Some("its own"));

        let shared = |pass: &str| [given("grok", SignIn::Pass(pass.into()))];
        apply(&places, &shared("one")).unwrap();
        assert_eq!(read().as_deref(), Some("one"));
        std::fs::write(&auth, "one, renewed").unwrap();
        assert!(!apply(&places, &shared("one")).unwrap());
        assert_eq!(read().as_deref(), Some("one, renewed"));
        assert!(apply(&places, &shared("two")).unwrap());
        assert_eq!(read().as_deref(), Some("two"));
        apply(&places, &[]).unwrap();
        assert_eq!(read(), None);
    }

    /// Antigravity reads a key only when its settings say so.
    #[test]
    fn antigravity_is_told_to_use_a_key_and_not_to() {
        let dir = tempfile::tempdir().unwrap();
        let places = Places {
            home: dir.path().join("home"),
            private: dir.path().join("private"),
            git_settings: dir.path().join("gitconfig"),
        };
        let provider = || {
            let bytes = std::fs::read(places.home.join(ANTIGRAVITY_SETTINGS)).ok()?;
            let state: Value = serde_json::from_slice(&bytes).unwrap();
            Some(state["modelProvider"].as_str()?.to_owned())
        };
        let key = SignIn::Variables(Variables {
            values: [("GEMINI_API_KEY".to_owned(), "k".to_owned())].into(),
        });
        apply(&places, &[given("antigravity", SignIn::Pass(b"p".into()))]).unwrap();
        assert_eq!(provider(), None);
        apply(&places, &[given("antigravity", key)]).unwrap();
        assert_eq!(provider().as_deref(), Some("gemini"));
        apply(&places, &[given("antigravity", SignIn::Pass(b"p".into()))]).unwrap();
        assert_eq!(provider(), None);
    }
}
