use super::*;

impl Net {
    // --- agents ------------------------------------------------------------

    /// Spawns an agent on its host: a real `amux agent` process whose
    /// provider is the fake of its kind playing its script, or the real one
    /// when the agent or its host asks for it. Relative wait paths in the
    /// script name files in [`Net::gates`].
    pub async fn spawn(&mut self, decl: AgentDecl) -> Result<wire::Agent, NetError> {
        if self.agents.contains_key(&decl.name) {
            return Err(NetError::AgentExists(decl.name));
        }
        if decl.journal.is_some() {
            return Err(NetError::Unsupported(
                "a recorded journal on a real net, whose agents' providers write their own",
            ));
        }
        let host = self.host(&decl.host)?.clone();
        decl.check_branch()?;
        let cwd = match &decl.repository {
            Some(repository) => host
                .work
                .with_file_name(REPOSITORIES)
                .join(repository)
                .to_string_lossy()
                .into_owned(),
            None => work_dir(&host.work, decl.cwd.as_deref())?,
        };
        if let Some(branch) = &decl.branch {
            on_branch(&decl.host, Path::new(&cwd), branch)?;
        }
        // No client names a parent: only an agent that calls is one. A
        // declared child is asked of its parent's agent process, as the
        // parent's own spawn tool asks.
        if let Some(parent) = decl.parent.clone() {
            let agent = self.asked_of(&parent, decl.clone(), cwd).await?;
            self.topology.agents.push(decl);
            return Ok(agent);
        }
        let provider = self.provider_of(&decl)?;
        let script = self.write_script(&decl.name, decl.script.clone().unwrap_or_default())?;
        let id = Uuid::new_v4();
        providers::choose(&self.choices(), id, provider, decl.kind, &script)?;
        let request = wire::CreateAgentRequest {
            agent_id: id.as_bytes().to_vec(),
            name: Some(decl.name.clone()),
            folder: cwd,
            initial_prompt: decl
                .prompt
                .as_deref()
                .map(|text| submission(b"testnet-first", text)),
            ..create_config(&decl, provider)
        };
        let person = self.person(&decl.host).await?;
        let launching = self.launching(&host, Some((decl.kind, &script, provider)))?;
        let created = person
            .host(host.host_id.as_bytes())
            .agents()
            .create(request)
            .await;
        self.launched(&host, launching);
        let agent = created?;
        self.agents.insert(
            decl.name.clone(),
            NetAgent {
                name: decl.name.clone(),
                host: host.name.clone(),
                host_id: host.host_id,
                id,
                kind: decl.kind,
                provider,
            },
        );
        self.topology.agents.push(decl);
        Ok(agent)
    }

    /// Sets the launch an in-process host starts its next agent process
    /// with, and answers its runtime for [`Net::launched`] to set the
    /// usual one back once the call that starts it returns. A process host
    /// launches as its own config says.
    pub(super) fn launching(
        &self,
        host: &HostInfo,
        agent: Option<(FakeKind, &Path, Provider)>,
    ) -> Result<Option<Arc<ProfileRuntime>>, NetError> {
        if self.process(&host.name)?.is_some() {
            return Ok(None);
        }
        let runtime = self.runtime(&host.name)?;
        runtime.set_launch(self.launch(host, agent));
        Ok(Some(runtime))
    }

    pub(super) fn launched(&self, host: &HostInfo, runtime: Option<Arc<ProfileRuntime>>) {
        if let Some(runtime) = runtime {
            runtime.set_launch(self.launch(host, None));
        }
    }

    /// The provider an agent runs: its own choice, else its host's; a real
    /// one needs the real tools found and the host's commands able to run
    /// them.
    pub(super) fn provider_of(&mut self, decl: &AgentDecl) -> Result<Provider, NetError> {
        let host = self
            .hosts
            .get(&decl.host)
            .ok_or_else(|| NetError::NoHost(decl.host.clone()))?;
        let provider = decl.provider.unwrap_or(host.decl.provider);
        if provider == Provider::Real {
            self.ensure_real(&decl.host)?;
        }
        Ok(provider)
    }

    /// Where the agents' provider choices are recorded for the hosts'
    /// commands to read.
    pub(super) fn choices(&self) -> PathBuf {
        self.root.path().join("choices")
    }

    /// The real providers, found once, and `host`'s commands rewritten to
    /// reach them if they were written without.
    pub(super) fn ensure_real(&mut self, host: &str) -> Result<(), NetError> {
        if self.real.is_none() {
            let found = RealTools::find(self.binaries.dir()).map_err(|error| NetError::Host {
                host: host.to_owned(),
                error,
            })?;
            self.real = Some(found);
        }
        let has_real = self.hosts[host].dir.join("codex-home").exists();
        if !has_real {
            let commands = self.write_commands(host)?;
            self.hosts.get_mut(host).expect("the host").commands = commands;
        }
        Ok(())
    }

    /// The built-in ACP agents this machine has installed, which a real
    /// host offers beside the fake one: each runs through the ACP recording
    /// probe, so what amux wrote to it and read back is kept under the
    /// host's recordings, by agent id. An agent not on this process's PATH
    /// is left out, as a daemon leaves out one it cannot find; without the
    /// probe built, none is offered.
    pub(super) fn machine_agents(&self, host: &str) -> Vec<node::agents::AgentProgram> {
        let probe = self
            .binaries
            .dir()
            .join(format!("acp-probe{}", std::env::consts::EXE_SUFFIX));
        if !probe.is_file() {
            tracing::warn!(%host, "acp-probe is not built; the real host offers no built-in ACP agents");
            return Vec::new();
        }
        let (built_ins, _) = node::agents::programs(&[]);
        built_ins
            .into_iter()
            .filter_map(|program| {
                // Looked up as a daemon looks it up: runnable, and an
                // absolute path, as the probe starts it from elsewhere.
                let real = program.find(&HashMap::new())?;
                let mut args = vec!["--".to_owned(), real.to_string_lossy().into_owned()];
                args.extend(program.args.iter().cloned());
                let capture = self.recordings.join(host).join(&program.id);
                let mut env = BTreeMap::from([(
                    "ACP_CAPTURE_DIR".to_owned(),
                    capture.to_string_lossy().into_owned(),
                )]);
                if program.id == "opencode" {
                    // OpenCode's own default runs commands and edits without
                    // asking; a net's agents ask, as its Claude does. The
                    // variable is merged over OpenCode's config files for
                    // this process only, leaving them as they are.
                    env.insert(
                        "OPENCODE_CONFIG_CONTENT".to_owned(),
                        r#"{"permission":{"bash":"ask","edit":"ask"}}"#.to_owned(),
                    );
                }
                Some(node::agents::AgentProgram {
                    command: probe.to_string_lossy().into_owned(),
                    args,
                    env,
                    ..program
                })
            })
            .collect()
    }

    pub(super) fn write_commands(&self, host: &str) -> Result<Commands, NetError> {
        let own = &self.hosts[host];
        let host_script = own.decl.script.is_some().then(|| {
            self.root
                .path()
                .join("scripts")
                .join(format!("{host}.host.json"))
        });
        providers::write(&providers::Wrappers {
            host,
            dir: &own.dir,
            default: own.decl.provider,
            choices: &self.choices(),
            recordings: &self.recordings.join(host),
            real: self.real.as_ref(),
            fakes: self.binaries.dir(),
            host_script: host_script.as_deref(),
        })
        .map_err(|error| NetError::Host {
            host: host.to_owned(),
            error,
        })
    }

    /// Waits until `name` has come to rest on its host: idle or needing
    /// the person, with nothing queued, so a creation prompt's turn has
    /// run. The fleet lists agents of one standing most recently active
    /// first, so starting each once the one before has settled fixes the
    /// order they are listed in.
    pub async fn settle(&self, name: &str) -> Result<(), NetError> {
        let patience = self.patience_for(self.agent(name)?);
        self.settle_within(name, patience).await
    }

    /// [`Net::settle`] with its own deadline.
    pub async fn settle_within(&self, name: &str, patience: Duration) -> Result<(), NetError> {
        let host = self.agent(name)?.host.clone();
        let mut session = self.observe(&host, name, 0).await?;
        session
            .observe_until(
                |events| {
                    let newest = events.iter().rev().find_map(|event| match &event.of {
                        Some(wire::session_event::Of::Snapshot(snapshot)) => Some(snapshot),
                        _ => None,
                    });
                    observe::caught_up(events)
                        && newest.is_some_and(|snapshot| {
                            snapshot.queue.is_empty()
                                && matches!(
                                    snapshot.phase(),
                                    wire::Phase::Idle | wire::Phase::NeedsYou
                                )
                        })
                },
                patience,
            )
            .await?;
        Ok(())
    }

    /// Starts an exited agent's next incarnation on the same script.
    pub async fn resume(
        &mut self,
        name: &str,
        text: Option<&str>,
    ) -> Result<wire::Agent, NetError> {
        let agent = self.agent(name)?.clone();
        let host = self.host(&agent.host)?.clone();
        let script = self
            .root
            .path()
            .join("scripts")
            .join(format!("{name}.json"));
        let submission = text.map(|text| wire::PromptSubmission {
            input_id: Uuid::new_v4().as_bytes().to_vec(),
            prompt: Some(PromptInput {
                text: text.to_owned(),
                attachments: Vec::new(),
                experimental: Default::default(),
            }),
            ..Default::default()
        });
        let person = self.person(&agent.host).await?;
        let launching = self.launching(&host, Some((agent.kind, &script, agent.provider)))?;
        let resumed = person.agent(&agent).resume(submission).await;
        self.launched(&host, launching);
        Ok(resumed?)
    }

    /// Sends the agent a prompt through its own host.
    pub async fn send(&self, name: &str, text: &str) -> Result<wire::SendInputResponse, NetError> {
        let kind = self.agent(name)?.kind;
        self.input(name, prompt(kind, Uuid::new_v4().as_bytes(), text))
            .await
    }

    /// Sends the agent any input through its own host, as a person there
    /// does: an answer, a withdrawal, an interrupt.
    pub async fn input(
        &self,
        name: &str,
        input: Input,
    ) -> Result<wire::SendInputResponse, NetError> {
        let agent = self.agent(name)?;
        Ok(self
            .person(&agent.host)
            .await?
            .agent(agent)
            .send_input(input)
            .await?)
    }

    /// Settles the agent on its own host, as a person does there: it exits
    /// and can be resumed.
    pub async fn close_agent(&self, name: &str) -> Result<Ack, NetError> {
        let agent = self.agent(name)?;
        self.person(&agent.host)
            .await?
            .agent(agent)
            .set_filing(wire::Filing::Closed)
            .await?;
        Ok(self.ack(format!("{name} settled")))
    }

    /// What `name` offers now, as a person on `host` fetches it: the blob
    /// its newest snapshot there names, read through GetBlob, which goes to
    /// the agent's own host when this one holds no copy. With the hash it
    /// was fetched by.
    pub async fn catalogue(
        &self,
        host: &str,
        name: &str,
    ) -> Result<(Vec<u8>, wire::Catalogue), NetError> {
        use futures_util::StreamExt as _;
        use prost::Message as _;
        let id = self.agent(name)?.id;
        let sessions = self.person(host).await?.sessions();
        let mut subscription = sessions.subscribe(id.as_bytes(), 1).await?;
        let mut named = None;
        while let Some(event) = subscription.next().await {
            match event?.of {
                Some(wire::session_event::Of::Snapshot(snapshot)) => {
                    named = snapshot.catalogue;
                }
                Some(wire::session_event::Of::CaughtUp(_)) => break,
                _ => {}
            }
        }
        let refused =
            |message: String| NetError::Refused(Box::new(tonic::Status::not_found(message)));
        let hash = named.ok_or_else(|| refused(format!("{name} offers nothing yet at {host}")))?;
        let fetched = sessions.get_blob(id.as_bytes(), &hash).await?;
        let catalogue = wire::Catalogue::decode(fetched.as_slice())
            .map_err(|error| refused(format!("{name}'s catalogue does not decode: {error}")))?;
        Ok((hash, catalogue))
    }

    /// Deletes the agent on its own host, as a person does there. Its
    /// children follow on their own hosts by the family rule, after this
    /// returns; the net forgets only this agent.
    pub async fn delete(&mut self, name: &str) -> Result<Ack, NetError> {
        let agent = self.agent(name)?;
        self.person(&agent.host)
            .await?
            .agent(agent)
            .delete(false)
            .await?;
        self.agents.remove(name);
        Ok(self.ack(format!("{name} deleted")))
    }

    /// A person's client of `host`'s node, as the clients there are: on a
    /// host in the net's process, its services called in memory as the
    /// phone calls its own runtime; on a process host, over the profile's
    /// socket as the terminal client dials it. A call on another host's
    /// agent is carried to that host, which answers it for this person.
    pub async fn person(&self, host: &str) -> Result<client::Client, NetError> {
        match self.process(host)?.cloned() {
            Some(process) => process.client().await.map_err(|why| NetError::Process {
                host: host.to_owned(),
                why,
            }),
            None => Ok(client::Client::in_memory(
                self.entrance(host)?,
                client::Surface::Ios,
            )),
        }
    }

    /// The services `host`'s profile serves the phone in memory, behind the
    /// same router and carrier as its socket, administration included: a
    /// client built on it reaches every host `host` can, as the phone's.
    pub fn entrance(
        &self,
        host: &str,
    ) -> Result<
        tower::util::BoxCloneService<
            tonic::codegen::http::Request<tonic::body::Body>,
            tonic::codegen::http::Response<tonic::body::Body>,
            std::convert::Infallible,
        >,
        NetError,
    > {
        self.in_process(host, "this")?;
        let entry = self
            .hosts
            .get(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?;
        let daemon = entry
            .daemon
            .as_ref()
            .ok_or_else(|| NetError::Down(host.to_owned()))?;
        let registry = daemon.lock().unwrap().registry();
        registry
            .routes(entry.info.profile)
            .map_err(|refusal| NetError::Down(format!("{host}: {refusal}")))
    }

    /// The administration of `host`'s profile, called in process as the
    /// phone calls it.
    pub fn profile_admin(&self, host: &str) -> Result<node::ProfileAdmin, NetError> {
        self.in_process(host, "this")?;
        let entry = self
            .hosts
            .get(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?;
        let daemon = entry
            .daemon
            .as_ref()
            .ok_or_else(|| NetError::Down(host.to_owned()))?;
        Ok(daemon.lock().unwrap().profile_admin(entry.info.profile))
    }

    /// `name`'s own client: its tools socket, as its tool server dials it.
    /// Every call is made as that agent, and is answered by the host that
    /// owns what it acts on, which checks it against its own rows.
    pub async fn tools(&self, name: &str) -> Result<client::Client, NetError> {
        let socket = self.agent_dir(name)?.join(agent_dir::TOOLS_SOCK);
        Ok(client::Client::connect(&socket, client::Surface::Terminal).await?)
    }

    /// `from` sends `to` a message of `text` under the id `label` names, as
    /// its send tool does: on its own tools socket, addressed to the recipient's host, which takes the
    /// sender from the caller. Answers once the recipient has accepted it,
    /// resumed with it when it had exited.
    pub async fn message(
        &self,
        from: &str,
        to: &str,
        label: &str,
        text: &str,
    ) -> Result<Ack, NetError> {
        let recipient = self.agent(to)?.clone();
        self.tools(from)
            .await?
            .agent(&recipient)
            .send_message(
                message_id(label),
                wire::MessageBody {
                    text: text.to_owned(),
                    attachments: Vec::new(),
                },
            )
            .await?;
        Ok(self.ack(format!("{from}'s message to {to} accepted")))
    }

    /// `parent` spawns `decl` as its own spawn tool does: the request goes
    /// to `parent`'s agent process on its own socket, and that process
    /// makes the create, addressed to `decl.host` by its id, as the spawn
    /// tool does after resolving the name: names are never addresses. The
    /// child plays its script in that host's work directory.
    pub async fn spawn_child(
        &mut self,
        parent: &str,
        decl: AgentDecl,
    ) -> Result<wire::Agent, NetError> {
        if decl.branch.is_some() {
            return Err(NetError::Host {
                host: decl.host,
                error: format!(
                    "child {:?} names a branch; only the net's own spawns make one",
                    decl.name
                ),
            });
        }
        let host = self.host(&decl.host)?;
        let cwd = decl
            .cwd
            .clone()
            .unwrap_or_else(|| host.work.to_string_lossy().into_owned());
        self.asked_of(parent, decl, cwd).await
    }

    /// Asks `parent`'s agent process to make `decl` in `cwd`, as its spawn
    /// tool does: the process makes the create on the child's host, as
    /// itself, so the child's parent is the agent that asked.
    pub(super) async fn asked_of(
        &mut self,
        parent: &str,
        decl: AgentDecl,
        cwd: String,
    ) -> Result<wire::Agent, NetError> {
        if self.agents.contains_key(&decl.name) {
            return Err(NetError::AgentExists(decl.name));
        }
        let host = self.host(&decl.host)?.clone();
        let script = self.write_script(&decl.name, decl.script.clone().unwrap_or_default())?;
        let id = Uuid::new_v4();
        let provider = self.provider_of(&decl)?;
        let request = CreateAgentRequest {
            agent_id: id.as_bytes().to_vec(),
            name: Some(decl.name.clone()),
            initial_prompt: decl
                .prompt
                .as_deref()
                .map(|text| submission(b"testnet-first", text)),
            folder: cwd,
            ..create_config(&decl, provider)
        };
        providers::choose(&self.choices(), id, provider, decl.kind, &script)?;
        let asked = self.agent_dir(parent)?;
        let launching = self.launching(&host, Some((decl.kind, &script, provider)))?;
        let spawned = agent_dir::agent_sock::spawn(
            &asked,
            wire::SpawnAsk {
                request: Some(request),
                host_id: host.host_id.as_bytes().to_vec(),
                task: None,
            },
        )
        .await;
        self.launched(&host, launching);
        let agent = match spawned {
            Ok(agent_dir::agent_sock::Spawned::Created(response)) => {
                response.agent.expect("a created agent is answered")
            }
            Ok(agent_dir::agent_sock::Spawned::Started(response)) => {
                response.agent.expect("a started agent is answered")
            }
            Ok(agent_dir::agent_sock::Spawned::Refused(why)) => {
                return Err(NetError::SpawnRefused(why));
            }
            Err(error) => {
                return Err(NetError::SpawnRefused(format!(
                    "{parent}'s agent process did not answer: {error:?}"
                )));
            }
        };
        self.agents.insert(
            decl.name.clone(),
            NetAgent {
                name: decl.name,
                host: host.name.clone(),
                host_id: host.host_id,
                id,
                kind: decl.kind,
                provider,
            },
        );
        Ok(agent)
    }

    /// The next process to start on `name`'s host, whoever starts it,
    /// plays `script` as `name`: for a resume the host makes on its own,
    /// such as a parent's message to its exited child.
    pub fn next_start(&self, name: &str, script: Script) -> Result<Ack, NetError> {
        let agent = self.agent(name)?.clone();
        let host = self.host(&agent.host)?.clone();
        let path = self.write_script(name, script)?;
        self.runtime(&agent.host)?
            .set_launch(self.launch(&host, Some((agent.kind, &path, agent.provider))));
        Ok(self.ack(format!("{name}'s next start plays its new script")))
    }

    /// Stops `name`'s process where it stands, as a machine too busy to
    /// schedule it would: it keeps its lock and its connection and answers
    /// nothing until thawed. Only the agent process stops; its provider
    /// runs on (SIGSTOP on Unix, `NtSuspendProcess` on Windows).
    pub fn freeze(&self, name: &str) -> Result<Ack, NetError> {
        let dir = self.agent_dir(name)?;
        let process = self.agent_process(name)?;
        process
            .suspend()
            .map_err(|error| self.process_error(name, &error.to_string()))?;
        Self::frozen().push((dir, process));
        Ok(self.ack(format!("{name} frozen")))
    }

    /// Lets a frozen process run again.
    pub fn thaw(&self, name: &str) -> Result<Ack, NetError> {
        let dir = self.agent_dir(name)?;
        let held = {
            let mut frozen = Self::frozen();
            let at = frozen.iter().position(|(frozen, _)| *frozen == dir);
            at.map(|at| frozen.swap_remove(at).1)
        };
        // One this net did not freeze is found as freeze finds one.
        let process = match held {
            Some(process) => process,
            None => self.agent_process(name)?,
        };
        process
            .resume()
            .map_err(|error| self.process_error(name, &error.to_string()))?;
        Ok(self.ack(format!("{name} thawed")))
    }

    /// `name`'s agent process, pinned: the one serving its directory's
    /// `private/agent.sock`.
    pub fn agent_process(&self, name: &str) -> Result<os::process::ProcessRef, NetError> {
        Self::agent_process_in(&self.agent_dir(name)?)
            .map_err(|error| self.process_error(name, &error.to_string()))
    }

    pub(super) fn process_error(&self, name: &str, why: &str) -> NetError {
        match self.agent(name) {
            Ok(agent) => NetError::Host {
                host: agent.host.clone(),
                error: format!("no process of {name} to reach: {why}"),
            },
            Err(error) => error,
        }
    }

    /// The agent process of the agent directory `dir`, pinned: the process
    /// serving its `private/agent.sock`, as the operating system names that
    /// socket's server. The dial is one its tool server could make, closed
    /// before it asks anything, which the agent shrugs off.
    pub fn agent_process_in(dir: &Path) -> std::io::Result<os::process::ProcessRef> {
        let socket = agent_dir::agent_sock::path(dir);
        // Callers are synchronous and may hold a runtime's only thread, so the
        // dial runs on a thread and a runtime of its own.
        let pid = std::thread::scope(|scope| {
            scope
                .spawn(|| -> std::io::Result<Option<u32>> {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?
                        .block_on(async {
                            let (stream, pid) =
                                agent_dir::local_socket::connect_to_process(&socket).await?;
                            stream.close();
                            Ok(pid)
                        })
                })
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("the dial panicked")))
        })?
        .ok_or_else(|| std::io::Error::other("its socket does not say who serves it"))?;
        os::process::ProcessRef::open(pid)
    }

    /// The agent processes [`Net::freeze`] stopped and [`Net::thaw`] has not
    /// let go, by agent directory: a thaw then needs no dial, which on Windows
    /// a suspended process's pipe might not have an instance ready for.
    pub(super) fn frozen() -> std::sync::MutexGuard<'static, Vec<(PathBuf, os::process::ProcessRef)>>
    {
        static FROZEN: std::sync::Mutex<Vec<(PathBuf, os::process::ProcessRef)>> =
            std::sync::Mutex::new(Vec::new());
        FROZEN.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    pub(super) fn write_script(&self, name: &str, mut script: Script) -> Result<PathBuf, NetError> {
        // A relative gate is one of this net's, at any depth: a subagent's
        // steps wait on gates as the turn's own do.
        fn resolve(gates: &Path, steps: &mut [Step]) {
            let gate = |path: &mut PathBuf| {
                if path.is_relative() {
                    *path = gates.join(&*path);
                }
            };
            for step in steps {
                match step {
                    Step::WaitFor { path } => gate(path),
                    Step::Tool(tool) => {
                        if let Some(path) = tool.wait_for.as_mut() {
                            gate(path);
                        }
                    }
                    Step::Subagents { agents } => {
                        for agent in agents {
                            resolve(gates, &mut agent.steps);
                        }
                    }
                    _ => {}
                }
            }
        }
        resolve(&self.gates(), &mut script.steps);
        // An ACP agent signed out until a file exists signs in when a test
        // opens that gate, as a person signing in meanwhile would.
        if let Some(path) = script.acp.signed_in_at.as_mut()
            && path.is_relative()
            && !path.starts_with("~")
        {
            *path = self.gates().join(&*path);
        }
        let path = self
            .root
            .path()
            .join("scripts")
            .join(format!("{name}.json"));
        let text = serde_json::to_string_pretty(&script).map_err(std::io::Error::other)?;
        std::fs::write(&path, text)?;
        Ok(path)
    }

    /// What a host's agents start with. With an agent, its provider: the
    /// fake of its kind playing its script, or the real one. Without, the
    /// host's defaults: the host's declared script or nothing on a fake
    /// host, the real providers on a real one.
    pub(super) fn launch(
        &self,
        host: &HostInfo,
        agent: Option<(FakeKind, &Path, Provider)>,
    ) -> Launch {
        let own = &self.hosts[&host.name];
        let mut launch = Launch {
            install_path: self.binaries.amux(),
            claude_command: self
                .binaries
                .fake(FakeKind::Claude)
                .to_string_lossy()
                .into_owned(),
            codex_command: self
                .binaries
                .fake(FakeKind::Codex)
                .to_string_lossy()
                .into_owned(),
            // Untimed, daemon and agent cores alike: a loaded debug-build
            // run stretches ordinary steps past any budget, and a dump for
            // that overrun would land in `reports/` while a test reads it.
            step_budget: daemon_core::StepBudget::UNLIMITED,
            agent_step_budget_micros: daemon_core::StepBudget::UNLIMITED.micros,
            ..Launch::default()
        };
        let provider = agent.map_or(own.decl.provider, |(_, _, provider)| provider);
        if provider == Provider::Real {
            // The host's own commands run the real provider through its
            // probe: a client's create or an agent's spawn tool carries no
            // arguments of the net's, and the host's version check runs the
            // command bare, so the command is the one place every start
            // passes.
            launch.claude_command = own.commands.claude.to_string_lossy().into_owned();
            launch.codex_command = own.commands.codex.to_string_lossy().into_owned();
        } else {
            launch.provider_env.insert(
                "CLAUDE_CONFIG_DIR".to_owned(),
                own.dir.join("claude").to_string_lossy().into_owned(),
            );
            let host_script = own.decl.script.is_some().then(|| {
                self.root
                    .path()
                    .join("scripts")
                    .join(format!("{}.host.json", host.name))
            });
            let fake = agent.map(|(kind, script, _)| (kind, script)).or(host_script
                .as_deref()
                .map(|script| (FakeKind::Claude, script)));
            if let Some((_, script)) = fake {
                launch
                    .provider_env
                    .insert(SCRIPT_ENV.to_owned(), script.to_string_lossy().into_owned());
                launch.provider_env.insert(
                    INPUT_LOG_ENV.to_owned(),
                    script
                        .with_extension(INPUT_LOG)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        // The host's agent programs are the fake one and those its config
        // adds, read from the file as a daemon reads a person's: a net
        // runs the built-in agents, which are whatever this machine has
        // installed, only on a host declared real.
        launch.agents = vec![node::agents::AgentProgram {
            id: providers::FAKE_ACP_AGENT.to_owned(),
            name: "Fake ACP Agent".to_owned(),
            command: own.commands.acp.to_string_lossy().into_owned(),
            args: vec!["acp".to_owned()],
            env: BTreeMap::new(),
            built_in: false,
        }];
        if let Ok(config) = settings::InstallationConfig::from_file(&own.info.config) {
            let read = config.agents.read();
            let declared: BTreeSet<String> =
                read.entries.iter().map(|entry| entry.id.clone()).collect();
            let (added, warnings) = node::agents::configured(&config);
            for warning in warnings {
                tracing::warn!(host = %host.name, "{warning}");
            }
            launch.agents.extend(
                added
                    .into_iter()
                    .filter(|program| offered_from_config(program, &declared)),
            );
        }
        if own.decl.no_acp {
            launch
                .agents
                .retain(|program| program.id != providers::FAKE_ACP_AGENT);
        }
        if own.decl.provider == Provider::Real {
            // A real host's `acp` command has no real agent behind it, so
            // it offers the machine's own in the fake one's place.
            launch
                .agents
                .retain(|program| program.id != providers::FAKE_ACP_AGENT);
            // An id the topology configures stays as configured.
            let machine: Vec<_> = self
                .machine_agents(&host.name)
                .into_iter()
                .filter(|program| {
                    !launch
                        .agents
                        .iter()
                        .any(|configured| configured.id == program.id)
                })
                .collect();
            launch.agents.extend(machine);
        }
        launch.agent.grace_secs = own.decl.agent_grace_secs.unwrap_or(AGENT_GRACE_SECS);
        launch.agent.drain_secs = 5;
        // A net held up to be driven by hand is left alone for longer than a
        // host lets an idle agent run, and a fake does not take its script up
        // again. A test of suspending sets its own.
        launch.agent.suspend_after = settings::SuspendAfter::OFF;
        if let Some(mib) = self.facts_ring_mib {
            launch.agent.facts_ring_mib = mib;
        }
        launch.core.stop_deadline_ms = 15_000;
        launch.repositories = own
            .decl
            .repositories
            .iter()
            .map(|repository| own.dir.join(REPOSITORIES).join(repository))
            .collect();
        if let Some(k) = own.decl.tail_entries {
            launch.core.tail_entries = k;
        }
        launch.experiments = own.decl.enabled_experiments();
        if let Some(hook) = &self.launch_hook {
            hook(&host.name, &mut launch);
        }
        launch
    }
}
