//! Claude's sign-in: this computer's from `claude auth login`, and for
//! sandboxes a token that lasts a year, from `claude setup-token`. Neither
//! that nor the token touches the computer's own sign-in. Both open the
//! browser themselves where the person is at it; the page is shown as well,
//! for where they are not, and ends in a code to paste.

use std::path::Path;

use portable_pty::CommandBuilder;
use wire::SharedSignIn;
use wire::shared_sign_in::SignIn;

use super::terminal::{self, Runs};
use super::{From, Person, SignedIn, lasting, now_ms};

/// How long the token lasts, as the program says when it makes one.
const YEAR_MS: i64 = 365 * 24 * 60 * 60 * 1000;

pub(super) async fn sign_in(
    command: &Path,
    from: From,
    in_front: bool,
    person: &mut Person,
) -> SignedIn {
    let args: &[&str] = match from {
        From::Held => return Err("Claude's token is made by a person.".to_owned()),
        From::Here => &["auth", "login"],
        From::New | From::Either => &["setup-token"],
    };
    let mut command = CommandBuilder::new(command);
    command.args(args);
    for name in crate::claude::launch::CHILD_SESSION_ENV_SCRUB {
        command.env_remove(name);
    }
    let runs = Runs {
        name: "Claude",
        command,
        wants_answer: true,
        gives_code: false,
        opens: in_front,
    };
    let here = from == From::Here;
    let token = terminal::run(runs, person, |screen| {
        let token = screen.token().filter(|_| !here)?;
        Some(token.to_owned())
    });
    match token.await? {
        Some(token) => Ok(Some(SharedSignIn {
            ends_at_ms: Some(now_ms() + YEAR_MS),
            ..lasting(SignIn::Token(token))
        })),
        None if here => Ok(None),
        None => Err("Claude ended without a token.".to_owned()),
    }
}
