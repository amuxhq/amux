//! Codex's pass: what lets it work for about ten days, and cannot get the
//! next one.

use base64::Engine as _;
use serde::Deserialize;

/// What the pass says of itself. Its signature is not checked: it came from
/// the person's own Codex, and only when it ends is read from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    pub issued_ms: i64,
    pub ends_ms: i64,
    /// The ChatGPT account it is for.
    pub account: Option<String>,
}

#[derive(Deserialize)]
struct Claims {
    iat: i64,
    exp: i64,
    #[serde(rename = "https://api.openai.com/auth", default)]
    auth: Auth,
}

#[derive(Default, Deserialize)]
struct Auth {
    chatgpt_account_id: Option<String>,
}

impl Pass {
    /// Reads `secret`, a JWT; none for anything else, as an API key is.
    pub fn read(secret: &str) -> Option<Pass> {
        let mut parts = secret.split('.');
        let (_, claims, _) = (parts.next()?, parts.next()?, parts.next()?);
        let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(claims)
            .ok()?;
        let claims: Claims = serde_json::from_slice(&claims).ok()?;
        Some(Pass {
            issued_ms: claims.iat.checked_mul(1000)?,
            ends_ms: claims.exp.checked_mul(1000)?,
            account: claims.auth.chatgpt_account_id,
        })
    }

    /// When the next one is got: halfway, so a sandbox always starts with
    /// days left, and the computer that owns the sign-in may be off for days.
    /// No sooner, because each one Codex gets changes the sign-in it keeps.
    pub fn renew_at_ms(&self) -> i64 {
        self.issued_ms + (self.ends_ms - self.issued_ms) / 2
    }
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
        let pass = Pass::read(&jwt(
            r#"{"iat":100,"exp":300,"https://api.openai.com/auth":{"chatgpt_account_id":"acct"}}"#,
        ))
        .unwrap();
        assert_eq!((pass.issued_ms, pass.ends_ms), (100_000, 300_000));
        assert_eq!(pass.account.as_deref(), Some("acct"));
        assert_eq!(pass.renew_at_ms(), 200_000);
        assert_eq!(Pass::read("sk-proj-abc"), None);
        assert_eq!(Pass::read(&jwt(r#"{"iat":100}"#)), None);
    }
}
