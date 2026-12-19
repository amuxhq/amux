use super::*;

/// A first prompt or a message in the kind's own input arm.
/// A first prompt for a create or a resume.
pub fn submission(id: &[u8], text: &str) -> wire::PromptSubmission {
    wire::PromptSubmission {
        input_id: id.to_vec(),
        prompt: Some(PromptInput {
            text: text.to_owned(),
            attachments: Vec::new(),
            experimental: Default::default(),
        }),
        ..Default::default()
    }
}

/// A message's 16-byte id, readable as `label` in what a host keeps: the
/// same label is the same message, which its recipient takes once.
pub fn message_id(label: &str) -> Vec<u8> {
    assert!(label.len() <= 16, "{label:?} is longer than an id");
    let mut id = label.as_bytes().to_vec();
    id.resize(16, b'.');
    id
}

pub fn prompt(kind: FakeKind, id: &[u8], text: &str) -> Input {
    let prompt = PromptInput {
        text: text.to_owned(),
        attachments: Vec::new(),
        experimental: Default::default(),
    };
    Input::new(
        id.to_vec(),
        match kind {
            FakeKind::Claude => wire::KindInput::Claude(ClaudeInput {
                of: Some(claude_input::Of::Prompt(prompt)),
            }),
            FakeKind::Codex => wire::KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::Prompt(prompt)),
            }),
        },
    )
}

/// Interrupts the running turn, in the kind's own input arm: what a
/// person's stop does, ending only the turn.
pub fn interrupt(kind: FakeKind, id: &[u8]) -> Input {
    Input::new(
        id.to_vec(),
        match kind {
            FakeKind::Claude => wire::KindInput::Claude(ClaudeInput {
                of: Some(claude_input::Of::Interrupt(Interrupt {})),
            }),
            FakeKind::Codex => wire::KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::Interrupt(Interrupt {})),
            }),
        },
    )
}

/// Delivers a queued prompt into the running turn, in the kind's own input
/// arm: a person's "send now", which makes the prompt a steer.
pub fn send_now(kind: FakeKind, id: &[u8], queued: &[u8]) -> Input {
    let now = SendQueuedNow {
        queued_input_id: queued.to_vec(),
    };
    Input::new(
        id.to_vec(),
        match kind {
            FakeKind::Claude => wire::KindInput::Claude(ClaudeInput {
                of: Some(claude_input::Of::SendNow(now)),
            }),
            FakeKind::Codex => wire::KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::SendNow(now)),
            }),
        },
    )
}

/// Withdraws a queued prompt, in the kind's own input arm.
pub fn withdraw(kind: FakeKind, id: &[u8], queued: &[u8]) -> Input {
    let withdraw = WithdrawQueued {
        queued_input_id: queued.to_vec(),
    };
    Input::new(
        id.to_vec(),
        match kind {
            FakeKind::Claude => wire::KindInput::Claude(ClaudeInput {
                of: Some(claude_input::Of::Withdraw(withdraw)),
            }),
            FakeKind::Codex => wire::KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::Withdraw(withdraw)),
            }),
        },
    )
}

/// Kills every agent process whose directory is in one of the agents
/// folders `agents` ([`agent_dirs`]), found by the lock it holds
/// ([`agent_dir::lock_holder`]), and waits until each has exited and every
/// lock is free. On every OS, and whether or not the agent's daemon still
/// runs: an agent of a host that was down at the end has no daemon to stop
/// it.
pub(super) async fn kill_agents_in(agents: &[PathBuf]) -> Result<(), NetError> {
    let dirs = agent_dirs(agents);
    let mut killed = Vec::new();
    observe::until("the killed agents to release their locks", || {
        let held = kill_holders(&dirs, &mut killed);
        async move {
            held.is_empty()
                .then_some(())
                .ok_or_else(|| format!("locks still held: {held:?}"))
        }
    })
    .await?;
    for process in killed {
        tokio::time::timeout(PATIENCE, process.exited())
            .await
            .map_err(|_| Stuck::Deadline {
                what: format!("killed agent {} to exit", process.pid()),
                waited: PATIENCE,
                seen: "it still runs, its lock released".to_owned(),
            })??;
    }
    Ok(())
}

/// Kills the holder of each of `dirs`' locks, keeping each killed process
/// in `killed`, and answers the directories still held: a killed holder
/// until the kernel lets go of its lock, and a holder not yet confirmed
/// ([`agent_dir::Holder::Unconfirmed`]): an agent a moment into its start,
/// which a later look names and kills.
pub(super) fn kill_holders(
    dirs: &[PathBuf],
    killed: &mut Vec<os::process::ProcessRef>,
) -> Vec<String> {
    let mut held = Vec::new();
    for dir in dirs {
        match agent_dir::lock_holder(dir) {
            Ok(agent_dir::Holder::Free) => {}
            Ok(agent_dir::Holder::Process(process)) => {
                let _ = process.kill();
                held.push(format!("{} (pid {})", dir.display(), process.pid()));
                killed.push(process);
            }
            Ok(holder) => held.push(format!("{} ({holder:?})", dir.display())),
            Err(error) => held.push(format!("{} ({error})", dir.display())),
        }
    }
    held
}

/// The agents folders of the installation in `data_dir`: `agents/` in each
/// of its profiles' folders.
pub(super) fn agents_folders(data_dir: &Path) -> Vec<PathBuf> {
    real_dirs(&data_dir.join(node::PROFILES))
        .into_iter()
        .map(|profile| profile.join(node::AGENTS))
        .collect()
}

/// The agent directories of the net whose root is `root`, found from its
/// files alone, as `testnet ctl down` finds them once the net's process is
/// gone: each host's installation is the [`DATA`] folder of a folder in the
/// root, and its agents are where [`Net::shutdown`] ends them
/// ([`agents_folders`], [`agent_dirs`]), following no link. Another
/// installation kept anywhere else in the net's files, such as in a
/// workspace, is not the net's.
pub fn agent_dirs_of_net(root: &Path) -> Vec<PathBuf> {
    let agents: Vec<PathBuf> = real_dirs(root)
        .iter()
        .flat_map(|host| agents_folders(&host.join(DATA)))
        .collect();
    agent_dirs(&agents)
}

/// The agent directories in the agents folders `agents`: each entry that
/// holds a lock file.
///
/// Nothing here follows a link. A folder that is a symbolic link or (on
/// Windows) a junction, whether an agents folder or an entry in one, may
/// lead to another installation, whose agents are not the net's to end, so
/// it is skipped; so is everything outside the agents folders, such as a
/// workspace, which may hold such a link.
pub(super) fn agent_dirs(agents: &[PathBuf]) -> Vec<PathBuf> {
    agents
        .iter()
        .flat_map(|folder| real_dirs(folder))
        .filter(|dir| dir.join(agent_dir::LOCK).exists())
        .collect()
}

/// The folders in `dir`, itself a folder and not a link to one, that are
/// folders themselves: a link (a symbolic link, or a junction on Windows,
/// both of which `symlink_metadata` and `DirEntry::file_type` see as one
/// rather than following) is left out.
pub(super) fn real_dirs(dir: &Path) -> Vec<PathBuf> {
    if !std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir()) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

/// Runs git in `dir` for `host`'s setup.
pub(super) fn git(host: &str, dir: &Path, args: &[&str]) -> Result<String, NetError> {
    // Named here, so a machine with no git identity commits too.
    let ran = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=testnet",
            "-c",
            "user.email=testnet@localhost",
        ])
        .args(args)
        .current_dir(dir)
        .output()?;
    if ran.status.success() {
        Ok(String::from_utf8_lossy(&ran.stdout).trim().to_owned())
    } else {
        Err(NetError::Host {
            host: host.to_owned(),
            error: format!(
                "git {} in {} failed: {}",
                args.join(" "),
                dir.display(),
                String::from_utf8_lossy(&ran.stderr).trim()
            ),
        })
    }
}

/// Puts an agent's start folder on `branch`: a new repository there, or
/// one another agent's declaration made, which must be on the same branch.
pub(super) fn on_branch(host: &str, dir: &Path, branch: &str) -> Result<(), NetError> {
    if !dir.join(".git").exists() {
        git(host, dir, &["init", "--quiet", "--initial-branch", branch])?;
        return Ok(());
    }
    let current = git(host, dir, &["symbolic-ref", "--short", "HEAD"])?;
    if current != branch {
        return Err(NetError::Host {
            host: host.to_owned(),
            error: format!("{} is on branch {current}, not {branch}", dir.display()),
        });
    }
    Ok(())
}

/// The kind an agent is created as, with its provider settings: its
/// declared permission, nothing else.
/// Reads a client's server stream into an observer's channel, until the
/// stream ends or fails or the observer is dropped.
pub(super) fn forward_events<T: Send + 'static>(
    mut stream: client::EventStream<T>,
) -> (mpsc::UnboundedReceiver<T>, tokio::task::JoinHandle<()>) {
    use futures_util::StreamExt as _;
    let (sender, incoming) = mpsc::unbounded_channel();
    let reader = tokio::spawn(async move {
        while let Some(Ok(event)) = stream.next().await {
            if sender.send(event).is_err() {
                return;
            }
        }
    });
    (incoming, reader)
}

/// The program, kind and settings a person's create asks for.
pub(super) fn create_config(decl: &AgentDecl, provider: Provider) -> CreateAgentRequest {
    // A real Claude starts asking, as a person's own default on a real
    // host has it: left unset, Claude would take the operator's own
    // default permission mode from outside the agent's settings.
    let permission = decl.permission.clone().or_else(|| {
        (provider == Provider::Real && decl.kind != FakeKind::Codex).then(|| "default".to_owned())
    });
    // A real provider starts on its small model unless told otherwise, as
    // a person's own defaults on a real host do: the provider's own default
    // is a large model, and every agent a test makes would run on it. A
    // fake plays its script's model and ignores this.
    let model = decl.model.clone().or_else(|| {
        (provider == Provider::Real).then(|| match decl.kind {
            FakeKind::Codex => SMALL_CODEX.to_owned(),
            FakeKind::Claude => SMALL_CLAUDE.to_owned(),
        })
    });
    let program = match decl.kind {
        FakeKind::Codex => wire::agents::CODEX,
        FakeKind::Claude => wire::agents::CLAUDE,
    };
    let mode = decl.mode.clone();
    CreateAgentRequest {
        provider: program.to_owned(),
        settings: Some(wire::AgentSettings {
            model,
            permission,
            mode,
            ..wire::AgentSettings::default()
        }),
        ..CreateAgentRequest::default()
    }
}

/// The directory an agent starts in: its host's work directory, a folder
/// below it named relatively (made when missing), or a rooted path as it
/// is (`/tmp` too, which has no drive on Windows: joined to the work
/// directory it would be the drive's `\tmp`, made outside the net).
pub(super) fn work_dir(work: &Path, cwd: Option<&str>) -> Result<String, NetError> {
    let Some(cwd) = cwd else {
        return Ok(work.to_string_lossy().into_owned());
    };
    if cwd.is_empty() || Path::new(cwd).has_root() {
        return Ok(cwd.to_owned());
    }
    let dir = work.join(cwd);
    std::fs::create_dir_all(&dir)?;
    Ok(dir.to_string_lossy().into_owned())
}

/// An input id as a failure message shows it.
/// The name a configured agent's script and input log go by in the net's
/// `scripts/`: `<host>.<id>.agent`.
pub fn configured_script(host: &str, id: &str) -> String {
    format!("{host}.{id}.agent")
}

/// A host's installation config `text` with the settings in `added`, both
/// TOML, laid over it: a table in both is merged key by key, and any other
/// value in `added` replaces the one in `text`.
pub fn with_settings(text: &str, added: &str) -> Result<String, String> {
    fn lay(over: toml::Table, into: &mut toml::Table) {
        for (key, value) in over {
            match (value, into.get_mut(&key)) {
                (toml::Value::Table(over), Some(toml::Value::Table(into))) => lay(over, into),
                (value, _) => {
                    into.insert(key, value);
                }
            }
        }
    }
    let mut config: toml::Table = text
        .parse()
        .map_err(|error| format!("the config: {error}"))?;
    let added: toml::Table = added
        .parse()
        .map_err(|error| format!("the settings: {error}"))?;
    lay(added, &mut config);
    toml::to_string(&config).map_err(|error| error.to_string())
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The loopback address a host's socket binds to: IPv6's for a host bound
/// IPv6 only, IPv4's otherwise.
pub(super) fn loopback(decl: &HostDecl) -> std::net::IpAddr {
    if decl.ipv6_only {
        std::net::Ipv6Addr::LOCALHOST.into()
    } else {
        std::net::Ipv4Addr::LOCALHOST.into()
    }
}

/// Whether a host offers `program`, read from its config: an agent the
/// config adds, or a built-in whose id the config declares, as a topology
/// does to play its own script under a built-in's id. A built-in the config
/// leaves alone is whatever this machine has installed, which a net does
/// not run from here.
pub(super) fn offered_from_config(
    program: &node::agents::AgentProgram,
    declared: &BTreeSet<String>,
) -> bool {
    !program.built_in || declared.contains(&program.id)
}
