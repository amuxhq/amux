//! Grok's sign-in, from `grok login`: this computer's, or one made for
//! sandboxes in a folder of its own. Its page asks for a code.

use std::path::Path;

use portable_pty::CommandBuilder;

use super::terminal::{self, Runs};
use super::{From, Person, SignedIn, folder, written};

pub(super) async fn sign_in(command: &Path, from: From, person: &mut Person) -> SignedIn {
    let mut login = CommandBuilder::new(command);
    login.args(["login", "--device-auth"]);
    let home = match from {
        From::Held => return Err("Grok's is made by a person.".to_owned()),
        From::Here => None,
        From::New | From::Either => {
            let home = folder("Grok")?;
            login.env("GROK_HOME", home.path());
            Some(home)
        }
    };
    let runs = Runs {
        name: "Grok",
        command: login,
        wants_answer: false,
        gives_code: true,
        opens: false,
    };
    terminal::run(runs, person, |_| None::<()>).await?;
    match home {
        Some(home) => written("Grok", [home.path().join("auth.json")]),
        None => Ok(None),
    }
}
