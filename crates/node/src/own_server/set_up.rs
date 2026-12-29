//! Turning sandboxes on for this server because its person asked, from here
//! or from another device of theirs.
//!
//! Root does it, by this same program: `amux setup sandboxes`, through `sudo`
//! where this account isn't root. A password goes to `sudo` on its standard
//! input and nowhere else, and `sudo` is told to remember nothing of it. The
//! root side says once `sudo` let it run, goes on by itself, and writes down
//! how far it is for this daemon to follow ([`super`]).

use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt as _;
use tokio::process::Command;
use vm_core::{Amounts, Root, Stage};
use wire::{ErrorCode, SetUpSandboxServerRequest, SetUpServerOutcome as Outcome};

use super::{Places, at_work, state};
use crate::HostId;
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::shared::devices::Sharing;

/// The root side says this first, so that what goes wrong before it is
/// `sudo`'s doing and what goes wrong after it isn't.
pub const GRANTED: &str = "granted";
/// Long enough for a `sudo` that looks an account up over a slow network.
const PATIENCE: Duration = Duration::from_secs(60);

/// What `sudo` came to.
#[derive(Debug, PartialEq, Eq)]
enum Came {
    Started,
    WrongPassword,
    NotAllowed,
    /// Root's side wouldn't, and why.
    Refused(String),
}

/// Reads what `sudo` and the root side said. There are two programs called
/// `sudo`, and each says a wrong password in words of its own.
fn came(succeeded: bool, said: &str, complained: &str) -> Came {
    const WRONG: [&str; 5] = [
        "try again",
        "incorrect password",
        "incorrect authentication",
        "authentication failed",
        "no password was provided",
    ];
    if let Some(rest) = said.trim_start().strip_prefix(GRANTED) {
        return match succeeded {
            true => Came::Started,
            false => Came::Refused(rest.trim().to_owned()),
        };
    }
    let complained = complained.to_lowercase();
    match WRONG.iter().any(|words| complained.contains(words)) {
        true => Came::WrongPassword,
        false => Came::NotAllowed,
    }
}

async fn run(
    places: &Places,
    amux: &std::path::Path,
    root: bool,
    amounts: Amounts,
    password: Option<String>,
) -> std::io::Result<Came> {
    let mut command = match root {
        true => Command::new(amux),
        false => {
            let mut sudo = Command::new(&places.sudo);
            // Given a command, `-k` neither uses nor leaves anything in what
            // `sudo` remembers of passwords.
            sudo.arg("-k");
            match password {
                Some(_) => sudo.arg("-S"),
                None => sudo.arg("-n"),
            };
            sudo.arg("--").arg(amux);
            sudo
        }
    };
    command
        .args(["setup", "sandboxes", "--begin"])
        .args(["--memory", &amounts.memory_gb.to_string()])
        .args(["--disk", &amounts.disk_gb.to_string()])
        .args(["--channel", &places.channel])
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut running = command.spawn()?;
    if let Some(mut input) = running.stdin.take()
        && let Some(password) = password
    {
        // One that has gone already says why it did.
        let _ = input.write_all(format!("{password}\n").as_bytes()).await;
    }
    let ended = running.wait_with_output().await?;
    let (said, complained) = (
        String::from_utf8_lossy(&ended.stdout),
        String::from_utf8_lossy(&ended.stderr),
    );
    Ok(came(ended.status.success(), &said, &complained))
}

impl ProfileRuntime {
    /// Has root begin setting sandboxes up here, and answers what came of
    /// asking. What is begun goes on whoever stops waiting. `from` is the
    /// paired device whose person asks.
    pub(crate) async fn set_up_server(
        &self,
        from: Option<HostId>,
        request: SetUpSandboxServerRequest,
    ) -> Result<Outcome, wire::Error> {
        let runtime = self.me();
        let asked = tokio::spawn(async move {
            match runtime.upgrade() {
                Some(me) => me.begin_set_up(from, request).await,
                None => Err(wire_error(ErrorCode::Unavailable, "amux is stopping")),
            }
        });
        asked
            .await
            .unwrap_or_else(|_| Err(wire_error(ErrorCode::Internal, "setting up stopped")))
    }

    async fn begin_set_up(
        &self,
        from: Option<HostId>,
        request: SetUpSandboxServerRequest,
    ) -> Result<Outcome, wire::Error> {
        let not = |why: &str| wire_error(ErrorCode::FailedPrecondition, why);
        let launch = self.launch();
        let places = launch.own_server.filter(|_| self.sandboxed().is_none());
        let places = places.ok_or_else(|| not("This device can’t hold sandboxes."))?;
        let _one = self.own_server.setting_up.lock().await;
        let may = self.own_server.may.lock().unwrap().clone();
        let (account, root) = may.ok_or_else(|| not("amux is still starting there."))?;
        let before = state(&places.root).map_err(|error| not(&error.to_string()))?;
        if let Some(state) = before
            && !matches!(state.stage, Stage::Failed(_))
        {
            return match state.owner == account.uid {
                // Another device was quicker.
                true => Ok(Outcome::Started),
                false => Err(not(&format!(
                    "It runs sandboxes for {} already, and can’t for two accounts.",
                    state.account
                ))),
            };
        }
        let amounts = Amounts {
            memory_gb: request.memory_gb,
            disk_gb: request.disk_gb,
        };
        if at_work(&places.root) {
            return Err(not(
                "Sandboxes are being turned off there. Try again in a minute.",
            ));
        }
        let server = places.look();
        if let Some(why) = server.obstacle() {
            return Err(not(&format!("{why}.")));
        }
        if let Some(why) = amounts.refused(&server, 0) {
            return Err(wire_error(ErrorCode::InvalidArgument, &why));
        }
        if let Some(turn_on) = places.turn_on {
            let turned_on = tokio::task::spawn_blocking(move || turn_on(amounts));
            let turned_on = turned_on.await.map_err(std::io::Error::other);
            turned_on
                .and_then(|done| done)
                .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))?;
            self.own_server.ring.notify_one();
            return Ok(Outcome::Started);
        }
        let password = request.password.filter(|_| root != Root::Free);
        if root == Root::Password && password.is_none() {
            return Err(not("`sudo` there asks for a password."));
        }
        // A second line would answer whatever is asked next.
        if password.as_ref().is_some_and(|typed| typed.contains('\n')) {
            return Ok(Outcome::WrongPassword);
        }
        let run = run(
            &places,
            &launch.install_path,
            account.uid == 0,
            amounts,
            password,
        );
        let came = match tokio::time::timeout(PATIENCE, run).await {
            Ok(Ok(came)) => came,
            Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => Came::NotAllowed,
            Ok(Err(error)) => return Err(wire_error(ErrorCode::Internal, error.to_string())),
            Err(_) => return Err(not("`sudo` there didn’t answer.")),
        };
        tracing::info!(?came, "asked root to set sandboxes up");
        let outcome = match came {
            Came::Started => {
                // Who has root here is whose server it is. It may be signed in
                // to an account, and then nobody else would say so here.
                if let Some(from) = from
                    && self.sharing_with(from) == Sharing::Ask
                    && let Err(error) = self.say_yours(from, true)
                {
                    tracing::warn!(%error, %from, "whose device it is was not kept");
                }
                Outcome::Started
            }
            Came::WrongPassword => Outcome::WrongPassword,
            Came::NotAllowed => {
                // So that every device offers the way that is left.
                *self.own_server.may.lock().unwrap() = Some((account, Root::Somebody));
                Outcome::NotAllowed
            }
            Came::Refused(why) => {
                self.own_server.ring.notify_one();
                return Err(not(&why));
            }
        };
        self.own_server.ring.notify_one();
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As `sudo` 1.9 and `sudo-rs` print them where nothing is translated.
    #[test]
    fn what_sudo_says_is_told_apart() {
        let wrong = [
            "Sorry, try again.\nsudo: no password was provided\nsudo: a password is required",
            "sudo: 1 incorrect password attempt",
            "sudo-rs: Authentication failed, try again.\nsudo-rs: Maximum 3 incorrect \
             authentication attempts reached",
        ];
        for words in wrong {
            assert_eq!(came(false, "", words), Came::WrongPassword, "{words}");
        }
        let not_allowed = [
            "ada is not in the sudoers file.\nThis incident has been reported to the administrator.",
            "Sorry, user ada is not allowed to execute '/home/ada/.amux/amux' as root on atlas.",
            "sudo-rs: I'm sorry ada. I'm afraid I can't do that",
            "sudo: sorry, you must have a tty to run sudo",
            "sudo: a password is required",
            "",
        ];
        for words in not_allowed {
            assert_eq!(came(false, "", words), Came::NotAllowed, "{words}");
        }
        // What the root side prints is its own, whatever `sudo` warned of.
        let warned = "sudo: unable to resolve host atlas: incorrect password file";
        assert_eq!(came(true, "granted\n", warned), Came::Started);
        assert_eq!(
            came(
                false,
                "granted\nThis server has 30 GB of disk free.\n",
                warned
            ),
            Came::Refused("This server has 30 GB of disk free.".to_owned())
        );
    }
}
