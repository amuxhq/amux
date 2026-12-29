//! What of a person's is secret among what a sandbox was given: it goes in no
//! script an agent proposes for others, and in nothing said of one that fails.

use prost::Message as _;
use sandbox_core::settings::{SHORTEST, made, settings, telling};
use wire::shared_sign_in::SignIn;
use wire::{SharedFile, SharedSignIn, SharedValue};

use crate::files::file_name;

/// Something of the person's, and what they would call it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secret {
    pub name: String,
    pub value: Vec<u8>,
}

/// Every secret in what a sandbox was given for `repository`, but for the
/// files `is_absent` says were never put there. A file holds ordinary settings
/// too, which any script may say: those that `is_public`, which the repository
/// itself says, are left out, and so are those nobody could tell from ordinary
/// words.
pub fn secrets(
    values: &[SharedValue],
    repository: &str,
    is_absent: impl Fn(&str) -> bool,
    is_public: impl Fn(&str) -> bool,
) -> Vec<Secret> {
    let mut secrets = Vec::new();
    for value in values {
        let Some(held) = value.value.as_deref() else {
            continue;
        };
        if let Some(program) = value.name.strip_prefix("sign-in/") {
            let Ok(sign_in) = SharedSignIn::decode(held) else {
                continue;
            };
            let each = match sign_in.sign_in {
                Some(SignIn::Token(one) | SignIn::ApiKey(one)) => vec![one.into_bytes()],
                Some(SignIn::Pass(file)) => vec![file],
                Some(SignIn::Variables(keys)) => {
                    keys.values.into_values().map(String::into_bytes).collect()
                }
                None => Vec::new(),
            };
            secrets.extend(each.into_iter().map(|value| Secret {
                name: format!("the sign-in for {program}"),
                value,
            }));
        }
        if let Some(path) = value.name.strip_prefix(&file_name(repository, ""))
            && !is_absent(path)
            && let Ok(file) = SharedFile::decode(held)
        {
            secrets.extend(in_file(path, &file.contents, &is_public));
        }
    }
    secrets.retain(|secret| secret.value.len() >= SHORTEST);
    secrets
}

/// The secrets in the file at `path`, as [`secrets`] finds them.
pub fn in_file(path: &str, contents: &[u8], is_public: impl Fn(&str) -> bool) -> Vec<Secret> {
    let mut secrets = Vec::new();
    let text = String::from_utf8_lossy(contents);
    let mut found = |name: String, value: &str| {
        if value.len() >= SHORTEST && !is_public(value) {
            let value = value.as_bytes().to_vec();
            secrets.push(Secret { name, value });
        }
    };
    let (settings, is_all) = settings(&text);
    for it in settings {
        for part in telling(it.name, it.value) {
            found(format!("`{}` of `{path}`", it.name), part);
        }
    }
    if is_all {
        return secrets;
    }
    let whole = contents.trim_ascii();
    for part in made(&text) {
        // The one key of a file that is nothing else is that file.
        if part != text.trim().trim_end_matches('=') {
            found(format!("part of `{path}`"), part);
        }
    }
    // A key may be no text at all. Git is asked of one line at a time.
    let line = std::str::from_utf8(whole).ok();
    let line = line.filter(|text| !text.contains('\n'));
    if !line.is_some_and(&is_public) {
        secrets.push(Secret {
            name: format!("`{path}`"),
            value: whole.to_vec(),
        });
    }
    secrets
}

/// `text` with every secret in it blotted out.
pub fn without(text: &str, secrets: &[Secret]) -> String {
    let mut text = text.to_owned();
    for secret in secrets {
        if let Ok(value) = std::str::from_utf8(&secret.value) {
            text = text.replace(value, &format!("[{}]", secret.name));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "gho_PlantedPlanted0123456789";

    fn secret(name: &str, value: &str) -> Secret {
        Secret {
            name: name.into(),
            value: value.as_bytes().to_vec(),
        }
    }

    fn found_in(path: &str, contents: &[u8]) -> Vec<Secret> {
        let file = SharedFile {
            contents: contents.to_vec(),
            ..SharedFile::default()
        };
        let value = SharedValue {
            name: format!("file/github.com/acme/shop//{path}"),
            stamp: None,
            value: Some(file.encode_to_vec()),
        };
        let is_absent = |path: &str| path == "in-git.json";
        secrets(&[value], "github.com/acme/shop", is_absent, |value| {
            value == "in-the-example-file"
        })
    }

    /// Ordinary settings are in any script, and one that says none of them
    /// would never be proposed.
    #[test]
    fn what_is_secret_in_an_env_file_is_told_from_its_settings() {
        let text = r#"
# STRIPE_OLD=sk_live_000000000000000000000001
NODE_ENV=development
PORT=3000
APP_URL=http://localhost:3000/shop
AWS_REGION=us-east-1
MODEL=claude-sonnet-5-6
PUBLIC_KEY=in-the-example-file
export STRIPE=sk_live_51HabcDEF0123456789 # ours
ADMIN_PASSWORD='correct horse'
DB_PASSWORD="red fox over hill"
GREETING="red fox over there"
DATABASE_URL="postgres://shop:hunter2hunter2@db.example.com/shop?sslmode=require"
SENTRY=https://0123456789abcdef0123456789abcdef@o1.ingest.sentry.io/12
HEROKU=01234567-89ab-cdef-0123-456789abcdef
SIGNING="-----BEGIN KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEF
-----END KEY-----"
"#;
        let found = found_in(".env", text.as_bytes());
        let found: Vec<(String, String)> = found
            .into_iter()
            .map(|secret| (secret.name, String::from_utf8(secret.value).unwrap()))
            .collect();
        let expected = [
            ("STRIPE", "sk_live_51HabcDEF0123456789"),
            ("ADMIN_PASSWORD", "correct horse"),
            ("DB_PASSWORD", "red fox over hill"),
            ("DATABASE_URL", "hunter2hunter2"),
            ("SENTRY", "0123456789abcdef0123456789abcdef"),
            ("HEROKU", "01234567-89ab-cdef-0123-456789abcdef"),
            ("SIGNING", "MIIEvQIBADANBgkqhkiG9w0BAQEF"),
        ]
        .map(|(name, value)| (format!("`{name}` of `.env`"), value.to_owned()));
        assert_eq!(found, expected);
    }

    /// Such a file is secret whole, and by what in it a machine made. A line
    /// that is in any script would have every script refused.
    #[test]
    fn what_is_secret_in_a_file_of_another_form_is_what_a_machine_made() {
        let of = |path: &str, contents: &str| {
            let found = found_in(path, contents.as_bytes()).into_iter();
            found
                .map(|secret| {
                    let value = String::from_utf8(secret.value).unwrap();
                    (secret.name, value)
                })
                .collect::<Vec<_>>()
        };
        let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());

        let key = "0123456789abcdef0123456789abcdef";
        let of_key = [pair("`config/master.key`", key)];
        assert_eq!(of("config/master.key", &format!("{key}\n")), of_key);
        // In base64 it can look like a setting with nothing in it.
        let padded = "c2VjcmV0MTIzNDU2Nzg5MA==";
        assert_eq!(of("a.key", padded), [pair("`a.key`", padded)]);
        assert_eq!(of("a.key", "in-the-example-file"), []);

        let ordinary = "default:\n  adapter: postgresql\n  encoding: unicode\n  pool: 5";
        assert_eq!(
            of("config/database.yml", &format!("{ordinary}\n")),
            [pair("`config/database.yml`", ordinary)]
        );
        assert_eq!(of("in-git.json", ordinary), []);

        let account = r#"{
  "type": "service_account",
  "id": "0a1b2c3d4e5f60718293",
  "private_key": "-----BEGIN KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEF\n-----END KEY-----\n",
  "db": "postgres://shop:hunter2hunter2@db.example.com/shop"
}"#;
        assert_eq!(
            of("account.json", account),
            [
                pair("part of `account.json`", "0a1b2c3d4e5f60718293"),
                pair("part of `account.json`", "MIIEvQIBADANBgkqhkiG9w0BAQEF"),
                pair("part of `account.json`", "hunter2hunter2"),
                pair("`account.json`", account),
            ]
        );

        // What is a setting is read as one all the same.
        let odd = "DB_PASSWORD=red fox over hill\nsource .env.shared";
        assert_eq!(
            of(".env", odd),
            [
                pair("`DB_PASSWORD` of `.env`", "red fox over hill"),
                pair("`.env`", odd),
            ]
        );

        let bytes = [0xff, 0x00, 0x0a, 0x9c, 0x31, 0x07, 0xd2, 0x55, 0x80, 0x42];
        let found = found_in("shop.p12", &bytes);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].value, bytes);
    }

    #[test]
    fn a_scripts_output_is_told_without_the_secrets_in_it() {
        let said = without(
            &format!("401 for {TOKEN}."),
            &[secret("the sign-in for github", TOKEN)],
        );
        assert_eq!(said, "401 for [the sign-in for github].");
    }
}
