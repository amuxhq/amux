//! Pairing, hosts and sign-in: the selected profile's calls on its own
//! socket, a sign-in on the front door, and the two hidden commands SSH
//! runs on the far host of an SSH pairing (`amux internal ssh-pair`) and of
//! every SSH link after it (`amux internal ssh-link`).

use std::io::{IsTerminal as _, Write as _};
use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use client::{Admin, Installation, RpcError};
use futures_util::StreamExt as _;
use ui_view::{DeviceLine, DevicePlace};
use uuid::Uuid;
use wire::pairing_error::Reason as PairingReason;
use wire::pairing_status::Window;
use wire::{
    BeginPairRequest, HostEntry, PairingIdentity, PairingWindow, PendingPair, RouteKind,
    StartPairingRequest, TrustSshPeerRequest, begin_pair_request, start_pairing_request,
};

/// Where Pro is bought, for a host only the relay reaches.
fn upgrade_url() -> String {
    format!("{}/account", settings::DEFAULT_CLOUD_URL)
}

/// What `amux pair <target>` names.
#[derive(Debug, PartialEq)]
pub enum Target {
    /// A host nobody paired that this machine knows of, by name or id:
    /// found nearby, or announced by the relay or a paired host.
    Found(String),
    /// A host's direct address.
    Addr(SocketAddr),
    /// An ssh destination: pairing runs `amux internal ssh-pair` there.
    Ssh(String),
}

impl Target {
    pub fn parse(target: &str) -> Result<Target> {
        let target = target.trim();
        if target.is_empty() {
            bail!("name the device to pair with");
        }
        Ok(if let Ok(addr) = target.parse() {
            Target::Addr(addr)
        } else if target.contains('@') {
            Target::Ssh(target.to_owned())
        } else {
            Target::Found(target.to_owned())
        })
    }
}

/// Opens pairing mode on this host and waits until another host pairs, it
/// expires, or the command is ended (Ctrl+C, its terminal closing, a kill),
/// which closes it.
pub async fn wait(admin: Admin, qr: bool, link: bool) -> Result<()> {
    let method = if qr {
        start_pairing_request::Method::Qr(wire::Empty {})
    } else {
        start_pairing_request::Method::Pin(wire::Empty {})
    };
    // Listening before pairing mode opens: a signal between the invitation
    // and the wait would otherwise end the command with pairing left open.
    // One that arrives while it opens is kept and closes it at once.
    let ended = ended()?;
    tokio::pin!(ended);
    let started = admin
        .start_pairing(StartPairingRequest {
            method: Some(method),
            ttl_seconds: None,
        })
        .await
        .map_err(already_open)?;
    match invitation(&started, link) {
        Ok(lines) => lines.iter().for_each(|line| println!("{line}")),
        Err(error) => {
            cancel(admin).await?;
            return Err(error);
        }
    }
    println!(
        "Pairing mode is open for {}; Ctrl+C closes it.",
        duration(started.ttl_seconds)
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(started.ttl_seconds);
    let mut statuses = admin.subscribe_pairing().await.map_err(crate::refused)?;
    let mut joining = false;
    loop {
        tokio::select! {
            () = &mut ended => {
                let closed = cancel(admin).await;
                // The clean end is done: Windows may end the process now.
                os::signal::finished();
                return closed;
            }
            () = tokio::time::sleep_until(deadline) => {
                println!("Pairing mode ended.");
                return Ok(());
            }
            status = statuses.next() => {
                let Some(status) = status.transpose().map_err(crate::refused)? else {
                    bail!("the daemon stopped while pairing mode was open");
                };
                if status.window() == Window::LockedOut {
                    bail!(
                        "Pairing mode closed after too many wrong PINs; \
                         run `amux pair` again for a new one."
                    );
                }
                if status.joining && !joining {
                    println!("A device proved the code and is confirming…");
                }
                joining = status.joining;
                if status.window() != Window::Open {
                    match &status.paired {
                        Some(peer) => println!("Paired with {}.", peer.name),
                        None => println!("Pairing mode ended."),
                    }
                    return Ok(());
                }
            }
        }
    }
}

/// Holds a PIN the person chose open for `ttl` and returns at once: the
/// daemon keeps the window, which every device that presents the PIN pairs
/// through, until it expires, `amux pair --cancel` closes it, or the daemon
/// restarts. For an unattended demo, such as an app reviewer pairing a
/// phone with a machine nobody watches.
pub async fn demo(admin: Admin, pin: String, ttl: Duration) -> Result<()> {
    let started = admin
        .start_pairing(StartPairingRequest {
            method: Some(start_pairing_request::Method::DemoPin(pin)),
            ttl_seconds: Some(ttl.as_secs()),
        })
        .await
        .map_err(already_open)?;
    // The PIN alone: the next steps are for a window someone watches.
    if let Some(pin) = invitation(&started, false)?.first() {
        println!("{pin}");
    }
    println!(
        "Demo pairing is open for {}: this PIN pairs any device that presents it, again and \
         again, until it expires, `amux pair --cancel` closes it, or amux restarts.",
        duration(started.ttl_seconds)
    );
    Ok(())
}

/// The daemon's refusal to open pairing mode while it is open already.
const PAIR_MODE_ALREADY_ACTIVE: &str = "PAIR_MODE_ALREADY_ACTIVE";

/// The refusal does not say which kind of window is open. A PIN or QR
/// window lives as long as the `amux pair` that opened it, but a demo
/// window outlives its command, so the words cover both.
fn already_open(error: RpcError) -> anyhow::Error {
    if matches!(&error, RpcError::Refused(refusal) if refusal.message == PAIR_MODE_ALREADY_ACTIVE) {
        anyhow!(
            "Pairing is already open on this device; finish it or press Ctrl+C where it runs. \
             A demo window has no command running: `amux pair --cancel` closes it."
        )
    } else {
        crate::refused(error)
    }
}

/// Reads a duration as a person writes one: `30d`, `12h`, `45m`, `90s`, or
/// a bare number of seconds.
pub fn parse_duration(input: &str) -> Result<Duration, String> {
    let input = input.trim();
    let (digits, unit) = match input.find(|c: char| !c.is_ascii_digit()) {
        Some(index) => input.split_at(index),
        None => (input, "s"),
    };
    let value: u64 = digits
        .parse()
        .map_err(|_| format!("{input:?} is not a duration; write it like 30d, 12h or 45m"))?;
    let unit = match unit.trim() {
        "s" => 1,
        "m" => 60,
        "h" => 3_600,
        "d" => 86_400,
        other => return Err(format!("{other:?} is not a unit; use s, m, h or d")),
    };
    let seconds = value
        .checked_mul(unit)
        .ok_or_else(|| format!("{input:?} is too long"))?;
    if seconds == 0 {
        return Err("a duration must be longer than nothing".to_owned());
    }
    Ok(Duration::from_secs(seconds))
}

/// Resolves when the command is asked to end: Ctrl+C, its terminal closing
/// (SIGHUP) or a kill (SIGTERM); on Windows Ctrl+C, its console closing,
/// a logoff or a shutdown. Any of them must close pairing mode, or it
/// stays open until it expires and refuses the next `amux pair`. Listens
/// from the call, so a stop before the first wait is kept for it.
fn ended() -> Result<impl std::future::Future<Output = ()>> {
    os::signal::listen().context("listening for the command to end")?;
    Ok(async {
        // One that can't be listened for was refused above.
        let _ = os::signal::terminated().await;
    })
}

/// What pairing mode shows the other host's person: the PIN and where this
/// host listens, or a QR code the phone scans.
fn invitation(started: &PairingWindow, link: bool) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    match (&started.pin, started.qr_link.as_str()) {
        (Some(pin), "") => {
            // What to do next on each kind of device, so the PIN is never
            // left to the docs to explain.
            let name = started
                .identity
                .as_ref()
                .map(|identity| identity.name.as_str())
                .unwrap_or_default();
            lines.push(format!("Pairing PIN: {}", spaced(pin)));
            // Pairing gives the other device this machine's agents, so the
            // person is told what the PIN grants where they read it.
            lines.push(
                "Whoever enters this PIN can run agents on this machine as you. Enter it only \
                 on your own devices."
                    .to_owned(),
            );
            lines.push(String::new());
            lines.push(format!(
                "On the phone: choose {} and enter the PIN, or run `amux pair --qr` here to scan \
                 instead.",
                if name.is_empty() { "this device" } else { name }
            ));
            // The window's addresses are sorted, so loopback comes first on
            // most networks; another computer can only use one it can reach.
            let reachable = started
                .addrs
                .iter()
                .find(|addr| {
                    !addr
                        .parse::<std::net::SocketAddr>()
                        .is_ok_and(|addr| addr.ip().is_loopback())
                })
                .or(started.addrs.first());
            let command = match (name, reachable) {
                ("", Some(addr)) => format!("`amux pair {addr}`"),
                ("", None) => "`amux pair <this device>`".to_owned(),
                (name, Some(addr)) => format!(
                    "`{}` (or `amux pair {addr}` if it is not found nearby)",
                    pair_command(name)
                ),
                (name, None) => format!("`{}`", pair_command(name)),
            };
            lines.push(format!(
                "On another device: run {command} and enter the PIN."
            ));
        }
        (None, payload) if !payload.is_empty() => {
            lines.push(terminal_qr(payload)?);
            lines.push("Scan it with the phone's camera.".to_owned());
            lines.push(
                "Whoever scans this code can run agents on this machine as you. Scan it only \
                 with your own devices."
                    .to_owned(),
            );
            if link {
                lines.push(format!("Pairing link: {payload}"));
            }
        }
        (Some(_), _) => bail!("the daemon opened a window `amux pair` did not ask for"),
        (None, _) => bail!("the daemon opened pairing mode without a secret"),
    }
    Ok(lines)
}

/// A PIN as people read it aloud: two groups of three.
fn spaced(pin: &str) -> String {
    if pin.len() == 6 && pin.is_ascii() {
        format!("{} {}", &pin[..3], &pin[3..])
    } else {
        pin.to_owned()
    }
}

fn duration(seconds: u64) -> String {
    let (count, unit) = match seconds {
        s if s >= 86_400 && s % 86_400 == 0 => (s / 86_400, "day"),
        s if s >= 3_600 && s % 3_600 == 0 => (s / 3_600, "hour"),
        s if s >= 120 && s % 60 == 0 => (s / 60, "minute"),
        s => (s, "second"),
    };
    match count {
        1 => format!("1 {unit}"),
        count => format!("{count} {unit}s"),
    }
}

/// `payload` as a QR code of block characters, two modules to a line, in
/// the terminal's text colour on its ground, with the standard margin.
fn terminal_qr(payload: &str) -> Result<String> {
    let code = qrcode::QrCode::new(payload.as_bytes()).context("encoding the QR code")?;
    Ok(code
        .render::<qrcode::render::unicode::Dense1x2>()
        .quiet_zone(true)
        .build())
}

/// Closes this host's pairing mode.
pub async fn cancel(admin: Admin) -> Result<()> {
    admin.cancel_pairing().await.map_err(crate::refused)?;
    // The terminal may be gone (SIGHUP): saying so must not fail the close.
    let _ = writeln!(std::io::stdout(), "Pairing mode closed.");
    Ok(())
}

/// Pairs with a host this machine knows of or at an address with the PIN
/// its person reads out, or with a host over SSH. A host only the relay
/// reaches is refused before the PIN on the free plan, since no PIN gets a
/// pairing through.
pub async fn pair(admin: Admin, client: &client::Client, target: Target) -> Result<()> {
    let (host_id, addrs) = match target {
        Target::Ssh(target) => return pair_over_ssh(admin, target).await,
        Target::Addr(addr) => (Vec::new(), vec![addr.to_string()]),
        Target::Found(name) => {
            let (hosts, _) = crate::verbs::inventory(client).await?;
            let host = candidate(&hosts, &name)?;
            if host
                .candidate()
                .is_some_and(|candidate| candidate.needs_pro)
            {
                bail!("{}", needs_pro(host.name()));
            }
            (
                host.host_id().to_vec(),
                host.candidate()
                    .map(|candidate| candidate.addrs.clone())
                    .unwrap_or_default(),
            )
        }
    };
    let pin = ask("Pairing PIN shown on the other device: ")?;
    let secret =
        begin_pair_request::Secret::Pin(pin.chars().filter(char::is_ascii_digit).collect());
    confirm(
        admin,
        BeginPairRequest {
            host_id,
            secret: Some(secret),
            addrs,
        },
    )
    .await
}

fn candidate<'a>(hosts: &'a [HostEntry], name: &str) -> Result<&'a HostEntry> {
    let found = hosts
        .iter()
        .filter(|host| host.candidate().is_some())
        .filter(|host| {
            host.name() == name
                || Uuid::from_slice(host.host_id()).is_ok_and(|id| id.to_string() == name)
        })
        .collect::<Vec<_>>();
    match found.as_slice() {
        [host] => Ok(host),
        [] => Err(anyhow!(
            "this device knows of no unpaired device named {name}; `amux devices` lists the \
             ones found nearby or announced to it"
        )),
        _ => Err(anyhow!(
            "more than one unpaired device is named {name}; pair by the id `amux devices` shows"
        )),
    }
}

async fn confirm(admin: Admin, pairing: BeginPairRequest) -> Result<()> {
    let pending = admin.begin_pair(pairing).await.map_err(refused)?;
    let peer = admin
        .confirm_pair(pending.token.clone())
        .await
        .map_err(refused)?;
    println!("{}", paired(&peer, &pending));
    Ok(())
}

/// A pairing's refusal in words. A wrong secret and a closed pairing
/// window read the same on the wire, so a guesser learns nothing, and so
/// the words name both.
fn refused(error: RpcError) -> anyhow::Error {
    match pairing_reason(&error) {
        Some(PairingReason::Locked) => {
            return anyhow!(
                "the other device closed its pairing window after too many wrong PINs; \
                 run `amux pair` there again for a new PIN"
            );
        }
        Some(PairingReason::InvalidPin) => {
            return anyhow!(
                "the PIN did not match, or the other device's pairing window has closed; \
                 check the PIN it shows and try again"
            );
        }
        _ => {}
    }
    if error.reason() == Some(wire::ErrorReason::PaymentRequired) {
        return anyhow!("{}", needs_pro("the other device"));
    }
    crate::refused(error)
}

/// The typed reason a pairing refusal carries in its details, which is
/// what tells refusals apart: never their words.
fn pairing_reason(error: &RpcError) -> Option<PairingReason> {
    match error {
        RpcError::Refused(error) => error
            .detail::<wire::PairingError>()
            .map(|error| error.reason()),
        RpcError::Transport(_) => None,
    }
}

/// Why a host only the relay reaches cannot be paired on the free plan,
/// and what pairs it.
fn needs_pro(name: &str) -> String {
    format!(
        "{name} can be reached only through amux's relay, and relayed connections need Pro: \
         {}. On the same network, or through a device both are paired with, pairing works on \
         any plan.",
        upgrade_url()
    )
}

fn paired(peer: &wire::Peer, pending: &PendingPair) -> String {
    let route = match pending.via() {
        RouteKind::Relay => "through amux's relay",
        RouteKind::Ssh => "over SSH",
        _ => "directly",
    };
    format!(
        "Paired with {} ({}) {route}.",
        peer.name,
        host(&peer.host_id)
    )
}

fn host(id: &[u8]) -> String {
    Uuid::from_slice(id).map_or_else(|_| "unknown id".to_owned(), |id| id.to_string())
}

fn ask(prompt: &str) -> Result<String> {
    print!("{prompt}");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .context("reading the answer")?;
    Ok(answer.trim().to_owned())
}

/// This profile's identity as its daemon holds it, for the far end of an
/// SSH pairing.
async fn own_identity(admin: &Admin) -> Result<PairingIdentity> {
    let own = admin.get_device_identity().await.map_err(crate::refused)?;
    Ok(PairingIdentity {
        host_id: own.host_id,
        pubkey: own.pubkey,
        name: own.name,
        expires_at_ms: 0,
    })
}

/// Trusts `peer`, whose identity SSH carried; `target` is where this host
/// reaches it, when this host ran the SSH.
async fn trust_ssh_peer(
    admin: &Admin,
    peer: PairingIdentity,
    target: Option<String>,
) -> Result<()> {
    admin
        .trust_ssh_peer(TrustSshPeerRequest {
            peer: Some(peer),
            ssh_target: target.map(|target| wire::SshTarget { target }),
        })
        .await
        .map_err(crate::refused)?;
    Ok(())
}

async fn pair_over_ssh(admin: Admin, target: String) -> Result<()> {
    let own = own_identity(&admin).await?;
    let peer = node::exchange_over_ssh(&target, &own).await?;
    trust_ssh_peer(&admin, peer.clone(), Some(target)).await?;
    println!(
        "Paired with {} ({}) over SSH.",
        peer.name,
        host(&peer.host_id)
    );
    Ok(())
}

/// `amux internal ssh-pair`, run by SSH on this host: the identity exchange's far
/// end, over stdin and stdout. It trusts the near end before answering, so
/// the near end trusts only a host that has trusted it.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
pub async fn pair_recv(admin: Admin) -> Result<()> {
    let own = own_identity(&admin).await?;
    let mut stdio = node::ssh_stdio();
    let peer = node::read_ssh_identity(&mut stdio).await?;
    if peer.host_id == own.host_id || peer.pubkey == own.pubkey {
        // The near end learns it reached itself only from the answer.
        node::write_ssh_identity(&mut stdio, &own).await?;
        bail!("SSH pairing peer is this device");
    }
    trust_ssh_peer(&admin, peer, None).await?;
    node::write_ssh_identity(&mut stdio, &own).await?;
    Ok(())
}

/// `amux internal ssh-link`, run by SSH on this host: stdin and stdout joined to the
/// profile's link socket, carrying a peer's link.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
pub async fn relay(profile: &wire::Profile) -> Result<()> {
    // The profile's directory holds its client socket, identity and link
    // socket, on this machine.
    let socket = std::path::Path::new(&profile.socket_path)
        .parent()
        .ok_or_else(|| {
            anyhow!(
                "the profile socket {} has no directory",
                profile.socket_path
            )
        })?
        .join(node::LINK_SOCKET);
    node::relay_stdio_to_unix_socket(socket).await?;
    Ok(())
}

/// Every device this machine knows: the paired ones, those that could be
/// paired, and those its person ignores.
pub async fn hosts(client: &client::Client) -> Result<()> {
    let own = own_identity(&client.admin()).await?;
    let (hosts, _) = crate::verbs::inventory(client).await?;
    print!("{}", device_table(&own.host_id, hosts, &jiff::Zoned::now()));
    Ok(())
}

/// Keeps a device nobody paired out of what every client offers here, or
/// offers it again.
pub async fn ignore(client: &client::Client, device: &str, undo: bool) -> Result<()> {
    let (hosts, _) = crate::verbs::inventory(client).await?;
    let host = candidate(&hosts, device)?;
    client
        .admin()
        .set_ignored(host.host_id().to_vec(), !undo)
        .await
        .map_err(crate::refused)?;
    if undo {
        println!("{} can be paired again.", host.name());
    } else {
        println!(
            "Ignoring {}. `amux ignore --undo {}` offers it again.",
            host.name(),
            quoted(host.name())
        );
    }
    Ok(())
}

/// The command that pairs with the device of this name.
fn pair_command(name: &str) -> String {
    format!("amux pair {}", quoted(name))
}

/// A device's name, quoted for a shell where it has spaces.
fn quoted(name: &str) -> String {
    if name.contains(char::is_whitespace) {
        format!("'{name}'")
    } else {
        name.to_owned()
    }
}

fn device_table(own: &[u8], hosts: Vec<HostEntry>, now: &jiff::Zoned) -> String {
    let mut fleet = ui_state::FleetState::new();
    for host in hosts {
        fleet.update(ui_state::FleetMsg::Event(Box::new(wire::InventoryEvent {
            of: Some(wire::inventory_event::Of::Host(host)),
        })));
    }
    let mut rows = vec![[
        "DEVICE".to_owned(),
        "ID".into(),
        "STATUS".into(),
        "PAIRED".into(),
    ]];
    for device in ui_view::devices(&fleet, own, &std::collections::HashSet::new()) {
        let name = device.entry.name();
        let paired = match device.place {
            DevicePlace::ThisDevice => "".to_owned(),
            // Trust is each side's own: this machine still trusts a host
            // that no longer trusts it, which only pairing again undoes.
            DevicePlace::Paired if device.line == DeviceLine::Unpaired => {
                format!("no: {}", pair_command(name))
            }
            DevicePlace::Paired => device
                .entry
                .trusted()
                .filter(|trusted| trusted.paired_at_ms > 0)
                .and_then(|trusted| ui_view::day_words(trusted.paired_at_ms, now))
                .unwrap_or_else(|| "yes".to_owned()),
            DevicePlace::Ready if device.line == DeviceLine::NeedsPro => {
                format!("no: relayed connections need Pro, {}", upgrade_url())
            }
            DevicePlace::Ready => format!("no: {}", pair_command(name)),
            DevicePlace::Ignored => "no: ignored".to_owned(),
        };
        rows.push([
            name.to_owned(),
            host(device.entry.host_id()),
            ui_view::device_words(&device),
            paired,
        ]);
    }
    if rows.len() <= 2 {
        return "No paired devices, and none found nearby or announced. `amux pair` opens pairing \
                mode here.\n"
            .to_owned();
    }
    let widths: Vec<usize> = (0..4)
        .map(|column| {
            rows.iter()
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for row in rows {
        let line = row
            .iter()
            .zip(&widths)
            .map(|(cell, width)| format!("{cell:width$}"))
            .collect::<Vec<_>>()
            .join("  ");
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// Stops trusting a paired host, asking first unless forced.
pub async fn unpair(admin: Admin, peer: &str, force: bool) -> Result<()> {
    let id = Uuid::parse_str(peer).ok();
    let peers = admin.list_peers().await.map_err(crate::refused)?;
    let mut named = peers.into_iter().filter(|entry| match id {
        Some(id) => entry.host_id == id.as_bytes(),
        None => entry.name == peer,
    });
    let entry = match (named.next(), named.next()) {
        (Some(entry), None) => entry,
        (None, _) => bail!("{peer} is not a paired device"),
        (Some(_), Some(_)) => bail!("more than one paired device is called {peer}; name it by id"),
    };
    if !force {
        if !std::io::stdin().is_terminal() {
            bail!("unpairing asks first; pass --force to unpair without asking");
        }
        let answer = ask(&format!(
            "Stop trusting {} ({})? Its agents leave this fleet. [y/N] ",
            entry.name,
            host(&entry.host_id)
        ))?;
        if !matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes") {
            println!("Still paired.");
            return Ok(());
        }
    }
    let removed = admin
        .unpair(entry.host_id.clone())
        .await
        .map_err(crate::refused)?;
    println!("Unpaired {} ({}).", removed.name, host(&removed.host_id));
    Ok(())
}

/// Signs a profile in: the account service's device sign-in in the
/// browser, naming this machine on its approval page, then the daemon binds
/// the profile with the session token it gave. A profile that already has
/// agents or paired hosts is adopted only when the person says so.
pub async fn login(
    door: &Installation,
    profile: Option<&wire::Profile>,
    cloud_url: &str,
) -> Result<()> {
    use wire::sign_in_event::Of;
    let mut events = door
        .sign_in(wire::SignInRequest {
            profile_id: profile.map(|profile| profile.id.clone()),
            cloud_url: cloud_url.to_owned(),
            adopt_non_pristine: false,
        })
        .await
        .map_err(crate::refused)?;
    while let Some(event) = events.next().await.transpose().map_err(crate::refused)? {
        match event.of {
            Some(Of::Code(code)) => {
                println!("\nTo sign in, open:");
                println!("  {}", code.verification_uri_complete);
                println!(
                    "\nOr open {} and enter the code {}.",
                    code.verification_uri, code.user_code
                );
                println!("\nWaiting for you to sign in...");
            }
            Some(Of::Adopt(asked)) => {
                let answer = ask(
                    "This profile already has agents or paired devices. Sign it in to this account \
                     anyway? [y/N] ",
                )?;
                let adopt = matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes");
                door.answer_sign_in(wire::AnswerSignInRequest {
                    sign_in_id: asked.sign_in_id,
                    adopt,
                })
                .await
                .map_err(crate::refused)?;
                if !adopt {
                    println!("Not signed in.");
                    return Ok(());
                }
            }
            Some(Of::SignedIn(bound)) => {
                let who = [&bound.account_name, &bound.email]
                    .into_iter()
                    .find(|who| !who.is_empty())
                    .cloned()
                    .unwrap_or_else(|| "your account".to_owned());
                println!("Signed {} in as {who}.", bound.label);
                return Ok(());
            }
            None => {}
        }
    }
    bail!("the sign-in ended before it finished")
}

/// Signs a profile out; its agents and paired hosts stay.
pub async fn logout(admin: Admin, profile: &wire::Profile) -> Result<()> {
    admin.sign_out().await.map_err(crate::refused)?;
    println!(
        "Signed {} out; its agents and paired devices stay.",
        profile.label
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pairing refusal as the daemon sends it: its typed reason in the
    /// details, beside words that are not read.
    fn pairing_refusal(reason: PairingReason, words: &str) -> RpcError {
        node::status(
            wire::Error::new(wire::ErrorCode::PermissionDenied, words).with_detail(
                &wire::PairingError {
                    reason: reason as i32,
                    detail: String::new(),
                },
            ),
        )
        .into()
    }

    #[test]
    fn a_wrong_pin_is_refused_in_words() {
        let refusal =
            refused(pairing_refusal(PairingReason::InvalidPin, "INVALID_PIN")).to_string();
        assert_eq!(
            refusal,
            "the PIN did not match, or the other device's pairing window has closed; \
             check the PIN it shows and try again"
        );
        assert!(!refusal.contains("INVALID_PIN"));
        // Locked out after too many wrong PINs: said so, with the way on.
        let locked =
            refused(pairing_refusal(PairingReason::Locked, "whatever it says")).to_string();
        assert!(
            locked.contains("too many wrong PINs") && locked.contains("amux pair"),
            "{locked}"
        );
        // Told apart by the reason alone: the old words with no reason
        // are any other refusal, which reads as it did.
        assert_eq!(
            refused(tonic::Status::permission_denied("PAIRING_LOCKED").into()).to_string(),
            "PAIRING_LOCKED"
        );
        assert_eq!(
            refused(tonic::Status::permission_denied("not allowed").into()).to_string(),
            "not allowed"
        );
    }

    #[test]
    fn a_pair_target_is_an_address_an_ssh_destination_or_a_name() {
        assert_eq!(
            Target::parse("192.168.1.4:7420").unwrap(),
            Target::Addr("192.168.1.4:7420".parse().unwrap())
        );
        assert_eq!(
            Target::parse("me@studio.local").unwrap(),
            Target::Ssh("me@studio.local".into())
        );
        assert_eq!(
            Target::parse(" den mac ").unwrap(),
            Target::Found("den mac".into())
        );
        assert!(Target::parse("  ").is_err());
    }

    #[test]
    fn a_qr_window_shows_the_link_the_daemon_composed() {
        let host = Uuid::from_bytes([3; 16]);
        let offered = node::QrPairingPayload {
            host_id: host,
            secret: [9; 32],
            port: 7420,
            addrs: vec![[10, 0, 0, 2].into()],
            name: "desk".to_owned(),
        };
        let started = PairingWindow {
            identity: Some(PairingIdentity {
                host_id: host.as_bytes().to_vec(),
                ..PairingIdentity::default()
            }),
            ttl_seconds: 300,
            addrs: vec!["10.0.0.2:7420".into()],
            qr_link: node::qr_link("https://amux.sh", &offered),
            ..PairingWindow::default()
        };
        let lines = invitation(&started, true).unwrap();
        let link = lines
            .iter()
            .find_map(|line| line.strip_prefix("Pairing link: "))
            .unwrap();
        assert!(link.starts_with("https://amux.sh/p#"), "{link}");
        let parsed = node::parse_pair_link(link).unwrap();
        assert_eq!(parsed, offered);
    }

    #[test]
    fn a_pin_reads_in_two_groups_with_what_each_device_does_next() {
        let started = PairingWindow {
            identity: Some(PairingIdentity {
                name: "den mac".into(),
                ..PairingIdentity::default()
            }),
            ttl_seconds: 300,
            // Sorted, as a window's are: loopback first, and never offered.
            addrs: vec!["127.0.0.1:7420".into(), "10.0.0.2:7420".into()],
            pin: Some("482913".into()),
            ..PairingWindow::default()
        };
        assert_eq!(
            invitation(&started, false).unwrap(),
            vec![
                "Pairing PIN: 482 913".to_owned(),
                "Whoever enters this PIN can run agents on this machine as you. Enter it only \
                 on your own devices."
                    .to_owned(),
                String::new(),
                "On the phone: choose den mac and enter the PIN, or run `amux pair --qr` here \
                 to scan instead."
                    .to_owned(),
                "On another device: run `amux pair 'den mac'` (or `amux pair 10.0.0.2:7420` \
                 if it is not found nearby) and enter the PIN."
                    .to_owned(),
            ]
        );
    }

    #[test]
    fn a_window_reads_in_its_largest_whole_unit() {
        assert_eq!(duration(300), "5 minutes");
        assert_eq!(duration(90), "90 seconds");
        assert_eq!(duration(3_600), "1 hour");
        assert_eq!(duration(30 * 86_400), "30 days");
    }

    #[test]
    fn a_demo_duration_parses_its_unit_and_refuses_garbage() {
        assert_eq!(parse_duration("45m"), Ok(Duration::from_secs(2_700)));
        assert_eq!(parse_duration("12h"), Ok(Duration::from_secs(43_200)));
        assert_eq!(parse_duration("30d"), Ok(Duration::from_secs(30 * 86_400)));
        assert_eq!(parse_duration("90"), Ok(Duration::from_secs(90)));
        assert!(parse_duration("0d").is_err());
        assert!(parse_duration("3w").is_err());
        assert!(parse_duration("abc").is_err());
    }

    fn paired(id: u8, name: &str, reach: wire::trusted::Reach) -> HostEntry {
        HostEntry::trusted_host(vec![id; 16], name, reach)
    }

    /// The table's line for the device `name`.
    fn row(hosts: Vec<HostEntry>, name: &str) -> String {
        let now: jiff::Zoned = "2026-12-12T12:00[UTC]".parse().unwrap();
        let mut hosts = hosts;
        hosts.push(paired(9, "here", wire::trusted::Reach::Here(wire::Here {})));
        let table = device_table(&[9; 16], hosts, &now);
        assert!(table.starts_with("DEVICE"), "{table}");
        table
            .lines()
            .find(|line| line.starts_with(name))
            .unwrap_or_else(|| panic!("no {name}:\n{table}"))
            .to_owned()
    }

    #[test]
    fn a_paired_device_says_its_route_or_when_it_was_last_seen_and_the_day_it_was_paired() {
        let online = wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Relay));
        let studio = row(vec![paired(1, "studio", online)], "studio");
        assert!(studio.contains("relayed"), "{studio}");
        assert!(studio.ends_with("yes"), "{studio}");

        let day = |date: &str| {
            let at: jiff::Zoned = format!("{date}T09:00[UTC]").parse().unwrap();
            at.timestamp().as_millisecond()
        };
        let mut phone = paired(
            2,
            "iPhone",
            wire::trusted::Reach::Offline(wire::Offline::default()),
        );
        if let Some(wire::host_entry::Standing::Trusted(trusted)) = &mut phone.standing {
            trusted.paired_at_ms = day("2026-11-03");
            trusted.last_seen_ms = Some(day("2020-11-06"));
        }
        let phone = row(vec![phone], "iPhone");
        assert!(phone.contains("offline · seen 6 Nov 2020"), "{phone}");
        assert!(phone.ends_with("3 Nov"), "{phone}");
    }

    /// The relay refused it for the account's free plan: the table says so,
    /// not a bare "away".
    #[test]
    fn a_device_away_on_the_free_plan_names_the_plan() {
        let away = wire::trusted::Reach::Away(wire::Away {});
        let plap = row(vec![paired(1, "plap", away)], "plap");
        assert!(plap.contains("relayed connections need Pro"), "{plap}");
    }

    /// A device that unpaired this machine is still trusted here, but the
    /// table says it no longer trusts this machine and how to pair again.
    #[test]
    fn a_device_that_unpaired_this_one_says_to_pair_again() {
        let revoked = wire::trusted::Reach::Offline(wire::Offline {
            revoked: true,
            ..Default::default()
        });
        let desk = row(vec![paired(1, "desk", revoked)], "desk");
        assert!(desk.contains("unpaired this device"), "{desk}");
        assert!(desk.ends_with("no: amux pair desk"), "{desk}");
    }

    fn candidate_with(name: &str, change: impl FnOnce(&mut wire::Candidate)) -> HostEntry {
        let mut entry = HostEntry::candidate_host(vec![3; 16], name, Vec::new());
        if let Some(wire::host_entry::Standing::Candidate(candidate)) = &mut entry.standing {
            change(candidate);
        }
        entry
    }

    #[test]
    fn a_device_ready_to_pair_names_the_command_that_pairs_it() {
        let den = candidate_with("den mac", |den| den.addrs = vec!["192.168.1.9:4000".into()]);
        let den = row(vec![den], "den mac");
        assert!(den.contains("nearby"), "{den}");
        assert!(den.ends_with("no: amux pair 'den mac'"), "{den}");

        let nova = row(
            vec![candidate_with("nova", |nova| nova.needs_pro = true)],
            "nova",
        );
        assert!(
            nova.ends_with("no: relayed connections need Pro, https://amux.sh/account"),
            "{nova}"
        );

        let nas = candidate_with("nas", |nas| {
            nas.announced_by = vec![wire::Host {
                name: "studio".into(),
                ..wire::Host::default()
            }];
        });
        let nas = row(vec![nas], "nas");
        assert!(nas.contains("through studio"), "{nas}");
    }

    #[test]
    fn an_ignored_device_says_so() {
        let work = row(
            vec![candidate_with("work", |work| work.ignored = true)],
            "work",
        );
        assert!(work.contains("not around"), "{work}");
        assert!(work.ends_with("no: ignored"), "{work}");
    }
}
