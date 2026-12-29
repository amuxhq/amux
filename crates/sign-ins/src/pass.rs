//! Codex's pass: what lets it work for about ten days, and cannot get the
//! next one.

use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};

/// What the pass says of itself. Its signature is not checked: it came from
/// the person's own Codex, and only when it ends is read from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    pub issued_ms: i64,
    pub ends_ms: i64,
    /// The ChatGPT account it is for.
    pub account: Option<String>,
    /// Its person's address there.
    pub email: Option<String>,
}

#[derive(Deserialize)]
struct Claims {
    iat: i64,
    exp: i64,
    #[serde(rename = "https://api.openai.com/auth", default)]
    auth: Auth,
    #[serde(rename = "https://api.openai.com/profile", default)]
    profile: Profile,
}

#[derive(Default, Deserialize)]
struct Profile {
    email: Option<String>,
}

#[derive(Default, Deserialize)]
struct Auth {
    chatgpt_account_id: Option<String>,
}

impl Pass {
    /// What `file`, one that [`file`] made, holds.
    pub fn read(file: &[u8]) -> Option<Pass> {
        let auth: Value = serde_json::from_slice(file).ok()?;
        Pass::of(auth["tokens"]["access_token"].as_str()?)
    }

    /// Reads `token`, a JWT; none for anything else, as an API key is.
    pub fn of(token: &str) -> Option<Pass> {
        let mut parts = token.split('.');
        let (_, claims, _) = (parts.next()?, parts.next()?, parts.next()?);
        let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(claims)
            .ok()?;
        let claims: Claims = serde_json::from_slice(&claims).ok()?;
        Some(Pass {
            issued_ms: claims.iat.checked_mul(1000)?,
            ends_ms: claims.exp.checked_mul(1000)?,
            account: claims.auth.chatgpt_account_id,
            email: claims.profile.email,
        })
    }

    /// When the next one is got: halfway, so a sandbox always starts with
    /// days left, and the computer that owns the sign-in may be off for days.
    /// No sooner, because each one Codex gets changes the sign-in it keeps.
    pub fn renew_at_ms(&self) -> i64 {
        self.issued_ms + (self.ends_ms - self.issued_ms) / 2
    }
}

/// Codex's sign-in file for `token`, a pass, with nothing where what gets the
/// next one would be.
pub fn file(token: &str) -> Option<Vec<u8>> {
    let pass = Pass::of(token)?;
    let issued = jiff::Timestamp::from_millisecond(pass.issued_ms).ok()?;
    let auth = json!({
        "auth_mode": "chatgpt",
        "OPENAI_API_KEY": null,
        "tokens": {
            // Codex reads its person's plan and account from this one, and
            // the pass says the same of them.
            "id_token": token,
            "access_token": token,
            "refresh_token": "",
            "account_id": pass.account,
        },
        "last_refresh": issued.to_string(),
    });
    Some(auth.to_string().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(claims: &str) -> String {
        let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        format!("e30.{}.c2ln", engine.encode(claims))
    }

    #[test]
    fn a_pass_says_when_it_ends_and_whose_it_is() {
        let token = jwt(
            r#"{"iat":1766000000,"exp":1766864000,"https://api.openai.com/auth":{"chatgpt_account_id":"acct"},"https://api.openai.com/profile":{"email":"ada@example.com"}}"#,
        );
        let pass = Pass::of(&token).unwrap();
        assert_eq!(pass.issued_ms, 1_766_000_000_000);
        assert_eq!(pass.ends_ms, 1_766_864_000_000);
        assert_eq!(pass.account.as_deref(), Some("acct"));
        assert_eq!(pass.email.as_deref(), Some("ada@example.com"));
        assert_eq!(pass.renew_at_ms(), 1_766_432_000_000);
        assert_eq!(Pass::of("sk-proj-abc"), None);
        assert_eq!(Pass::of(&jwt(r#"{"iat":100}"#)), None);

        let file = file(&token).unwrap();
        assert_eq!(Pass::read(&file), Some(pass));
        let auth: Value = serde_json::from_slice(&file).unwrap();
        assert_eq!(auth["tokens"]["access_token"], token);
        assert_eq!(auth["tokens"]["refresh_token"], "");
        assert_eq!(auth["tokens"]["account_id"], "acct");
        assert_eq!(auth["last_refresh"], "2025-12-17T19:33:20Z");
    }
}
