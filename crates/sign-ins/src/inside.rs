//! What a sandbox gets for the sign-ins it has: files, and variables for
//! every agent, terminal and script started in it.

use std::collections::BTreeMap;

use serde_json::json;
use wire::shared_sign_in::SignIn;

use crate::{ANTIGRAVITY, CLAUDE, CODEX, GITHUB, GROK};

/// An address nothing answers at. Codex signs out by asking OpenAI to
/// revoke what it holds, and all a sandbox holds is the pass its person's
/// own computer is using too; so in a sandbox it asks here.
const NOWHERE: &str = "http://127.0.0.1:9/";

/// Where Codex, Antigravity and Grok keep their sign-ins, from the home folder.
const CODEX_AUTH: &str = ".codex/auth.json";
const GROK_AUTH: &str = ".grok/auth.json";
/// Antigravity's by its name since 1.6, and by the one before, which the part
/// of it amux speaks with still reads in 1.6.1.
pub const ANTIGRAVITY_AUTH: [&str; 2] = [
    ".gemini/antigravity-cli/antigravity-oauth-token-unified",
    ".gemini/antigravity-cli/antigravity-oauth-token",
];
/// Antigravity's settings.
pub const ANTIGRAVITY_SETTINGS: &str = ".gemini/antigravity-cli/settings.json";
/// Every file a sign-in may be in.
pub const FILES: [&str; 4] = [
    CODEX_AUTH,
    ANTIGRAVITY_AUTH[0],
    ANTIGRAVITY_AUTH[1],
    GROK_AUTH,
];

/// What a sandbox gets.
#[derive(Default, PartialEq, Eq)]
pub struct Inside {
    pub variables: BTreeMap<String, String>,
    /// By path from the home folder, of [`FILES`]. One it has no sign-in for
    /// is absent, and taken away where there was one.
    pub files: BTreeMap<&'static str, Vec<u8>>,
    /// Antigravity uses the key in its environment, which it does only when
    /// its settings say so.
    pub antigravity_by_key: bool,
    /// What Git's helper answers with.
    pub github_token: Option<String>,
}

/// What a sandbox with `sign_ins`, each by its program's name, gets.
pub fn inside(sign_ins: BTreeMap<String, SignIn>) -> Inside {
    let mut inside = Inside::default();
    let variables = &mut inside.variables;
    variables.insert("CODEX_REVOKE_TOKEN_URL_OVERRIDE".into(), NOWHERE.into());
    // A sandbox has no keyring, and Antigravity looks in another file after it
    // has failed to find one.
    variables.insert("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".into(), "true".into());
    for (program, sign_in) in sign_ins {
        match (program.as_str(), sign_in) {
            (CLAUDE, SignIn::Token(token)) => {
                variables.insert("CLAUDE_CODE_OAUTH_TOKEN".into(), token);
            }
            (CLAUDE, SignIn::ApiKey(key)) => {
                variables.insert("ANTHROPIC_API_KEY".into(), key);
            }
            (CODEX, SignIn::Pass(pass)) => drop(inside.files.insert(CODEX_AUTH, pass)),
            (CODEX, SignIn::ApiKey(key)) => {
                let auth = json!({ "auth_mode": "apikey", "OPENAI_API_KEY": key });
                inside
                    .files
                    .insert(CODEX_AUTH, auth.to_string().into_bytes());
            }
            (GROK, SignIn::Pass(pass)) => drop(inside.files.insert(GROK_AUTH, pass)),
            (ANTIGRAVITY, SignIn::Pass(pass)) => {
                let files = ANTIGRAVITY_AUTH.map(|path| (path, pass.clone()));
                inside.files.extend(files);
            }
            (GITHUB, SignIn::Token(token)) => {
                variables.insert("GH_TOKEN".into(), token.clone());
                inside.github_token = Some(token);
            }
            (program, SignIn::Variables(keys)) => {
                inside.antigravity_by_key |= program == ANTIGRAVITY;
                variables.extend(keys.values);
            }
            // No program amux knows is signed in like that.
            _ => {}
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use wire::shared_sign_in::Variables;

    use super::*;

    #[test]
    fn each_sign_in_goes_where_its_program_looks() {
        let keys = BTreeMap::from([("XAI_API_KEY".to_owned(), "k".to_owned())]);
        let got = inside(BTreeMap::from([
            (CLAUDE.to_owned(), SignIn::Token("sk-ant-oat01-x".into())),
            (CODEX.to_owned(), SignIn::Pass(b"its file".to_vec())),
            (GITHUB.to_owned(), SignIn::Token("gho_x".into())),
            (
                "grok".to_owned(),
                SignIn::Variables(Variables { values: keys }),
            ),
        ]));
        let variables: Vec<_> = got.variables.iter().map(|(k, v)| (&**k, &**v)).collect();
        assert_eq!(
            variables,
            [
                ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "true"),
                ("CLAUDE_CODE_OAUTH_TOKEN", "sk-ant-oat01-x"),
                ("CODEX_REVOKE_TOKEN_URL_OVERRIDE", NOWHERE),
                ("GH_TOKEN", "gho_x"),
                ("XAI_API_KEY", "k"),
            ]
        );
        assert_eq!(got.github_token.as_deref(), Some("gho_x"));
        assert_eq!(got.files[CODEX_AUTH], b"its file");
        assert!(!got.antigravity_by_key && !got.files.contains_key(GROK_AUTH));

        let got = inside(BTreeMap::from([
            (CLAUDE.to_owned(), SignIn::ApiKey("sk-ant-api03-x".into())),
            (CODEX.to_owned(), SignIn::ApiKey("sk-proj-x".into())),
        ]));
        assert_eq!(got.variables["ANTHROPIC_API_KEY"], "sk-ant-api03-x");
        let auth: serde_json::Value = serde_json::from_slice(&got.files[CODEX_AUTH]).unwrap();
        assert_eq!(auth["OPENAI_API_KEY"], "sk-proj-x");
        assert!(auth.get("tokens").is_none());

        let key = BTreeMap::from([("GEMINI_API_KEY".to_owned(), "k".to_owned())]);
        let by_key = SignIn::Variables(Variables { values: key });
        let got = inside(BTreeMap::from([
            (ANTIGRAVITY.to_owned(), SignIn::Pass(b"google's".to_vec())),
            (GROK.to_owned(), SignIn::Pass(b"xai's".to_vec())),
        ]));
        assert_eq!(got.files[GROK_AUTH], b"xai's");
        assert!(
            ANTIGRAVITY_AUTH
                .iter()
                .all(|path| got.files[path] == b"google's")
        );
        assert!(!got.antigravity_by_key);
        let got = inside(BTreeMap::from([(ANTIGRAVITY.to_owned(), by_key)]));
        assert!(got.antigravity_by_key && got.files.is_empty());
    }
}
