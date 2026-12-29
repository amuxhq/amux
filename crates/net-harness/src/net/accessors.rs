use super::*;

impl Net {
    // --- resources ---------------------------------------------------------

    pub fn topology(&self) -> &Topology {
        &self.topology
    }

    /// The directory everything in the net lives under.
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// The directory a script's relative wait paths resolve into.
    pub fn gates(&self) -> PathBuf {
        self.root.path().join("gates")
    }

    /// Creates the gate file `name`, releasing every step waiting on it.
    pub fn open_gate(&self, name: &str) -> Result<Ack, NetError> {
        std::fs::write(self.gates().join(name), b"")?;
        Ok(self.ack(format!("gate {name} open")))
    }

    /// Writes the relay's certificate where a process host's daemon is
    /// told to find it, so it can reach the relay as an in-process host
    /// does.
    pub(super) fn write_relay_ca(&self) -> Result<(), NetError> {
        let relay = self.relay()?;
        std::fs::write(self.root.path().join(RELAY_CA), relay.quic_root_pem())?;
        Ok(())
    }

    /// The net's own account service, which stands in for amux.sh: no host
    /// of a net may reach the real one.
    pub(super) fn account_service(&self) -> Option<String> {
        self.relay.as_ref().map(|relay| relay.url().to_owned())
    }

    /// The relay the topology declares.
    pub fn relay(&self) -> Result<&Relay, NetError> {
        self.relay.as_ref().ok_or(NetError::NoRelay)
    }

    /// The scripted local network the hosts with discovery advertise and
    /// browse on, for announcing what no host would.
    pub fn discovery(&self) -> &ScriptedDiscovery {
        &self.bus
    }

    pub fn binaries(&self) -> &Binaries {
        &self.binaries
    }

    /// The policy clock, when the net is driven.
    pub fn clock(&self) -> Option<&DrivenClock> {
        match &self.clock {
            NetClock::Driven(clock) => Some(clock),
            NetClock::Wall(_) => None,
        }
    }

    /// Moves policy time on every host in the net's process.
    pub fn advance(&self, by: Duration) -> Result<Ack, NetError> {
        self.clock.advance(by);
        Ok(self.ack(format!("policy time +{}ms", by.as_millis())))
    }

    pub fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    pub fn host_names(&self) -> Vec<String> {
        self.hosts.keys().cloned().collect()
    }

    pub fn host(&self, name: &str) -> Result<&HostInfo, NetError> {
        self.hosts
            .get(name)
            .map(|host| &host.info)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))
    }

    /// What `host` has written to the link log, oldest first: each of its
    /// links coming up, going down or changing path, across restarts.
    pub fn link_log(&self, host: &str) -> Result<Vec<node::link_log::LinkEvent>, NetError> {
        let id = self.host(host)?.host_id;
        Ok(match self.process(host)? {
            Some(process) => crate::link_log::read(
                &std::fs::read_to_string(process.data_dir.join(node::DAEMON_LOG))
                    .unwrap_or_default(),
                id,
            ),
            None => crate::link_log::captured(id),
        })
    }

    pub fn is_up(&self, name: &str) -> bool {
        self.hosts
            .get(name)
            .is_some_and(|host| host.daemon.is_some() || host.running)
    }

    /// Whether the daemon keeps its computer awake now.
    pub fn keeps_awake(&self, name: &str) -> Result<bool, NetError> {
        let host = self.hosts.get(name);
        let host = host.ok_or_else(|| NetError::NoHost(name.to_owned()))?;
        let daemon = host.daemon.as_ref();
        let daemon = daemon.ok_or_else(|| NetError::Down(name.to_owned()))?;
        Ok(daemon.lock().unwrap().keeps_awake())
    }

    /// How a process host runs, or why `name` is not one.
    pub(super) fn process(&self, name: &str) -> Result<Option<&ProcessHost>, NetError> {
        Ok(self
            .hosts
            .get(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?
            .process
            .as_ref())
    }

    /// A process host's running supervisor and daemon, pinned, so a test can
    /// see each exit even once its pid is another's: each found as the net
    /// finds it to kill it, by the lock it holds and, for the daemon, by the
    /// front door it serves.
    pub async fn host_processes(
        &self,
        name: &str,
    ) -> Result<Vec<os::process::ProcessRef>, NetError> {
        let process = self.process(name)?.ok_or(NetError::Unsupported(
            "pinning the processes of a host that runs in the net's process",
        ))?;
        let error = |why| NetError::Process {
            host: name.to_owned(),
            why,
        };
        let supervisor = process.supervisor().map_err(error)?;
        let daemon = process.daemon().await.map_err(error)?;
        Ok(supervisor.into_iter().chain(daemon).collect())
    }

    /// Refuses a verb that reaches into a daemon's runtime, which a process
    /// host's daemon keeps to itself.
    pub(super) fn in_process(&self, name: &str, verb: &str) -> Result<(), NetError> {
        match self.process(name)? {
            Some(_) => Err(NetError::Process {
                host: name.to_owned(),
                why: format!("{verb} reaches into a daemon in the net's own process"),
            }),
            None => Ok(()),
        }
    }

    /// The host's profile runtime. Hold it only as long as a call needs:
    /// a held runtime outlives a killed daemon.
    pub fn runtime(&self, name: &str) -> Result<Arc<ProfileRuntime>, NetError> {
        self.in_process(name, "this")?;
        let host = self
            .hosts
            .get(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?;
        if host.daemon.is_none() {
            return Err(NetError::Down(name.to_owned()));
        }
        host.runtime
            .upgrade()
            .ok_or_else(|| NetError::Down(name.to_owned()))
    }

    /// The host's generation as of its daemon's start.
    pub fn generation(&self, name: &str) -> Result<u64, NetError> {
        Ok(self.runtime(name)?.generation())
    }

    pub fn edge(&self, name: &str) -> Result<Arc<Edge>, NetError> {
        self.runtime(name)?.edge().ok_or_else(|| NetError::Host {
            host: name.to_owned(),
            error: "its edge is not running".to_owned(),
        })
    }

    /// Another profile the host's installation serves, such as one
    /// [`Net::create_profile`] made.
    pub fn profile_runtime(
        &self,
        name: &str,
        profile: ProfileId,
    ) -> Result<Arc<ProfileRuntime>, NetError> {
        let host = self
            .hosts
            .get(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?;
        let daemon = host
            .daemon
            .as_ref()
            .ok_or_else(|| NetError::Down(name.to_owned()))?;
        daemon
            .lock()
            .unwrap()
            .profile(profile)
            .ok_or_else(|| NetError::Host {
                host: name.to_owned(),
                error: format!("no profile {profile}"),
            })
    }

    pub fn profile_edge(&self, name: &str, profile: ProfileId) -> Result<Arc<Edge>, NetError> {
        self.profile_runtime(name, profile)?
            .edge()
            .ok_or_else(|| NetError::Host {
                host: name.to_owned(),
                error: format!("profile {profile}'s edge is not running"),
            })
    }

    /// The installation's front door on `name`: its profiles, as a
    /// person's client calls them.
    pub async fn front_door(
        &self,
        name: &str,
    ) -> Result<InstallationServiceClient<tonic::transport::Channel>, NetError> {
        let channel = local_channel(&self.host(name)?.front_door)
            .await
            .map_err(|error| NetError::Host {
                host: name.to_owned(),
                error: error.to_string(),
            })?;
        Ok(InstallationServiceClient::new(channel))
    }

    /// The administration of `name`'s profile on its own socket: its
    /// pairing, peers and account connection, as a person's client calls
    /// them.
    pub async fn admin(
        &self,
        name: &str,
    ) -> Result<ProfileAdminServiceClient<tonic::transport::Channel>, NetError> {
        self.admin_of(name, self.host(name)?.profile).await
    }

    /// The administration of another of `name`'s profiles.
    pub async fn admin_of(
        &self,
        name: &str,
        profile: node::ProfileId,
    ) -> Result<ProfileAdminServiceClient<tonic::transport::Channel>, NetError> {
        let host = self.host(name)?;
        let socket = node::profile_dir(&host.data_dir, profile).join(node::PROFILE_SOCKET);
        let channel = local_channel(&socket)
            .await
            .map_err(|error| NetError::Host {
                host: name.to_owned(),
                error: error.to_string(),
            })?;
        Ok(ProfileAdminServiceClient::new(channel))
    }

    pub fn agent(&self, name: &str) -> Result<&NetAgent, NetError> {
        self.agents
            .get(name)
            .ok_or_else(|| NetError::NoAgent(name.to_owned()))
    }

    pub fn agents(&self) -> impl Iterator<Item = &NetAgent> {
        self.agents.values()
    }

    /// The agent's directory on its host.
    pub fn agent_dir(&self, name: &str) -> Result<PathBuf, NetError> {
        let agent = self.agent(name)?;
        let host = self.host(&agent.host)?;
        Ok(node::profile_dir(&host.data_dir, host.profile)
            .join(node::AGENTS)
            .join(agent.id.to_string()))
    }

    /// Every line `name`'s provider has read from its agent process, over
    /// all its incarnations: what it was really sent, whatever the store
    /// made of it. Only the stdio fakes (Claude, Codex, ACP) log.
    /// For a host's name, what the fakes of the agents clients created on
    /// that host read, playing the host's script.
    pub fn provider_input(&self, name: &str) -> Result<Vec<String>, NetError> {
        let log = match self.agent(name) {
            Ok(_) => name.to_owned(),
            Err(_) if self.hosts.contains_key(name) => format!("{name}.host"),
            Err(error) => return Err(error),
        };
        let path = self
            .root
            .path()
            .join("scripts")
            .join(format!("{log}.{INPUT_LOG}"));
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    }

    /// Where the agent's journal ends now.
    pub fn journal_end(&self, name: &str) -> Result<u64, NetError> {
        Ok(journal::end(
            &self.agent_dir(name)?.join(agent_dir::JOURNAL),
        )?)
    }

    pub(crate) fn ack(&self, installed: String) -> Ack {
        Ack {
            installed,
            at_ms: self.clock.now_ms(),
        }
    }
}
