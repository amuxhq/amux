use super::*;

impl Net {
    // --- hosts -------------------------------------------------------------

    pub(super) fn create_host(&mut self, decl: &HostDecl) -> Result<(), NetError> {
        // A daemon in its own process keeps the machine's time, which a
        // driven clock cannot advance.
        if decl.runs_as_process() && self.clock().is_some() {
            return Err(NetError::Process {
                host: decl.name.clone(),
                why: "a process host keeps wall time: start the net with ClockMode::Wall"
                    .to_owned(),
            });
        }
        if decl.supervised && self.feed.is_none() {
            self.feed = Some(Feed::start(self.root.path().join("releases"))?);
        }
        // A host gets a directory nothing has used: a removed host's stays
        // behind with its profile, which a daemon would serve again as the
        // new host's, and names that differ only in case share a directory
        // on a case-insensitive filesystem.
        let mut dir = self.root.path().join(&decl.name);
        let mut n = 1;
        while dir.exists() {
            dir = self.root.path().join(format!("{}-{n}", decl.name));
            n += 1;
        }
        let data_dir = dir.join(DATA);
        let work = dir.join("work");
        std::fs::create_dir_all(&work)?;
        std::fs::create_dir_all(dir.join(HOME))?;
        for repository in &decl.repositories {
            let path = dir.join(REPOSITORIES).join(repository);
            std::fs::create_dir_all(&path)?;
            let git = |args: &[&str]| git(&decl.name, &path, args);
            git(&["init", "--quiet"])?;
            let mut files = false;
            for (file, text) in &decl.files {
                if decl.repository_of(file) != Some(repository.as_str()) {
                    continue;
                }
                let target = dir.join(REPOSITORIES).join(file);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&target, text)?;
                files = true;
            }
            if files {
                git(&["add", "--all"])?;
                git(&[
                    "commit",
                    "--quiet",
                    "--message",
                    "The files the topology declares",
                ])?;
            }
        }
        let profile = match decl.host_id {
            Some(id) => node::create_profile_as(&data_dir, id)?,
            None => node::create_profile(&data_dir)?,
        };
        let host_id = profile;
        let front_door = data_dir.join("amux.sock");
        let config = dir.join("config.toml");
        std::fs::write(&config, self.installation_toml(decl, &dir, &data_dir)?)?;
        if let Some(script) = &decl.script {
            self.write_script(&format!("{}.host", decl.name), script.clone())?;
        }
        for (id, agent) in &decl.agents {
            let mut script = agent.script.clone();
            // Signed in once a test opens that gate, as a person signing in
            // meanwhile would.
            if let Some(path) = script.acp.signed_in_at.as_mut()
                && path.is_relative()
                && !path.starts_with("~")
            {
                *path = self.gates().join(&*path);
            }
            self.write_script(&configured_script(&decl.name, id), script)?;
        }
        let process = decl.runs_as_process().then(|| ProcessHost {
            amux: if decl.supervised {
                dir.join("install").join(os::paths::exe_name("amux"))
            } else {
                self.binaries.amux()
            },
            config: config.clone(),
            data_dir: data_dir.clone(),
            front_door: front_door.clone(),
            bin: dir.join("bin"),
            bonjour: decl.bonjour,
            relay_ca: self.root.path().join(RELAY_CA),
            account_service: self.account_service(),
        });
        self.lan.learn(&decl.name, host_id);
        self.hosts.insert(
            decl.name.clone(),
            Host {
                decl: decl.clone(),
                info: HostInfo {
                    name: decl.name.clone(),
                    host_id,
                    profile,
                    data_dir,
                    front_door,
                    config,
                    work,
                    dir: dir.clone(),
                    process: decl.runs_as_process(),
                },
                dir,
                daemon: None,
                runtime: Weak::new(),
                boot: 1,
                checkpoint: None,
                lan_handed: false,
                router: None,
                attached: None,
                others: Arc::default(),
                process,
                running: false,
                ended_runs_logged: 0,
                commands: Commands {
                    claude: PathBuf::new(),
                    codex: PathBuf::new(),
                    acp: PathBuf::new(),
                },
            },
        );
        let made = (|| {
            let host = &self.hosts[&decl.name];
            let amux = host
                .process
                .as_ref()
                .map_or_else(|| self.binaries.amux(), |process| process.amux.clone());
            crate::ssh::write_login(&host.dir, &amux, &host.info.config)?;
            if decl.provider == Provider::Real {
                self.ensure_real(&decl.name)?;
            } else {
                let commands = self.write_commands(&decl.name)?;
                self.hosts.get_mut(&decl.name).expect("the host").commands = commands;
            }
            if decl.supervised {
                self.install_supervised(&decl.name)?;
            }
            Ok::<(), NetError>(())
        })();
        if let Err(error) = made {
            self.hosts.remove(&decl.name);
            self.lan.forget(&decl.name);
            return Err(error);
        }
        self.topology.hosts.push(decl.clone());
        Ok(())
    }

    /// The host's installation config: what the terminal client and the
    /// CLI read on any host, and what a process host's daemon runs by.
    pub(super) fn installation_toml(
        &self,
        decl: &HostDecl,
        dir: &Path,
        data_dir: &Path,
    ) -> Result<String, NetError> {
        let quoted = |path: &Path| format!("{:?}", path.display().to_string());
        // Only a supervised process host runs under a supervisor; a client
        // of an in-process host must never start one.
        let supervised = decl.runs_as_process() && decl.supervised;
        let mut text = format!(
            "root = {}\nhost_name = {:?}\nsupervisor = {supervised}\n\
             updates = \"manual\"\nkeep_awake = false\ntelemetry = false\n",
            quoted(data_dir),
            decl.name,
        );
        if decl.runs_as_process() {
            text.push_str(&format!("releases_url = {:?}\n", self.feed_url()));
            if !decl.repositories.is_empty() {
                let repositories: Vec<String> = decl
                    .repositories
                    .iter()
                    .map(|repository| quoted(&dir.join(REPOSITORIES).join(repository)))
                    .collect();
                text.push_str(&format!("repositories = [{}]\n", repositories.join(", ")));
            }
            let scope = decl
                .scope
                .clone()
                .unwrap_or_else(|| self.topology.scope.clone());
            let grace = decl.agent_grace_secs.unwrap_or(AGENT_GRACE_SECS);
            text.push_str(&format!(
                "[discovery]\nscope = {scope:?}\n\
                 [agent]\ngrace_secs = {grace}\ndrain_secs = 5\nsuspend_after = \"off\"\n"
            ));
            if let Some(mib) = self.facts_ring_mib {
                text.push_str(&format!("facts_ring_mib = {mib}\n"));
            }
        }
        // Each agent the host's config adds runs the host's own `acp`
        // command, the fake ACP agent, on the script written for it.
        for (id, agent) in &decl.agents {
            let script = self
                .root
                .path()
                .join("scripts")
                .join(format!("{}.json", configured_script(&decl.name, id)));
            text.push_str(&format!(
                "[agents.{id}]\ncommand = {}\nargs = [\"acp\"]\nenv = {{ {} = {} }}\n",
                quoted(&provider_fakes::dispatch::program(&dir.join("bin"), "acp")),
                providers::AGENT_SCRIPT_ENV,
                quoted(&script),
            ));
            if let Some(name) = &agent.name {
                text.push_str(&format!("name = {name:?}\n"));
            }
        }
        if decl.provider == Provider::Real {
            // A person's own defaults for a new agent, so one made from the
            // terminal client starts on the small models; any client may
            // still choose another.
            text.push_str(&format!(
                "[new_agent.claude]\nmodel = \"{SMALL_CLAUDE}\"\neffort = \"medium\"\n\
                 [new_agent.codex]\nmodel = \"{SMALL_CODEX}\"\neffort = \"medium\"\n",
            ));
        }
        if !decl.experiments.is_empty() {
            // Read by a process host's daemon at start, and by an
            // in-process one as the config it runs, which matches its
            // launch, so it reports nothing waiting on a restart.
            text.push_str(&format!(
                "[experiments]\nenabled = {:?}\n",
                decl.experiments
            ));
        }
        Ok(text)
    }

    pub(super) async fn start_host(&mut self, name: &str) -> Result<(), NetError> {
        if let Some(relay) = &self.relay
            && !self.udp.contains_key(name)
        {
            let gate = relay.gate().await?;
            gate.set_faults(self.relay_faults.then(self.lan.faults(name)));
            self.udp.insert(name.to_owned(), gate);
        }
        let host = self
            .hosts
            .get(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?;
        if host.daemon.is_some() || host.running {
            return Err(NetError::Running(name.to_owned()));
        }
        if let Some(process) = host.process.clone() {
            process.start().await.map_err(|error| NetError::Start {
                host: name.to_owned(),
                error,
            })?;
            self.hosts.get_mut(name).expect("the host").running = true;
            self.advertise_process(name);
            return Ok(());
        }
        self.wait_lan_port(name).await?;
        self.wait_front_door(name).await?;
        let host = &self.hosts[name];
        let decl = &host.decl;
        let mut edge = EdgeOptions {
            host_name: decl.name.clone(),
            runs_agents: true,
            // Somebody is at every host of a test, whatever runs it, but at
            // one that is to be a server.
            server: self.launch(&host.info, None).held_here.is_some(),
            lan: decl.lan.then(|| LanOptions {
                bind: SocketAddr::new(loopback(decl), 0),
                socket: None,
            }),
            discovery: if decl.bonjour && !self.gated_lan {
                Some(Arc::new(|| {
                    Ok(Arc::new(crate::bonjour::SystemBonjour::new())
                        as Arc<dyn node::discovery::Discovery>)
                }))
            } else if decl.bonjour {
                // A client outside the net finds the host at its front
                // gate, so the net can degrade the client's network.
                let (lan, me, on) = (self.lan.clone(), decl.name.clone(), self.client_ip);
                Some(Arc::new(move || {
                    Ok(Arc::new(FrontAdvert::new(
                        Arc::new(crate::bonjour::SystemBonjour::new()),
                        &me,
                        lan.clone(),
                        on,
                    ))
                        as Arc<dyn node::discovery::Discovery>)
                }))
            } else if !self.gated_lan {
                decl.discovery.then(|| scripted_discovery(&self.bus))
            } else {
                decl.discovery.then(|| {
                    // Each host finds its peers at the gates the net keeps
                    // for each pair, so any pair can be cut.
                    let (lan, me, bus) = (self.lan.clone(), decl.name.clone(), self.bus.clone());
                    let factory: node::DiscoveryFactory = Arc::new(move || {
                        let inner = scripted_discovery(&bus)()?;
                        Ok(Arc::new(Gated::new(inner, &me, lan.clone()))
                            as Arc<dyn node::discovery::Discovery>)
                    });
                    factory
                })
            },
            discovery_scope: decl
                .scope
                .clone()
                .unwrap_or_else(|| self.topology.scope.clone()),
            dial: decl.lan,
            link_socket: true,
            substrate: None,
            cloud: node::CloudOptions::default(),
            // An in-process host is reached on loopback alone, which it
            // never lists, and has no interfaces of its own to list after
            // a network change either.
            interfaces: Some(Vec::new()),
            liveness: Default::default(),
            sign_in_client: node::CLI_CLIENT_ID.to_owned(),
            account_service: self.account_service(),
        };
        if let Some(relay) = &self.relay {
            edge.cloud = relay.cloud_options(&self.udp[name]);
            // The relay tells a host the address it sees its packets come
            // from, which a peer punches to: behind a router that must be
            // the router's public port, not the gate's own socket.
            if host.decl.router.is_some()
                && let Some(quic) = &mut edge.cloud.relay_quic
            {
                quic.addr = relay.quic();
            }
        }
        if let Some(hook) = &self.edge_hook {
            hook(name, &mut edge);
        }
        // A host behind a router starts behind it, as a real one does. Put
        // there once it ran, its first packets would leave from a socket of
        // its own, and a handshake begun on that one is answered where the
        // host no longer listens: its dial to the relay then waits out its
        // timeout and the pause before the next.
        let behind = match host.decl.router {
            Some(kind) => {
                let router = match &host.router {
                    Some(router) if router.kind() == kind => router.clone(),
                    _ => Router::new(kind, ROUTER_IDLE)?,
                };
                let attached = crate::router::Attached::new(router.clone());
                // The host's own profile is the socket its router stands in
                // front of. Any other profile its installation serves binds
                // a socket of its own, which a router gives mappings of its
                // own: handed the host's socket, it would take the packets
                // meant for the host.
                let (own, first, others) =
                    (host.info.host_id, attached.clone(), host.others.clone());
                edge.substrate = Some(Arc::new(move |profile| {
                    if profile == own {
                        return Ok(first.clone());
                    }
                    let mut others = others.lock().unwrap_or_else(|poison| poison.into_inner());
                    let router = match others.get(&profile) {
                        Some(earlier) if earlier.router.kind() == kind => earlier.router.clone(),
                        _ => Router::new(kind, ROUTER_IDLE)?,
                    };
                    let attached = crate::router::Attached::new(router.clone());
                    let behind = Behind {
                        router,
                        attached: attached.clone(),
                    };
                    if let Some(earlier) = others.insert(profile, behind) {
                        earlier.attached.cut();
                    }
                    Ok(attached)
                }));
                Some((router, attached))
            }
            None => None,
        };
        let handed = edge.lan.as_ref().is_some_and(|lan| lan.socket.is_some());
        let options = node::StartOptions {
            // The host's config file, as on a real install: what a journey
            // lays over it is what the daemon serves its clients. Repository
            // suggestions read the host's own home, never the home of
            // whoever runs the net.
            settings: node::SettingsOptions {
                file: Some(host.info.config.clone()),
                initial: settings::InstallationConfig::from_file(&host.info.config).map_err(
                    |error| NetError::Host {
                        host: name.to_owned(),
                        error: format!("its config: {error}"),
                    },
                )?,
                login: None,
                home: Some(host.dir.join(HOME)),
            },
            data_dir: host.info.data_dir.clone(),
            boot_id: Some(format!("boot-{}", host.boot)),
            launch: self.launch(&host.info, None),
            clock: self.clock.shared(),
            push: (self.push.clone()).unwrap_or_else(|| Arc::new(node::NoopSender)),
            daemon_log: None,
            supervisor_log: None,
            front_door: Some(host.info.front_door.clone()),
            edge,
            analytics: self.analytics.clone().unwrap_or(node::Telemetry::Off),
            reporting: {
                let automatic = self.auto_reports;
                node::Reporting::new(
                    Arc::new(move || automatic),
                    // The net's own account service stands in for amux.sh.
                    self.account_service(),
                )
            },
        };
        let daemon = node::start(options, None)
            .await
            .map_err(|error| NetError::Start {
                host: name.to_owned(),
                error: error.to_string(),
            })?;
        let runtime = daemon
            .profile(self.hosts[name].info.profile)
            .ok_or_else(|| NetError::Start {
                host: name.to_owned(),
                error: "the daemon does not host the profile".to_owned(),
            })?;
        let host = self.hosts.get_mut(name).expect("the host");
        host.runtime = Arc::downgrade(&runtime);
        host.daemon = Some(std::sync::Mutex::new(daemon));
        host.lan_handed = handed;
        if let Some((router, attached)) = behind {
            if let Some(earlier) = host.attached.replace(attached) {
                earlier.cut();
            }
            host.router = Some(router);
        }
        Ok(())
    }

    /// Makes `a` trust `b` as pairing would, without linking them: they
    /// meet over whatever route they find.
    pub async fn trust(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        self.in_process(a, "trusting without pairing")?;
        self.in_process(b, "trusting without pairing")?;
        let far = self.edge(b)?;
        self.edge(a)?
            .trust(&far)
            .await
            .map_err(|error| NetError::Host {
                host: a.to_owned(),
                error: error.message().to_owned(),
            })?;
        Ok(self.ack(format!("{a} trusts {b}")))
    }

    /// Signs the host's profile in to `account` on the net's relay, through
    /// the front door as a person's login does, adopting the agents and
    /// peers it holds, and returns once its relay link is up.
    pub async fn sign_in(&self, host: &str, account: &str) -> Result<Ack, NetError> {
        let relay = self.relay()?;
        let profile = self.host(host)?.profile;
        self.front_door(host)
            .await?
            .bind_profile(wire::BindProfileRequest {
                profile_id: Some(profile.as_bytes().to_vec()),
                cloud_url: relay.url().to_owned(),
                session_token: Relay::login(account),
                // The person confirms adopting whatever the profile holds.
                adopt_non_pristine: true,
            })
            .await
            .map_err(|status| NetError::Refused(Box::new(status)))?;
        if self.process(host)?.is_some() {
            let what = format!("{host}'s relay link");
            observe::until(&what, || async {
                let profiles = self
                    .front_door(host)
                    .await
                    .map_err(|error| error.to_string())?
                    .list_profiles(wire::ListProfilesRequest {})
                    .await
                    .map_err(|status| status.message().to_owned())?
                    .into_inner()
                    .profiles;
                let cloud = profiles.first().map(|info| &info.cloud);
                profiles
                    .first()
                    .and_then(wire::Profile::relay_connected)
                    .map(|_| ())
                    .ok_or_else(|| format!("cloud {cloud:?}"))
            })
            .await?;
            return Ok(self.ack(format!("{host} signed in to {account}")));
        }
        let edge = self.edge(host)?;
        observe::until(&format!("{host}'s relay link"), || {
            let relay = edge.relay();
            async move {
                matches!(relay, Some(node::Relay::Connected { .. }))
                    .then_some(())
                    .ok_or_else(|| format!("relay {relay:?}"))
            }
        })
        .await?;
        Ok(self.ack(format!("{host} signed in to {account}")))
    }
}
