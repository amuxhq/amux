//! `amux sandbox`, and `amux new --sandbox`: what sandboxes run on, which
//! there are, and an agent started in one of its own.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use app_core::new_agent::{clones, runs_in_sandboxes};
use app_core::sandboxes::ProviderKind;
use app_core::sandboxes::once::{self, Counted, repository_name};
use client::Client;
use futures_util::StreamExt as _;
use uuid::Uuid;
use wire::connect_sandbox_provider_request::Step;
use wire::connect_sandbox_provider_response::Event;
use wire::list_start_points_request::Of;
use wire::start_from::At;
use wire::{ErrorCode, SetUpStanding, StartFrom, SubscribeSandboxesResponse};

use crate::pairing::{Typed, fleet_of};
use crate::verbs::Create;

/// How long GitHub is asked who wrote a pull request. Past it the person is
/// asked instead.
const ASKING: Duration = Duration::from_secs(20);

/// Everything about sandboxes now, and the devices beside them.
async fn now(client: &Client) -> Result<(SubscribeSandboxesResponse, ui_state::FleetState)> {
    let said = client.sandboxes().now().await.map_err(crate::refused)?;
    let said = said.context("this amux doesn't run sandboxes")?;
    let (hosts, _) = crate::verbs::inventory(client).await?;
    Ok((said, fleet_of(hosts)))
}

/// `amux sandbox connect`: an account, opened with a key the person makes, or
/// a paired server of their own.
pub async fn connect(client: &Client, to: &str) -> Result<()> {
    let (first, name) = match ProviderKind::typed(to) {
        Some(kind) => (Step::Kind(kind.wire() as i32), kind.name().to_owned()),
        None => {
            let host = client.inventory().resolve_host(to).await.ok();
            let host = host.filter(|host| host.trusted().is_some() && !host.is_sandbox());
            let host = host.with_context(|| {
                format!("{to} is not boat, sprites, e2b or a device paired with this one")
            })?;
            let name = host.name().to_owned();
            (Step::ServerHostId(host.host_id().to_vec()), name)
        }
    };
    let server = matches!(first, Step::ServerHostId(_));
    let (keys, sent) = tokio::sync::mpsc::unbounded_channel();
    let sandboxes = client.sandboxes();
    let mut events = sandboxes
        .connect(first, sent)
        .await
        .map_err(crate::refused)?;
    let mut typed = Typed::new();
    let provider = loop {
        match events
            .next()
            .await
            .context("the daemon stopped")?
            .map_err(crate::refused)?
        {
            Event::ProviderId(id) => break id,
            Event::Refused(words) if server => bail!("{words}"),
            Event::Refused(words) => eprintln!("{}", once::key_refused(&words)),
            Event::KeyPage(page) => println!("Make a key for amux here:\n  {page}\n"),
        }
        let key = loop {
            match typed.secret("Paste it:").await? {
                Some(key) if key.is_empty() => {}
                key => break key,
            }
        };
        let _ = keys.send(key.with_context(|| format!("{name} was not connected"))?);
    };
    let said = sandboxes.now().await.map_err(crate::refused)?;
    let mut held = said.into_iter().flat_map(|said| said.providers);
    let label = held
        .find(|at| at.provider_id == provider)
        .map(|at| at.label);
    match label.filter(|label| !server && !label.is_empty()) {
        Some(label) => println!("✓ Connected as {label}"),
        None => println!("✓ Connected to {name}"),
    }
    Ok(())
}

/// `amux sandbox list`: how many each repository has, and where.
pub async fn list(client: &Client) -> Result<()> {
    let (said, fleet) = now(client).await?;
    let counted = once::counted(&said, Some(&fleet));
    if !counted.is_empty() {
        print!("{}", table(&counted));
        return Ok(());
    }
    match &once::provider_names(&said, Some(&fleet))[..] {
        [] => println!(
            "No sandboxes, and nothing to run them on yet. `amux sandbox connect boat` connects \
             an account."
        ),
        names => println!("No sandboxes yet. New ones run on {}.", names.join(" or ")),
    }
    Ok(())
}

fn table(counted: &[Counted]) -> String {
    let name = |address: &str| {
        let name = repository_name(address);
        let mut others = counted.iter().map(|row| &row.repository[..]);
        match others.any(|other| other != address && repository_name(other) == name) {
            // Two of one name are told apart by whose they are.
            true => address.split_once('/').map_or(address, |(_, rest)| rest),
            false if name.is_empty() => "no repository",
            false => name,
        }
        .to_owned()
    };
    let rows: Vec<[String; 4]> = (counted.iter())
        .map(|row| {
            [
                name(&row.repository),
                format!("{} awake", row.awake),
                format!("{} asleep", row.asleep),
                row.on.clone(),
            ]
        })
        .collect();
    let width = |column: usize| rows.iter().map(|row| row[column].chars().count()).max();
    let widths = [0, 1, 2].map(|column| width(column).unwrap_or(0));
    let mut out = String::new();
    for [repository, awake, asleep, on] in &rows {
        let [first, second, third] = widths;
        out.push_str(&format!(
            "{repository:first$}   {awake:>second$}   {asleep:>third$}   {on}\n"
        ));
    }
    out
}

/// What the person called one of the connected providers with `--on`: its
/// name as amux writes it, the word `amux sandbox connect` takes, or a
/// server's name.
fn named<'a>(said: &'a SubscribeSandboxesResponse, names: &[String], on: &str) -> Result<&'a [u8]> {
    let kind = ProviderKind::typed(on).map(ProviderKind::wire);
    let named = |name: &str| name.eq_ignore_ascii_case(on);
    let mut found = (said.providers.iter().zip(names))
        .filter(|(at, name)| named(name) || kind == Some(at.kind()))
        .map(|(at, _)| &at.provider_id[..]);
    match (found.next(), found.next()) {
        (Some(id), None) => Ok(id),
        (Some(_), Some(_)) => Err(anyhow!(
            "more than one is called {on}: say which of {}",
            names.join(", ")
        )),
        (None, _) => Err(anyhow!(
            "{on} is not connected; sandboxes here run on {}",
            names.join(" or ")
        )),
    }
}

/// `amux new --sandbox`: an agent in a sandbox of its own, of the repository
/// the folder is a checkout of.
pub async fn start(
    client: &Client,
    host: &[u8],
    create: Create,
    from: Option<StartFrom>,
    on: Option<&str>,
) -> Result<()> {
    let program = create.agent.provider().to_owned();
    if !runs_in_sandboxes(&program) {
        bail!(
            "sandboxes run Claude and Codex, not {}",
            wire::agents::name_or_id(&program)
        );
    }
    let repository = repository(&create.folder()?).await?;
    let settings = create.settings(client, host).await?;
    let (said, fleet) = now(client).await?;
    let names = once::provider_names(&said, Some(&fleet));
    let provider = match (on, &said.providers[..]) {
        (_, []) => bail!(
            "nothing to run sandboxes on yet; `amux sandbox connect boat` connects an account"
        ),
        (Some(on), _) => Some(named(&said, &names, on)?),
        (None, [only]) => Some(&only.provider_id[..]),
        // The daemon knows which this repository used last.
        (None, _) => None,
    };
    if let Some(why) = once::held_up(&said, Some(&fleet), provider, &program) {
        bail!("{why} Put it right in Sandboxes, in any amux app.");
    }
    let of = Of::Repository(repository.clone());
    check(client, host, of, from.as_ref()).await?;

    let sandbox = Uuid::new_v4().as_bytes().to_vec();
    let mut agent = create.request(settings);
    // Where it works there is the sandbox's to say.
    agent.folder.clear();
    let id = agent.agent_id.clone();
    let task = wire::StartTaskRequest {
        sandbox_id: sandbox.clone(),
        provider_id: provider.map(<[u8]>::to_vec).unwrap_or_default(),
        repository: repository.clone(),
        start_from: from,
        agent: Some(agent),
        ..wire::StartTaskRequest::default()
    };
    client.sandboxes().start(task).await.map_err(|error| {
        match provider.is_none() && error.code() == Some(ErrorCode::FailedPrecondition) {
            true => anyhow!("say where it runs with --on: {}", names.join(" or ")),
            false => crate::refused(error),
        }
    })?;

    let (hosts, agents) = crate::verbs::inventory(client).await?;
    let agent = agents.iter().find(|agent| agent.agent_id == id);
    let agent = agent.map_or("Your agent", |agent| &agent.name);
    let on = hosts.iter().find(|host| host.host_id() == sandbox);
    let on = on.map(|host| host.name()).filter(|name| !name.is_empty());
    let on = on.map(|name| format!(", on {name}")).unwrap_or_default();
    let shop = repository_name(&repository);
    println!("✓ {agent} is starting in {shop}{on}");
    let held = said.repositories.iter().find(|at| at.address == repository);
    match held.map_or(SetUpStanding::Unspecified, |at| at.set_up_standing()) {
        SetUpStanding::Ready | SetUpStanding::Failed => {}
        SetUpStanding::Unspecified | SetUpStanding::Working => println!(
            "  {shop} isn't set up for sandboxes yet, so amux does that first. {agent} starts \
             when it's done."
        ),
    }
    Ok(())
}

/// The repository the folder is a checkout of, as a sandbox clones it.
async fn repository(folder: &Path) -> Result<String> {
    let at = folder.to_owned();
    let origin = tokio::task::spawn_blocking(move || git_facts::origin(&at)).await?;
    origin.filter(|origin| clones(origin)).with_context(|| {
        format!(
            "{} is not in a repository with an origin a sandbox can clone",
            folder.display()
        )
    })
}

/// What the person is told or asked about where the work starts. A sandbox
/// clones from `origin`, and what a stranger wrote is run beside the
/// person's sign-ins, so it is run only on their word. Nobody to ask is a no.
pub async fn check(client: &Client, host: &[u8], of: Of, from: Option<&StartFrom>) -> Result<()> {
    let sandbox = matches!(of, Of::Repository(_));
    let at = match from.and_then(|from| from.at.as_ref()) {
        Some(at @ At::PullRequest(_)) => at,
        Some(at @ At::Branch(_)) if sandbox => at,
        _ => return Ok(()),
    };
    let host = client.host(host);
    let mut listed = None;
    let _ = tokio::time::timeout(ASKING, async {
        let mut said = host.start_points(of).await.ok()?;
        while let Ok(Some(more)) = said.message().await {
            listed = Some(more);
        }
        Some(())
    })
    .await;
    match at {
        At::Branch(name) => {
            let mut branches = listed.iter().flat_map(|listed| &listed.branches);
            let Some(branch) = branches.find(|at| at.name == *name) else {
                return Ok(());
            };
            if branch.only_here {
                bail!("{name} is only on this device: push it, so the sandbox can clone it");
            }
            match branch.unpushed_commits {
                0 => {}
                1 => println!("1 commit on {name} isn't pushed: the sandbox starts without it."),
                count => println!(
                    "{count} commits on {name} aren't pushed: the sandbox starts without them."
                ),
            }
        }
        At::PullRequest(number) => {
            let mut pulls = listed.iter().flat_map(|listed| &listed.pull_requests);
            let listed = pulls.find(|at| at.number == *number);
            if listed.is_some_and(|at| !at.from_outside) {
                return Ok(());
            }
            let asks = once::from_outside(*number, listed.is_some(), sandbox);
            if !Typed::new().yes(&format!("{asks} Start it?")).await? {
                bail!("not started");
            }
        }
        At::DefaultBranch(_) => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use wire::{
        ProgramSignInStatus, SandboxPower, SandboxProviderKind, SandboxProviderStatus,
        SandboxStatus, SandboxTrouble,
    };

    use super::*;

    fn provider(id: u8, kind: SandboxProviderKind, label: &str) -> SandboxProviderStatus {
        SandboxProviderStatus {
            provider_id: vec![id],
            kind: kind as i32,
            label: label.to_owned(),
            ..SandboxProviderStatus::default()
        }
    }

    fn sandbox(repository: &str, provider: u8, power: SandboxPower) -> SandboxStatus {
        SandboxStatus {
            repository: repository.to_owned(),
            provider_id: vec![provider],
            power: power as i32,
            ..SandboxStatus::default()
        }
    }

    fn said() -> SubscribeSandboxesResponse {
        SubscribeSandboxesResponse {
            providers: vec![
                provider(1, SandboxProviderKind::Boat, "ada@example.com"),
                provider(2, SandboxProviderKind::E2b, "acme"),
                provider(3, SandboxProviderKind::Server, "nova"),
            ],
            sign_ins: vec![ProgramSignInStatus {
                program: "claude".to_owned(),
                works: true,
                ..ProgramSignInStatus::default()
            }],
            ..SubscribeSandboxesResponse::default()
        }
    }

    #[test]
    fn the_list_has_a_line_for_each_repository_on_each_provider() {
        use SandboxPower::{Asleep, Awake, Gone, Starting};
        let mut said = said();
        let shop = "github.com/acme/shop";
        said.sandboxes = [Awake, Starting, Gone]
            .map(|power| sandbox(shop, 1, power))
            .into_iter()
            .chain((0..11).map(|_| sandbox(shop, 1, Asleep)))
            .chain([
                sandbox(shop, 3, Asleep),
                sandbox("github.com/acme/api", 3, Awake),
                sandbox("github.com/ada/api", 2, Awake),
                sandbox("github.com/acme/web", 2, Gone),
            ])
            .collect();
        assert_eq!(
            table(&once::counted(&said, None)),
            "acme/api   1 awake    0 asleep   nova\n\
             ada/api    1 awake    0 asleep   E2B\n\
             shop       2 awake   11 asleep   boat\n\
             shop       0 awake    1 asleep   nova\n"
        );
    }

    #[test]
    fn a_provider_is_named_as_it_is_shown_or_as_it_was_connected() {
        let mut said = said();
        let on = |said: &SubscribeSandboxesResponse, word: &str| {
            let names = once::provider_names(said, None);
            named(said, &names, word)
                .map(<[u8]>::to_vec)
                .map_err(|error| error.to_string())
        };
        assert_eq!(on(&said, "boat"), Ok(vec![1]));
        assert_eq!(on(&said, "e2b"), Ok(vec![2]));
        assert_eq!(on(&said, "Nova"), Ok(vec![3]));
        assert_eq!(
            on(&said, "sprites"),
            Err("sprites is not connected; sandboxes here run on boat or E2B or nova".to_owned())
        );
        // Two accounts with one company: each by its account.
        (said.providers).push(provider(4, SandboxProviderKind::Boat, "work@example.com"));
        assert!(on(&said, "boat").unwrap_err().starts_with("more than one"));
        assert_eq!(on(&said, "boat (work@example.com)"), Ok(vec![4]));
    }

    #[test]
    fn what_a_person_must_do_first_is_said_before_a_sandbox_is_asked_for() {
        let mut said = said();
        let why = |said: &SubscribeSandboxesResponse, program| {
            once::held_up(said, None, Some(&[1]), program)
        };
        assert_eq!(why(&said, "claude"), None);
        assert_eq!(
            why(&said, "codex").as_deref(),
            Some("Sandboxes aren’t signed in to Codex yet.")
        );
        said.providers[0].trouble = SandboxTrouble::Busy as i32;
        assert_eq!(why(&said, "claude"), None, "it passes by itself");
        said.providers[0].trouble = SandboxTrouble::SignIn as i32;
        assert!(why(&said, "claude").unwrap().contains("boat"));
        // Not known which it runs on: only the sign-in can be told.
        assert_eq!(once::held_up(&said, None, None, "claude"), None);
    }
}
