//! What a sandbox gets for the sign-ins it has: files, and variables for
//! every agent, terminal and script started in it.

use std::collections::BTreeMap;

use serde_json::json;

use crate::pass::Pass;
use crate::{CLAUDE, CODEX, GITHUB, keys};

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
    pub codex_auth: Option<String>,
    /// What Git's helper answers with.
    pub github_token: Option<String>,
}

/// What a sandbox with `sign_ins`, each program's secret by its name, gets.
pub fn inside(sign_ins: &BTreeMap<String, String>) -> Inside {
    let mut inside = Inside::default();
    let variables = &mut inside.variables;
    variables.insert("CODEX_REVOKE_TOKEN_URL_OVERRIDE".into(), NOWHERE.into());
    for (program, secret) in sign_ins {
        match program.as_str() {
            CLAUDE => {
                let name = match secret.starts_with("sk-ant-oat") {
                    true => "CLAUDE_CODE_OAUTH_TOKEN",
                    false => "ANTHROPIC_API_KEY",
                };
                variables.insert(name.into(), secret.clone());
            }
            CODEX => inside.codex_auth = Some(codex_auth(secret)),
            GITHUB => {
                variables.insert("GH_TOKEN".into(), secret.clone());
                inside.github_token = Some(secret.clone());
            }
            _ => variables.extend(keys::read(secret)),
        }
    }
    inside
}

/// Codex's sign-in file for `secret`: a pass, with nothing where what gets
/// the next one would be, or an API key.
fn codex_auth(secret: &str) -> String {
    let auth = match Pass::read(secret) {
        Some(pass) => json!({
            "auth_mode": "chatgpt",
            "OPENAI_API_KEY": null,
            "tokens": {
                // Codex reads its person's plan and account from this one,
                // and the pass says the same of them.
                "id_token": secret,
                "access_token": secret,
                "refresh_token": "",
                "account_id": pass.account,
            },
            "last_refresh": rfc3339(pass.issued_ms),
        }),
        None => json!({ "auth_mode": "apikey", "OPENAI_API_KEY": secret }),
    };
    auth.to_string()
}

fn rfc3339(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;

    use super::*;

    #[test]
    fn each_sign_in_goes_where_its_program_looks() {
        let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let claims = r#"{"iat":1766000000,"exp":1766864000,"https://api.openai.com/auth":{"chatgpt_account_id":"acct"}}"#;
        let pass = format!("e30.{}.c2ln", engine.encode(claims));
        let sign_ins = BTreeMap::from([
            (CLAUDE.to_owned(), "sk-ant-oat01-x".to_owned()),
            (CODEX.to_owned(), pass.clone()),
            (GITHUB.to_owned(), "gho_x".to_owned()),
            ("grok".to_owned(), r#"{"XAI_API_KEY":"k"}"#.to_owned()),
        ]);
        let got = inside(&sign_ins);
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
        let auth: serde_json::Value = serde_json::from_str(&got.codex_auth.unwrap()).unwrap();
        assert_eq!(auth["tokens"]["access_token"], pass);
        assert_eq!(auth["tokens"]["refresh_token"], "");
        assert_eq!(auth["tokens"]["account_id"], "acct");
        assert_eq!(auth["last_refresh"], "2025-12-17T19:33:20Z");

        let keys = BTreeMap::from([
            (CLAUDE.to_owned(), "sk-ant-api03-x".to_owned()),
            (CODEX.to_owned(), "sk-proj-x".to_owned()),
        ]);
        let got = inside(&keys);
        assert_eq!(got.variables["ANTHROPIC_API_KEY"], "sk-ant-api03-x");
        let auth: serde_json::Value = serde_json::from_str(&got.codex_auth.unwrap()).unwrap();
        assert_eq!(auth["OPENAI_API_KEY"], "sk-proj-x");
        assert!(auth.get("tokens").is_none());
    }
}
