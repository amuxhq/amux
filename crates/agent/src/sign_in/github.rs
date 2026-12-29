//! GitHub's sign-in, from `gh`: this computer's, or a token for sandboxes,
//! which is the one this computer has or one got with a code, kept in a
//! folder of its own and then forgotten.

use std::path::Path;
use std::process::Stdio;

use sign_ins::screen::github_page;
use tokio::io::{AsyncReadExt as _, BufReader};
use tokio::process::Command;
use wire::shared_sign_in::SignIn;
use wire::{ProgramSignInPage, SharedSignIn};

use super::{From, Person, SignedIn, folder, lasting, not_started};

pub(super) async fn sign_in(command: &Path, from: From, person: &mut Person) -> SignedIn {
    if from == From::Here {
        log_in(gh(command, None), &[], person).await?;
        return Ok(None);
    }
    if from != From::New {
        match held(command, None).await? {
            Some(sign_in) => return Ok(Some(sign_in)),
            None if from == From::Held => return Err("gh is signed out here.".to_owned()),
            None => {}
        }
    }
    let config = folder("gh")?;
    // Sandboxes have it together, and one that expired could be renewed by
    // only the first of them.
    std::fs::write(
        config.path().join("config.yml"),
        "expiring_credentials: disabled\n",
    )
    .map_err(|error| format!("a folder for gh: {error}"))?;
    let config = Some(config.path());
    // The folder is gone in a moment; a keychain entry would stay.
    log_in(gh(command, config), &["--insecure-storage"], person).await?;
    match held(command, config).await? {
        Some(sign_in) => Ok(Some(sign_in)),
        None => Err("gh signed in and gave no token.".to_owned()),
    }
}

/// What `gh` is signed in with, and as whom.
async fn held(command: &Path, config: Option<&Path>) -> Result<Option<SharedSignIn>, String> {
    let token = says(command, config, &["auth", "token", "--hostname"]).await?;
    let Some(token) = token else { return Ok(None) };
    let account = says(command, config, &["config", "get", "user", "--host"]).await?;
    Ok(Some(SharedSignIn {
        account,
        ..lasting(SignIn::Token(token))
    }))
}

/// `gh`, with a folder of its own rather than this machine's, where the
/// token in the environment is a sandbox's share of an earlier sign-in.
fn gh(command: &Path, config: Option<&Path>) -> Command {
    let mut gh = Command::new(command);
    if let Some(config) = config {
        gh.env("GH_CONFIG_DIR", config)
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN");
    }
    gh.stdin(Stdio::null()).kill_on_drop(true);
    gh
}

/// What `gh` answers of github.com, which `args` end in; none where it has
/// nothing to say.
async fn says(
    command: &Path,
    config: Option<&Path>,
    args: &[&str],
) -> Result<Option<String>, String> {
    let asked = gh(command, config)
        .args(args)
        .arg("github.com")
        .output()
        .await
        .map_err(|error| not_started("GitHub's gh", &error))?;
    let said = String::from_utf8_lossy(&asked.stdout).trim().to_owned();
    Ok((asked.status.success() && !said.is_empty()).then_some(said))
}

async fn log_in(mut gh: Command, also: &[&str], person: &mut Person) -> Result<(), String> {
    let mut login = gh
        .args(["auth", "login", "--hostname", "github.com"])
        .args(["--git-protocol", "https", "--web"])
        .args(also)
        // Without it GitHub refuses a push that touches a workflow.
        .args(["--scopes", "workflow"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| not_started("GitHub's gh", &error))?;
    let mut stderr = BufReader::new(login.stderr.take().expect("stderr is piped"));
    let (mut printed, mut shown) = (Vec::new(), false);
    loop {
        tokio::select! {
            read = stderr.read_buf(&mut printed) => {
                if read.map_err(|error| format!("reading gh: {error}"))? == 0 {
                    break;
                }
                let page = github_page(&String::from_utf8_lossy(&printed));
                if let (Some((url, code)), false) = (page, shown) {
                    shown = true;
                    let page = ProgramSignInPage { url, code, ..Default::default() };
                    person.show(page).await?;
                }
            }
            why = person.gone() => return Err(why),
        }
    }
    let ended = login.wait().await;
    if ended.is_ok_and(|status| status.success()) {
        return Ok(());
    }
    let printed = String::from_utf8_lossy(&printed);
    let words = printed.lines().rfind(|line| !line.trim().is_empty());
    Err(words.unwrap_or("gh did not sign in.").trim().to_owned())
}
