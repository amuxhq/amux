//! Antigravity's sign-in, from `agy login`: this computer's, or one made for
//! sandboxes in a home of its own. Its page ends in a code to paste.

use std::path::Path;

use portable_pty::CommandBuilder;
use sign_ins::inside::ANTIGRAVITY_AUTH;

use super::terminal::{self, Runs};
use super::{From, Person, SignedIn, folder, written};

pub(super) async fn sign_in(command: &Path, from: From, person: &mut Person) -> SignedIn {
    let mut login = CommandBuilder::new(command);
    login.args(["login", "--no-browser"]);
    let home = match from {
        From::Held => return Err("Antigravity's is made by a person.".to_owned()),
        From::Here => None,
        From::New | From::Either => {
            let home = folder("Antigravity")?;
            login.env("HOME", home.path());
            login.env("USERPROFILE", home.path());
            // The keychain is this computer's, whatever the home.
            login.env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "true");
            Some(home)
        }
    };
    let runs = Runs {
        name: "Antigravity",
        command: login,
        wants_answer: true,
        gives_code: false,
        opens: false,
    };
    terminal::run(runs, person, |_| None::<()>).await?;
    match home {
        Some(home) => written(
            "Antigravity",
            ANTIGRAVITY_AUTH.map(|at| home.path().join(at)),
        ),
        None => Ok(None),
    }
}
