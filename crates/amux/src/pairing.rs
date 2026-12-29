//! Pairing, hosts and sign-in: the selected profile's calls on its own
//! socket, a sign-in on the front door, and the hidden command SSH runs on
//! the far host of an SSH link (`amux internal ssh-link`).

use std::io::{IsTerminal as _, Write as _};
use std::net::SocketAddr;
use std::path::Path;

use anyhow::{Context as _, Result, anyhow, bail};
use app_core::devices::adding::AddEnd;
use app_core::devices::pairing::Others;
use app_core::{AddStepState, Adding, DeviceLine, DevicePlace, PairEnd, pairing_digits};
use client::{Admin, EventStream, Installation, RpcError};
use futures_util::StreamExt as _;
use uuid::Uuid;
use wire::answer_ask_request::Answer;
use wire::ask_to_pair_request::Of;
use wire::invite_response::News;
use wire::{HostEntry, PairingIdentity};

/// Where Pro is bought, for a host only the relay reaches.
fn upgrade_url() -> String {
    format!("{}/account", settings::DEFAULT_CLOUD_URL)
}

/// What `amux pair <target>` names.
#[derive(Debug, PartialEq)]
pub enum Target {
    /// A device this one is not paired with, by name or id: one it knows of,
    /// found nearby or announced by the relay or a paired device, or else a
    /// machine its person reaches over SSH.
    Found(String),
    /// A host's direct address.
    Addr(SocketAddr),
    /// The link behind another host's QR code.
    Link(String),
    /// An ssh destination, added over SSH.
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
        } else if target.contains("://") {
            Target::Link(target.to_owned())
        } else if target.contains('@') {
            Target::Ssh(target.to_owned())
        } else {
            Target::Found(target.to_owned())
        })
    }
}

/// What the person types, a line at a time. One thread reads it for the
/// command's life, so a question that stops mattering is dropped without
/// losing the answer to the next.
pub(crate) struct Typed(tokio::sync::mpsc::UnboundedReceiver<String>);

impl Typed {
    pub(crate) fn new() -> Typed {
        let (lines, typed) = tokio::sync::mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines() {
                let Ok(line) = line else { return };
                if lines.send(line).is_err() {
                    return;
                }
            }
        });
        Typed(typed)
    }

    /// Asks a yes or no question; anything but yes is no, as is nothing more
    /// to read.
    pub(crate) async fn yes(&mut self, question: &str) -> Result<bool> {
        // What was typed before the question was not an answer to it, except
        // from a script, which wrote its answers ahead.
        if std::io::stdin().is_terminal() {
            while self.0.try_recv().is_ok() {}
        }
        print!("{question} [y/N] ");
        std::io::stdout().flush()?;
        let answer = self.0.recv().await.unwrap_or_default();
        Ok(matches!(
            answer.trim().to_ascii_lowercase().as_str(),
            "y" | "yes"
        ))
    }

    /// Reads the next line after `prompt`; none once there is nothing more
    /// to read.
    async fn line(&mut self, prompt: &str) -> Result<Option<String>> {
        print!("{prompt} ");
        std::io::stdout().flush()?;
        Ok(self.0.recv().await.map(|line| line.trim().to_owned()))
    }

    /// Reads a password, which the terminal does not show.
    pub(crate) async fn secret(&mut self, prompt: &str) -> Result<Option<String>> {
        hidden(self.line(prompt)).await
    }

    /// Reads a key, which the terminal does not show: a line, or a private
    /// key in the lines it comes in.
    pub(crate) async fn key(&mut self, prompt: &str) -> Result<Option<String>> {
        hidden(self.pasted(prompt)).await
    }

    async fn pasted(&mut self, prompt: &str) -> Result<Option<String>> {
        let Some(first) = self.line(prompt).await? else {
            return Ok(None);
        };
        let ends = |line: &str| line.contains("-----END ");
        if first.starts_with("-----BEGIN ") && !ends(&first) {
            let mut key = first + "\n";
            while let Some(line) = self.0.recv().await {
                key.push_str(&line);
                key.push('\n');
                if ends(&line) {
                    return Ok(Some(key));
                }
            }
            return Ok(None);
        }
        // Keeping only the first of several lines would be found out when the
        // key is used, and the shell would be given the others to run.
        let mut more = false;
        while let Ok(Some(_)) = tokio::time::timeout(PASTING, self.0.recv()).await {
            more = true;
        }
        if more {
            bail!("that was more than one line. Read it from a file instead, with < FILE");
        }
        Ok(Some(first))
    }
}

/// How long after a line the next of the same paste comes at the latest.
const PASTING: std::time::Duration = std::time::Duration::from_millis(100);

/// Waits for what is typed with the terminal not showing it. Where it can't be
/// kept from that, nothing is asked for.
async fn hidden(typed: impl Future<Output = Result<Option<String>>>) -> Result<Option<String>> {
    let unshown = match std::io::stdin().is_terminal() {
        true => Some(os::echo::Unshown::start().context(
            "this terminal can't be kept from showing what is typed in it, so nothing was asked \
             for. Pipe it in, or use another terminal",
        )?),
        false => None,
    };
    let typed = tokio::select! {
        typed = typed => typed,
        // Left to itself Ctrl+C would leave the terminal showing nothing
        // of what is typed in it next.
        _ = tokio::signal::ctrl_c() => Ok(None),
    };
    drop(unshown);
    println!();
    typed
}

/// Says who else will pair with the device just paired, or unpair the one
/// just unpaired.
fn say_others(what: Others, names: &[String]) {
    if !names.is_empty() {
        println!("  {}", what.will(names));
    }
}

/// The other devices a pairing brings along, unless it is to be `alone` or
/// the daemon would leave that to the person to ask for.
fn brought(others: Option<wire::PairOthers>, alone: bool) -> Vec<String> {
    others
        .filter(|others| others.on && !alone)
        .map(|others| others.names)
        .unwrap_or_default()
}

/// How a shown code is kept: the options of `amux pair` with no target.
#[derive(Debug, Default)]
pub struct Showing {
    /// Print the code's link too.
    pub link: bool,
    /// The secret of a code that stays good, whoever pairs by it. They are
    /// other people as like as not, so no device of this person's is paired
    /// with them.
    pub secret: Option<[u8; 32]>,
    /// Whoever pairs is paired with this device only.
    pub alone: bool,
}

/// Reads the secret of a lasting code: 64 hex digits.
pub fn read_secret(path: &Path) -> Result<[u8; 32]> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading the pairing secret in {}", path.display()))?;
    let text = text.trim();
    let bytes: Option<Vec<u8>> = (text.len() == 64 && text.is_ascii())
        .then(|| {
            (0..64)
                .step_by(2)
                .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
                .collect()
        })
        .flatten();
    bytes
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| {
            anyhow!(
                "{} does not hold 64 hex digits; `openssl rand -hex 32` makes them",
                path.display()
            )
        })
}

/// Pairs whichever device comes: answers one that is asking, and shows a
/// code for one that scans. Ends once a device paired, unless the code is
/// a lasting one; ending the command puts the code away.
pub async fn wait(
    door: &Installation,
    selected: &wire::Profile,
    admin: &Admin,
    showing: Showing,
) -> Result<()> {
    let mut typed = std::io::stdin().is_terminal().then(Typed::new);
    let mut asks = door.subscribe_asks().await.map_err(crate::refused)?;
    let mut waiting = next_asks(&mut asks).await?;
    let mut code: Option<EventStream<News>> = None;
    let introduce = !showing.alone && showing.secret.is_none();
    let mut others = Vec::new();
    loop {
        if let (Some(typed), Some(ask)) = (&mut typed, waiting.first().cloned()) {
            waiting = match answer(door, selected, &ask, showing.alone, typed, &mut asks).await? {
                Answered::Paired => {
                    // Another profile's devices are not this one's.
                    if let Some(peer) = ask.peer.filter(|_| ask.profile_id == selected.id) {
                        say_name_taken(admin, &peer.host_id, &peer.name).await?;
                    }
                    return Ok(());
                }
                Answered::Refused => next_asks(&mut asks).await?,
                Answered::Gone(now) => now,
            };
            continue;
        }
        if code.is_none() {
            let mut news = admin
                .invite(wire::InviteRequest {
                    reusable: showing.secret.is_some(),
                    secret: showing.secret.map(Vec::from),
                    introduce,
                })
                .await
                .map_err(crate::refused)?;
            match news.next().await.transpose().map_err(crate::refused)? {
                Some(News::Open(open)) => {
                    for line in invitation(&open, showing.link, showing.secret.is_some())? {
                        println!("{line}");
                    }
                    others = brought(open.others, !introduce);
                }
                other => bail!("the daemon showed no code: {other:?}"),
            }
            code = Some(news);
        }
        let news = code.as_mut().expect("shown above");
        tokio::select! {
            said = news.next() => match said.transpose().map_err(crate::refused)? {
                Some(News::Joining(peer)) => println!("{} scanned it…", peer.name),
                Some(News::Paired(peer)) => {
                    println!("✓ Paired with {}", peer.name);
                    say_name_taken(admin, &peer.host_id, &peer.name).await?;
                    say_others(Others::Pair, &others);
                    if showing.secret.is_none() {
                        return Ok(());
                    }
                }
                Some(News::Open(_)) => println!("Not paired. The code still works."),
                None => bail!("the daemon stopped while the code was shown"),
            },
            now = next_asks(&mut asks) => waiting = now?,
        }
    }
}

async fn next_asks(asks: &mut EventStream<Vec<wire::WaitingAsk>>) -> Result<Vec<wire::WaitingAsk>> {
    asks.next()
        .await
        .transpose()
        .map_err(crate::refused)?
        .context("the daemon stopped")
}

/// Waits until the ask `token` names is over, and returns the ones waiting
/// then.
async fn gone(
    asks: &mut EventStream<Vec<wire::WaitingAsk>>,
    token: &[u8],
) -> Result<Vec<wire::WaitingAsk>> {
    loop {
        let now = next_asks(asks).await?;
        if now.iter().all(|ask| ask.token != token) {
            return Ok(now);
        }
    }
}

/// Whether the device that asked is paired with the profile it asked.
async fn paired(door: &Installation, ask: &wire::WaitingAsk) -> Result<bool> {
    let Some(peer) = &ask.peer else {
        return Ok(false);
    };
    let profiles = door.list_profiles().await.map_err(crate::refused)?;
    let Some(asked) = profiles.iter().find(|profile| profile.id == ask.profile_id) else {
        return Ok(false);
    };
    let peers = crate::connect::client_of(asked)
        .await?
        .admin()
        .list_peers()
        .await
        .map_err(crate::refused)?;
    Ok(peers.iter().any(|paired| paired.host_id == peer.host_id))
}

fn peer_name(ask: &wire::WaitingAsk) -> &str {
    ask.peer.as_ref().map_or("A device", |peer| &peer.name)
}

/// What came of putting an ask to the person.
enum Answered {
    Paired,
    Refused,
    /// The ask ended before they answered it here; the asks then.
    Gone(Vec<wire::WaitingAsk>),
}

/// Puts one ask to the person, for as long as the device asks.
async fn answer(
    door: &Installation,
    selected: &wire::Profile,
    ask: &wire::WaitingAsk,
    alone: bool,
    typed: &mut Typed,
    asks: &mut EventStream<Vec<wire::WaitingAsk>>,
) -> Result<Answered> {
    let name = peer_name(ask);
    // A device may ask any profile on this machine, whichever is selected.
    let with = if ask.profile_id == selected.id {
        String::new()
    } else {
        door.list_profiles()
            .await
            .map_err(crate::refused)?
            .iter()
            .find(|profile| profile.id == ask.profile_id)
            .map(|profile| format!(" with {}", profile.label))
            .unwrap_or_default()
    };
    let question = format!(
        "{name} wants to pair{with}. Does it show {}?",
        pairing_digits(ask.number)
    );
    // The question goes when the ask does. Once answered yes the ask goes
    // by pairing too, so it is watched only until then.
    let yes = tokio::select! {
        yes = typed.yes(&question) => yes?,
        now = gone(asks, &ask.token) => {
            let now = now?;
            println!();
            // Another client of this machine's may have said yes.
            if paired(door, ask).await? {
                println!("✓ Paired with {name}");
                return Ok(Answered::Paired);
            }
            println!("{name} is no longer asking.");
            return Ok(Answered::Gone(now));
        }
    };
    if !yes {
        let no = Answer::No(wire::PairNo { ignore: false });
        door.answer_ask(&ask.profile_id, ask.token.clone(), no)
            .await
            .map_err(|error| refused(error, name))?;
        println!("Not paired.");
        return Ok(Answered::Refused);
    }
    println!("Waiting for {name}.");
    let others = brought(ask.others.clone(), alone);
    let yes = Answer::Pair(wire::PairYes {
        introduce: !others.is_empty(),
    });
    door.answer_ask(&ask.profile_id, ask.token.clone(), yes)
        .await
        .map_err(|error| refused(error, name))?;
    println!("✓ Paired with {name}");
    say_others(Others::Pair, &others);
    Ok(Answered::Paired)
}

/// What a code shows: the QR code, what it grants, and where this device
/// can be asked instead.
fn invitation(open: &wire::Invitation, link: bool, lasting: bool) -> Result<Vec<String>> {
    let mut lines = vec![terminal_qr(&open.link)?];
    lines.push(
        "Scan it with the phone's camera: it gets amux if the phone doesn't have it, and \
         pairs if it does."
            .to_owned(),
    );
    // Pairing gives the other device this machine's agents, so the person is
    // told what the code grants where they show it.
    lines.push(
        "Whoever scans it can run agents on this machine as you. Scan it only with your own \
         devices."
            .to_owned(),
    );
    if link {
        lines.push(format!("Pairing link: {}", open.link));
    }
    if lasting {
        lines.push("It pairs every device that scans it until you press Ctrl+C.".to_owned());
        return Ok(lines);
    }
    // An address is for a network where devices do not find each other.
    let elsewhere = open.addrs.iter().find(|addr| {
        !addr
            .parse::<std::net::SocketAddr>()
            .is_ok_and(|addr| addr.ip().is_loopback())
    });
    let run = elsewhere.map_or(String::new(), |addr| {
        format!(", or run `amux pair {addr}` there")
    });
    lines.push(format!(
        "Or press Pair on the other device{run}. Ctrl+C stops."
    ));
    Ok(lines)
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

/// Pairs with a host this machine knows of, at an address, or by the link
/// of the code it shows, its person and this one's both saying yes; or adds
/// a machine over SSH.
pub async fn pair(
    door: &Installation,
    selected: &wire::Profile,
    client: &client::Client,
    target: Target,
    alone: bool,
) -> Result<()> {
    let (of, mut name) = match target {
        Target::Ssh(target) => return add_over_ssh(selected, client, &target, alone).await,
        Target::Addr(addr) => (Of::Addr(addr.to_string()), addr.to_string()),
        Target::Link(link) => (Of::Link(link), "the device".to_owned()),
        Target::Found(name) => {
            let (hosts, _) = crate::verbs::inventory(client).await?;
            let host = match named(&hosts, &name) {
                Ok(host) => host,
                // One SSH reaches has no amux, or not one found from here.
                Err(unknown) => {
                    let Some(machine) = ssh_machine(&client.admin(), &name).await? else {
                        return Err(unknown);
                    };
                    return add_over_ssh(selected, client, &machine.target, alone).await;
                }
            };
            (Of::HostId(host.host_id().to_vec()), host.name().to_owned())
        }
    };
    println!("Connecting to {name}");
    let mut news = client
        .admin()
        .ask_to_pair(of)
        .await
        .map_err(|error| refused(error, &name))?;
    let mut typed = Typed::new();
    let mut others = Vec::new();
    loop {
        match heard(&mut news, &name).await? {
            wire::ask_to_pair_response::News::Paired(peer) => {
                println!("✓ Paired with {}", peer.name);
                say_name_taken(&client.admin(), &peer.host_id, &peer.name).await?;
                say_others(Others::Pair, &others);
                return Ok(());
            }
            wire::ask_to_pair_response::News::Compare(compare) => {
                name = compare.peer.map_or(name, |peer| peer.name);
                let question = match compare.number {
                    Some(number) => format!("Does {name} show {}?", pairing_digits(number)),
                    None => format!("Pair with {name}?"),
                };
                let yes = tokio::select! {
                    yes = typed.yes(&question) => yes?,
                    // It ended over there while the question stood.
                    said = heard(&mut news, &name) => {
                        println!();
                        match said {
                            Err(ended) => return Err(ended),
                            Ok(other) => bail!("{other:?} came before an answer"),
                        }
                    }
                };
                if !yes {
                    // Leaving withdraws the ask.
                    println!("Not paired.");
                    return Ok(());
                }
                if compare.number.is_some() {
                    println!("Waiting for {name}. Nothing there? Open amux on it.");
                }
                others = brought(compare.others, alone);
                let yes = Answer::Pair(wire::PairYes {
                    introduce: !others.is_empty(),
                });
                door.answer_ask(&selected.id, compare.token, yes)
                    .await
                    .map_err(|error| refused(error, &name))?;
            }
        }
    }
}

/// Suggests renaming a device just paired whose name another has.
async fn say_name_taken(admin: &Admin, host: &[u8], name: &str) -> Result<()> {
    let own = admin.get_device_identity().await.map_err(crate::refused)?;
    let peers = admin.list_peers().await.map_err(crate::refused)?;
    let mut others = peers.iter().filter(|peer| peer.host_id != host);
    if wire::same_device_name(&own.name, name)
        || others.any(|other| wire::same_device_name(&other.name, name))
    {
        println!("  {}", app_core::name_taken_words(name));
    }
    Ok(())
}

/// How long a device just added has to say what it can do.
const SAYS_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Says so where a computer just added can run sandboxes and nobody has turned
/// them on. One that says nothing of them in time is left at that.
async fn say_can_run_sandboxes(client: &client::Client, id: &[u8], name: &str) {
    use wire::inventory_event::Of;
    let said = async {
        let mut stream = client.inventory().subscribe().await.ok()?;
        while let Some(Ok(event)) = stream.next().await {
            if let Some(Of::Host(host)) = event.of
                && host.host_id() == id
                && (host.sandboxes.is_some() || host.platform() != wire::Platform::Linux)
            {
                return can_run_sandboxes(&host, name);
            }
        }
        None
    };
    if let Ok(Some(said)) = tokio::time::timeout(SAYS_WITHIN, said).await {
        println!("{said}");
    }
}

fn can_run_sandboxes(host: &HostEntry, name: &str) -> Option<String> {
    use wire::sandboxes_on_host::Standing;
    let standing = host.sandboxes.as_ref()?.standing.as_ref()?;
    matches!(standing, Standing::Offered(_)).then(|| {
        format!("{name} can run sandboxes too. To set it up, run this there: amux setup sandboxes")
    })
}

/// What an ask says next, or why it came to nothing.
async fn heard(
    news: &mut EventStream<wire::ask_to_pair_response::News>,
    name: &str,
) -> Result<wire::ask_to_pair_response::News> {
    news.next()
        .await
        .context("the daemon stopped")?
        .map_err(|error| refused(error, name))
}

/// The device of this name that can be asked: one not paired, or one that
/// unpaired this machine.
fn named<'a>(hosts: &'a [HostEntry], name: &str) -> Result<&'a HostEntry> {
    if let Some(gone) = hosts.iter().find(|host| {
        host.offline().is_some_and(|offline| offline.revoked) && answers_to(host, name)
    }) {
        return Ok(gone);
    }
    candidate(hosts, name)
}

fn answers_to(host: &HostEntry, name: &str) -> bool {
    host.name() == name || Uuid::from_slice(host.host_id()).is_ok_and(|id| id.to_string() == name)
}

fn candidate<'a>(hosts: &'a [HostEntry], name: &str) -> Result<&'a HostEntry> {
    let found = hosts
        .iter()
        .filter(|host| host.candidate().is_some() && answers_to(host, name))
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

/// Why a pairing with `name` came to nothing, in words.
fn refused(error: RpcError, name: &str) -> anyhow::Error {
    let Some(pairing) = error.pairing() else {
        return crate::refused(error);
    };
    match PairEnd::of(&pairing) {
        PairEnd::NeedsPro => anyhow!(
            "{name} can be reached only through amux's relay, and relayed connections need \
             Pro: {}. On the same network, or through a device both are paired with, pairing \
             works on any plan.",
            upgrade_url()
        ),
        end => anyhow!("{}", end.words(name)),
    }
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

/// What a device that is being paired with is shown of this one.
pub fn identity(own: wire::DeviceIdentity) -> PairingIdentity {
    PairingIdentity {
        host_id: own.host_id,
        pubkey: own.pubkey,
        name: own.name,
        platform: wire::Platform::here() as i32,
    }
}

/// The machine SSH reaches by `name`, if its person has set one up.
async fn ssh_machine(admin: &Admin, name: &str) -> Result<Option<wire::SshMachine>> {
    let listed = admin.list_ssh_machines().await.map_err(crate::refused)?;
    Ok(listed.machines.into_iter().find(|machine| {
        machine.name.eq_ignore_ascii_case(name) || machine.target.eq_ignore_ascii_case(name)
    }))
}

/// Adds the machine at an SSH destination: installs amux there when it is
/// missing, pairs, and signs it in as this profile is. A person is asked
/// first; a script's asking was the command itself.
async fn add_over_ssh(
    selected: &wire::Profile,
    client: &client::Client,
    target: &str,
    alone: bool,
) -> Result<()> {
    let admin = client.admin();
    let listed = admin.list_ssh_machines().await.map_err(crate::refused)?;
    let (typed_user, host) = match target.rsplit_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, target),
    };
    let machine = listed
        .machines
        .iter()
        .find(|machine| machine.target == host);
    if machine.is_some_and(|machine| machine.platform() == wire::Platform::Windows) {
        bail!("{host} runs Windows: install amux there, then run `amux pair` on both");
    }
    // An address is no name; the machine's own does until it is given one.
    let mut name = match machine {
        Some(machine) => machine.name.clone(),
        None if host.parse::<std::net::IpAddr>().is_ok() => String::new(),
        None => wire::HostName::parse(host.split('.').next().unwrap_or(host))
            .map(wire::HostName::into_string)
            .unwrap_or_default(),
    };
    let user = typed_user
        .map(str::to_owned)
        .or_else(|| machine.map(|machine| machine.user.clone()))
        .unwrap_or_default();
    let account = matches!(
        selected
            .cloud
            .as_ref()
            .and_then(|cloud| cloud.standing.as_ref()),
        Some(wire::cloud_standing::Standing::SignedIn(_))
    )
    .then(|| selected.email.clone());
    let mut typed = Typed::new();
    if std::io::stdin().is_terminal() {
        let as_user = match user.as_str() {
            "" => String::new(),
            user => format!(" as {user}"),
        };
        let signs_in = match &account {
            Some(account) => format!("pairs, and signs in as {account}"),
            None => "and pairs".to_owned(),
        };
        println!("Add {host} over SSH{as_user}? This installs amux if it isn’t there, {signs_in}.");
        let asked = match name.as_str() {
            "" => "Name [its own]".to_owned(),
            name => format!("Name [{name}]"),
        };
        match typed.line(&asked).await? {
            Some(chosen) if !chosen.is_empty() => name = chosen,
            _ => {}
        }
        let go = typed.line("Go ahead? [Y/n]").await?;
        if !go.is_some_and(|go| matches!(go.to_ascii_lowercase().as_str(), "" | "y" | "yes")) {
            println!("Not added.");
            return Ok(());
        }
    }
    let machine = wire::AddMachine {
        target: target.to_owned(),
        name: name.clone(),
        introduce: !alone,
        sign_in: account.is_some(),
        start_at_boot: true,
        agent_socket: std::env::var("SSH_AUTH_SOCK").ok(),
    };
    let (replies, replied) = tokio::sync::mpsc::unbounded_channel();
    let mut news = admin
        .add_over_ssh(machine, replied)
        .await
        .map_err(crate::refused)?;
    let shown = if name.is_empty() { host } else { &name };
    let mut adding = Adding::new(shown.to_owned(), user, account);
    let mut done = 0;
    loop {
        let said = tokio::select! {
            said = news.next() => said,
            // Leaving stops it after the step under way. Asked for here, as
            // reading a password takes the key over for good.
            _ = tokio::signal::ctrl_c() => bail!("{shown} was not added"),
        };
        adding.hear(
            said.context("the daemon stopped")?
                .map_err(crate::refused)?,
        );
        // Each step is said as it is done, so a slow one is seen to be the
        // next.
        let steps = adding.steps();
        let finished = steps
            .iter()
            .take_while(|(state, _)| *state == AddStepState::Done)
            .count();
        for (_, words) in steps.iter().take(finished).skip(done) {
            println!("✓ {words}");
        }
        done = done.max(finished);
        if let Some(question) = &adding.question {
            let reply = if question.secret {
                typed.secret(&question.text).await?
            } else {
                typed.line(&question.text).await?
            };
            let reply = reply.ok_or_else(|| anyhow!("{shown} was not added"))?;
            let _ = replies.send(reply);
        }
        match adding.end.take() {
            None => {}
            Some(AddEnd::Failed(why)) => bail!("{why}"),
            Some(AddEnd::Added(added)) => {
                if let Some(account) = adding.own_account() {
                    println!("  It stays signed in as {account}.");
                }
                if !added.run_there.is_empty() {
                    println!(
                        "  To have amux start when {shown} does, run this there: {}",
                        added.run_there
                    );
                }
                if let Some(peer) = &added.peer {
                    say_name_taken(&client.admin(), &peer.host_id, &peer.name).await?;
                }
                say_others(Others::Pair, &added.others);
                if let Some(peer) = &added.peer {
                    say_can_run_sandboxes(client, &peer.host_id, shown).await;
                }
                return Ok(());
            }
        }
    }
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
    let own = client
        .admin()
        .get_device_identity()
        .await
        .map_err(crate::refused)?;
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

pub(crate) fn fleet_of(hosts: Vec<HostEntry>, agents: Vec<wire::Agent>) -> ui_state::FleetState {
    use wire::inventory_event::Of;
    let mut fleet = ui_state::FleetState::new();
    let hosts = hosts.into_iter().map(Of::Host);
    for of in hosts.chain(agents.into_iter().map(Of::Agent)) {
        let event = wire::InventoryEvent { of: Some(of) };
        fleet.update(ui_state::FleetMsg::Event(Box::new(event)));
    }
    fleet
}

fn device_table(own: &[u8], hosts: Vec<HostEntry>, now: &jiff::Zoned) -> String {
    let called: Vec<String> = hosts
        .iter()
        .filter(|host| host.candidate().is_some())
        .map(|host| host.name().to_owned())
        .collect();
    let fleet = fleet_of(hosts, Vec::new());
    let mut rows = vec![[
        "DEVICE".to_owned(),
        "STATUS".into(),
        "PAIRED".into(),
        // Last, where a narrow terminal wraps it and not the words.
        "ID".into(),
    ]];
    for device in app_core::devices(&fleet, own, &std::collections::HashSet::new()) {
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
                .and_then(|trusted| app_core::day_words(trusted.paired_at_ms, now))
                .unwrap_or_else(|| "yes".to_owned()),
            DevicePlace::Ready if device.line == DeviceLine::NeedsPro => {
                format!("no: relayed connections need Pro, {}", upgrade_url())
            }
            // A machine's profiles share its name, so the id says which.
            DevicePlace::Ready if called.iter().filter(|other| *other == name).count() > 1 => {
                format!("no: {}", pair_command(&host(device.entry.host_id())))
            }
            DevicePlace::Ready => format!("no: {}", pair_command(name)),
            DevicePlace::Ignored => "no: ignored".to_owned(),
        };
        rows.push([
            device.name.clone(),
            app_core::device_words(&device),
            paired,
            host(device.entry.host_id()),
        ]);
    }
    if rows.len() <= 2 {
        return "No paired devices, and none found nearby or announced. `amux pair` shows a \
                code to scan here.\n"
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

/// Stops trusting a paired host, asking first unless forced, and has this
/// profile's other devices forget it too unless it is for this one `alone`.
pub async fn unpair(client: &client::Client, peer: &str, force: bool, alone: bool) -> Result<()> {
    let admin = client.admin();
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
    let own = admin.get_device_identity().await.map_err(crate::refused)?;
    let (hosts, _) = crate::verbs::inventory(client).await?;
    let fleet = fleet_of(hosts, Vec::new());
    let devices = app_core::devices(&fleet, &own.host_id, &std::collections::HashSet::new());
    let others = fleet
        .host(&entry.host_id)
        .filter(|_| !alone)
        .map(|host| app_core::unpair_others(&devices, host))
        .unwrap_or_default();
    if !force {
        if !std::io::stdin().is_terminal() {
            bail!("unpairing asks first; pass --force to unpair without asking");
        }
        let said = client.secrets().now().await.map_err(crate::refused)?;
        let secrets = app_core::secrets::once::only_it_opens(&said, &entry.host_id);
        let secrets = secrets.map(|only| format!(" {only}")).unwrap_or_default();
        let too = match others.as_slice() {
            [] => String::new(),
            others => format!(" {}", Others::Unpair.will(others)),
        };
        let answer = ask(&format!(
            "Stop trusting {} ({})? Its agents leave this fleet.{secrets}{too} [y/N] ",
            entry.name,
            host(&entry.host_id)
        ))?;
        if !matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes") {
            println!("Still paired.");
            return Ok(());
        }
    }
    let removed = admin
        .unpair(entry.host_id.clone(), !alone)
        .await
        .map_err(crate::refused)?;
    println!("Unpaired {} ({}).", removed.name, host(&removed.host_id));
    if force {
        say_others(Others::Unpair, &others);
    }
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

    /// A private key comes in several lines. Of anything else only the first
    /// would be kept, so it is refused.
    #[tokio::test]
    async fn a_pasted_key_is_one_line_or_a_whole_private_key() {
        let pasted = async |lines: &[&str]| {
            let (says, typed) = tokio::sync::mpsc::unbounded_channel();
            for line in lines {
                says.send((*line).to_owned()).unwrap();
            }
            drop(says);
            Typed(typed).pasted("").await
        };
        assert_eq!(pasted(&[" sk_1 "]).await.unwrap().unwrap(), "sk_1");
        let begins = "-----BEGIN PRIVATE KEY-----";
        let ends = "-----END PRIVATE KEY-----";
        assert_eq!(
            pasted(&[begins, "abc=", ends]).await.unwrap().unwrap(),
            format!("{begins}\nabc=\n{ends}\n")
        );
        assert_eq!(pasted(&[begins, "abc="]).await.unwrap(), None);
        assert!(pasted(&["{", "\"key\": 1", "}"]).await.is_err());
    }

    #[test]
    fn a_pair_target_is_an_address_a_link_an_ssh_destination_or_a_name() {
        assert_eq!(
            Target::parse("192.168.1.4:7420").unwrap(),
            Target::Addr("192.168.1.4:7420".parse().unwrap())
        );
        assert_eq!(
            Target::parse("https://amux.sh/p#abc").unwrap(),
            Target::Link("https://amux.sh/p#abc".into())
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
    fn a_server_just_added_says_that_it_can_run_sandboxes_until_it_does() {
        use wire::sandboxes_on_host::Standing;
        let says = |standing| {
            let here = wire::trusted::Reach::Here(wire::Here {});
            let mut host = HostEntry::trusted_host(vec![7; 32], "atlas", here);
            host.sandboxes = Some(wire::SandboxesOnHost {
                standing: Some(standing),
                ..Default::default()
            });
            can_run_sandboxes(&host, "atlas")
        };
        let said = says(Standing::Offered(wire::SandboxesOffered::default()));
        assert_eq!(
            said.as_deref(),
            Some(
                "atlas can run sandboxes too. To set it up, run this there: \
                 amux setup sandboxes"
            )
        );
        assert_eq!(says(Standing::Held(wire::SandboxesHeld::default())), None);
        assert_eq!(says(Standing::Cannot("It’s a container".into())), None);
    }

    /// A refusal reads as a sentence naming the device, and one only the
    /// relay reaches says what would pair it.
    #[test]
    fn a_pairing_refused_names_the_device_and_the_way_on() {
        let refusal = |reason: wire::pairing_error::Reason| {
            let error = node::status(
                wire::Error::new(wire::ErrorCode::PermissionDenied, "DECLINED").with_detail(
                    &wire::PairingError {
                        reason: reason as i32,
                        ..Default::default()
                    },
                ),
            );
            refused(error.into(), "studio").to_string()
        };
        assert_eq!(
            refusal(wire::pairing_error::Reason::Declined),
            "studio said no."
        );
        let pro = refusal(wire::pairing_error::Reason::NeedsPro);
        assert!(pro.contains("https://amux.sh/account"), "{pro}");
    }

    #[test]
    fn a_lasting_codes_secret_is_64_hex_digits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("secret");
        std::fs::write(&file, format!("{}\n", "0f".repeat(32))).unwrap();
        assert_eq!(read_secret(&file).unwrap(), [0x0f; 32]);
        for bad in ["", "0f", &"zz".repeat(32), &"é".repeat(32)] {
            std::fs::write(&file, bad).unwrap();
            let said = read_secret(&file).unwrap_err().to_string();
            assert!(said.contains("openssl rand -hex 32"), "{said}");
        }
    }

    fn paired(id: u8, name: &str, reach: wire::trusted::Reach) -> HostEntry {
        HostEntry::trusted_host(vec![id; 16], name, reach)
    }

    /// The table's line for the device `name`, without its id.
    fn row(hosts: Vec<HostEntry>, name: &str) -> String {
        let now: jiff::Zoned = "2026-12-12T12:00[UTC]".parse().unwrap();
        let mut hosts = hosts;
        hosts.push(paired(9, "here", wire::trusted::Reach::Here(wire::Here {})));
        let table = device_table(&[9; 16], hosts, &now);
        assert!(table.starts_with("DEVICE"), "{table}");
        table
            .lines()
            .find(|line| line.starts_with(name))
            .and_then(|line| line.rsplit_once("  "))
            .unwrap_or_else(|| panic!("no {name}:\n{table}"))
            .0
            .trim_end()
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
    fn two_devices_of_one_name_are_paired_by_id() {
        let named = |id: u8| HostEntry::candidate_host(vec![id; 16], "studio", Vec::new());
        let studio = row(vec![named(1), named(2)], "studio");
        assert!(
            studio.ends_with("no: amux pair 01010101-0101-0101-0101-010101010101")
                || studio.ends_with("no: amux pair 02020202-0202-0202-0202-020202020202"),
            "{studio}"
        );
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
