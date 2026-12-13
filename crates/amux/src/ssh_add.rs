//! The two hidden commands SSH runs while one device adds another:
//! `amux internal ssh-add` on the machine being added, and
//! `amux internal ssh-ask` on the device adding it.

use std::path::Path;

use anyhow::{Context as _, Result, anyhow, bail};
use wire::{AddStage, SshReady, SshStep};

/// Brings a question of ssh's to the daemon whose session asks it, at
/// `socket`, and gives ssh the reply on stdout. ssh runs it as its
/// `SSH_ASKPASS` program.
pub async fn ask(socket: &Path, question: String) -> Result<()> {
    let mut daemon = agent_dir::local_socket::connect(socket).await?;
    let question = wire::SshQuestion {
        text: question,
        ..Default::default()
    };
    node::write_message(&mut daemon, &question).await?;
    let reply: wire::AddOverSshRequest = node::read_message(&mut daemon).await?;
    match reply.of {
        Some(wire::add_over_ssh_request::Of::Reply(reply)) => println!("{reply}"),
        other => bail!("the daemon replied {other:?}"),
    }
    Ok(())
}

/// Takes this machine into another device's fleet, over the stdin and
/// stdout of the SSH session that device opened: starts amux, says who this
/// is, and does what the device asks for, saying each stage as it is done.
/// What goes wrong in a stage is said there too, where its person is.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
pub async fn add(
    config: &settings::InstallationConfig,
    config_path: Option<&Path>,
    profile: Option<&str>,
    installed: bool,
) -> Result<()> {
    let start = installer::Options {
        config: config_path.map(Path::to_owned),
        home: None,
        // The one SSH found is the one to run, wherever it is installed.
        binary: Some(std::env::current_exe()?),
    };
    installer::ensure(&start, |_| {}).await?;
    let door = crate::connect::front_door(config).await?;
    let selected = crate::connect::select(&door, profile).await?;
    let admin = crate::connect::client_of(&selected).await?.admin();
    let own = admin.get_device_identity().await.map_err(crate::refused)?;
    let unnamed =
        config.host_name.is_none() && admin.list_peers().await.map_err(crate::refused)?.is_empty();
    let signed_in = matches!(
        selected.cloud.and_then(|cloud| cloud.standing),
        Some(wire::cloud_standing::Standing::SignedIn(_))
    );
    let mut session = node::ssh_stdio();
    let ready = SshReady {
        addrs: own.addrs.clone(),
        identity: Some(crate::pairing::identity(own)),
        version: node::release::version().to_owned(),
        installed,
        account: if signed_in {
            selected.email
        } else {
            String::new()
        },
        unnamed,
    };
    node::write_message(&mut session, &ready).await?;

    let adopt: wire::SshAdopt = node::read_message(&mut session).await?;
    let name = Some(adopt.name).filter(|name| unnamed && !name.is_empty());
    let started = set_up(&door, name, adopt.start_at_boot).await;
    if !said(&mut session, AddStage::Start, started).await? || !wanted(&mut session).await {
        return Ok(());
    }
    let trusted = admin
        .trust_ssh_peer(wire::TrustSshPeerRequest {
            peer: adopt.identity,
            addrs: adopt.addrs,
        })
        .await
        .map(|()| String::new())
        .map_err(crate::refused);
    if !said(&mut session, AddStage::Pair, trusted).await? {
        return Ok(());
    }
    if let Some(with) = adopt.sign_in
        && wanted(&mut session).await
    {
        let signed_in = admin
            .redeem_sign_in(with)
            .await
            .map(|_| String::new())
            .map_err(crate::refused);
        said(&mut session, AddStage::SignIn, signed_in).await?;
    }
    Ok(())
}

/// Waits for the near end to want the next stage; false once its person
/// stopped, which ends the session.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
async fn wanted(session: &mut (impl tokio::io::AsyncRead + Unpin)) -> bool {
    node::read_message::<wire::SshNext>(session).await.is_ok()
}

/// Says how `stage` went, and whether to go on.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
async fn said(
    session: &mut (impl tokio::io::AsyncWrite + Unpin),
    stage: AddStage,
    went: Result<String>,
) -> Result<bool> {
    let (run_there, error) = match went {
        Ok(run_there) => (run_there, String::new()),
        Err(error) => (String::new(), format!("{error:#}")),
    };
    let ok = error.is_empty();
    let step = SshStep {
        stage: stage as i32,
        error,
        run_there,
    };
    node::write_message(session, &step).await?;
    Ok(ok)
}

/// Names this machine, and has amux start when it does: the command for its
/// person to run when that takes an administrator.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
async fn set_up(
    door: &client::Installation,
    name: Option<String>,
    start_at_boot: bool,
) -> Result<String> {
    // None where something other than amux's own supervisor starts it.
    let starts = door
        .get_settings()
        .await
        .map_err(crate::refused)?
        .start_at_login;
    let start = start_at_boot && starts.is_some();
    let update = wire::UpdateSettingsRequest {
        host_name: name,
        start_at_login: start.then_some(true).filter(|_| starts == Some(false)),
        ..Default::default()
    };
    if update != wire::UpdateSettingsRequest::default() {
        door.update_settings(update).await.map_err(crate::refused)?;
    }
    if start && cfg!(target_os = "linux") {
        return linger().await;
    }
    Ok(String::new())
}

/// Has Linux start this person's services, amux among them, when the
/// machine starts rather than when they sign in: nobody may ever sign in to
/// a server. Some systems want an administrator for it.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
async fn linger() -> Result<String> {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .map_err(|_| anyhow!("SSH did not say who this is"))?;
    if Path::new("/var/lib/systemd/linger").join(&user).exists() {
        return Ok(String::new());
    }
    let done = tokio::process::Command::new("loginctl")
        .args(["--no-ask-password", "enable-linger", &user])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .context("having amux start with the machine")?;
    Ok(if done.status.success() {
        String::new()
    } else {
        format!("sudo loginctl enable-linger {user}")
    })
}
