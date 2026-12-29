//! What a sandbox gets for the sign-ins it has: files, and variables for
//! every agent, terminal and script started in it.

use std::collections::BTreeMap;

use serde_json::json;
use wire::shared_sign_in::SignIn;

use crate::{CLAUDE, CODEX, GITHUB};

/// An address nothing answers at. Codex signs out by asking OpenAI to
/// revoke what it holds, and all a sandbox holds is the pass its person's
/// own computer is using too; so in a sandbox it asks here.
const NOWHERE: &str = "http://127.0.0.1:9/";

/// What a sandbox gets. A file it has no sign-in for is absent, and taken
/// away where there was one.
#[derive(Default, PartialEq, Eq)]
pub struct Inside {
    pub variables: BTreeMap<String, String>,
    /// `~/.codex/auth.json`.
    pub codex_auth: Option<Vec<u8>>,
    /// What Git's helper answers with.
    pub github_token: Option<String>,
}

/// What a sandbox with `sign_ins`, each by its program's name, gets.
pub fn inside(sign_ins: BTreeMap<String, SignIn>) -> Inside {
    let mut inside = Inside::default();
    let variables = &mut inside.variables;
    variables.insert("CODEX_REVOKE_TOKEN_URL_OVERRIDE".into(), NOWHERE.into());
    for (program, sign_in) in sign_ins {
        match (program.as_str(), sign_in) {
            (CLAUDE, SignIn::Token(token)) => {
                variables.insert("CLAUDE_CODE_OAUTH_TOKEN".into(), token);
            }
            (CLAUDE, SignIn::ApiKey(key)) => {
                variables.insert("ANTHROPIC_API_KEY".into(), key);
            }
            (CODEX, SignIn::Pass(pass)) => inside.codex_auth = Some(pass),
            (CODEX, SignIn::ApiKey(key)) => {
                let auth = json!({ "auth_mode": "apikey", "OPENAI_API_KEY": key });
                inside.codex_auth = Some(auth.to_string().into_bytes());
            }
            (GITHUB, SignIn::Token(token)) => {
                variables.insert("GH_TOKEN".into(), token.clone());
                inside.github_token = Some(token);
            }
            (_, SignIn::Variables(keys)) => variables.extend(keys.values),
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
                ("CLAUDE_CODE_OAUTH_TOKEN", "sk-ant-oat01-x"),
                ("CODEX_REVOKE_TOKEN_URL_OVERRIDE", NOWHERE),
                ("GH_TOKEN", "gho_x"),
                ("XAI_API_KEY", "k"),
            ]
        );
        assert_eq!(got.github_token.as_deref(), Some("gho_x"));
        assert_eq!(got.codex_auth.as_deref(), Some(&b"its file"[..]));

        let got = inside(BTreeMap::from([
            (CLAUDE.to_owned(), SignIn::ApiKey("sk-ant-api03-x".into())),
            (CODEX.to_owned(), SignIn::ApiKey("sk-proj-x".into())),
        ]));
        assert_eq!(got.variables["ANTHROPIC_API_KEY"], "sk-ant-api03-x");
        let auth: serde_json::Value = serde_json::from_slice(&got.codex_auth.unwrap()).unwrap();
        assert_eq!(auth["OPENAI_API_KEY"], "sk-proj-x");
        assert!(auth.get("tokens").is_none());
    }
}
