//! What of the list a sandbox is given.

use shared_values::{Entry, List};
use sign_ins::GITHUB;
use wire::SharedValue;

use super::devices::{DEVICE, STANDING};
use super::sign_ins::SIGN_IN;
use super::sync::shared_value;

/// Where a repository's `.env` files are kept, each under its path.
pub const ENV: &str = "env/";

/// The name `path`, in the repository at `repository`, is kept under.
pub fn env_name(repository: &str, path: &str) -> String {
    format!("{ENV}{repository}/{path}")
}

/// What of the list a sandbox for the repository at `repository` may have:
/// which devices control it, the sign-ins it works with, and that
/// repository's `.env` files. Each comes with its stamp, and deleted ones as
/// deleted, so one a sandbox already has is taken away.
///
/// Never what opens an account at a provider: an agent reads all its sandbox
/// holds, and could make machines on its person's bill. A sandbox that only
/// checks a repository's set-up (`for_check`) runs no agent, so it gets
/// GitHub's sign-in and no other.
pub fn sandbox_values(list: &List, repository: &str, for_check: bool) -> Vec<SharedValue> {
    let env = env_name(repository, "");
    let given = |name: &str| match name.strip_prefix(SIGN_IN) {
        Some(program) => !for_check || program == GITHUB,
        None => [DEVICE, STANDING, &env]
            .iter()
            .any(|of| name.starts_with(of)),
    };
    list.entries()
        .filter(|(name, _)| given(name))
        .map(|(name, entry): (&str, &Entry)| shared_value(name.to_owned(), entry.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sandbox_gets_its_own_repositorys_files_and_no_provider_key() {
        let mut list = List::default();
        for (name, value) in [
            ("device/a", Some("mac")),
            ("standing/b", Some("removed")),
            ("sandbox-provider/x", Some("KEY")),
            ("sign-in/claude", Some("token")),
            ("sign-in/codex", None),
            ("sign-in/github", Some("token")),
            ("env/github.com/acme/shop/.env", Some("A=1")),
            ("env/github.com/acme/shop-two/.env", Some("B=1")),
            ("repository/github.com/acme/shop", Some("size")),
            ("sandbox/s", Some("relay token")),
        ] {
            let value = value.map(|value| value.as_bytes().to_vec());
            // Deleted before it was ever set is no change, so set it first.
            for value in [Some(b"first".to_vec()), value] {
                let entry = list.change(name, value, 1, [1; 16]).unwrap();
                list.take(name.to_owned(), entry.unwrap());
            }
        }
        let given = |for_check| {
            sandbox_values(&list, "github.com/acme/shop", for_check)
                .into_iter()
                .map(|value| (value.name, value.value.is_some()))
                .collect::<Vec<_>>()
        };
        let pairs = |all: &[(&str, bool)]| {
            all.iter()
                .map(|(name, held)| ((*name).to_owned(), *held))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            given(false),
            pairs(&[
                ("device/a", true),
                ("env/github.com/acme/shop/.env", true),
                ("sign-in/claude", true),
                ("sign-in/codex", false),
                ("sign-in/github", true),
                ("standing/b", true),
            ])
        );
        assert_eq!(
            given(true),
            pairs(&[
                ("device/a", true),
                ("env/github.com/acme/shop/.env", true),
                ("sign-in/github", true),
                ("standing/b", true),
            ])
        );
    }
}
