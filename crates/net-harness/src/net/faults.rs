use super::*;

impl Net {
    // --- faults ------------------------------------------------------------

    /// Cuts the link between two hosts the way a dead connection goes: no
    /// LinkClose, the carrier just stops.
    pub fn sever_link(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        if !self.links.contains_key(&link_key(a, b)) {
            return self.cut_lan(a, b, true);
        }
        let link = self
            .links
            .get_mut(&link_key(a, b))
            .ok_or_else(|| NetError::NoLink(a.to_owned(), b.to_owned()))?;
        link.severed = true;
        if let Some(live) = link.live.take() {
            live.into_inner()
                .unwrap_or_else(|poison| poison.into_inner())
                .sever();
        }
        Ok(self.ack(format!("link {a} - {b} severed")))
    }

    /// Cuts a link and hands back what flips it from then on, without the
    /// net: a flap's period must not wait on a request that holds the net
    /// for minutes. Until [`Net::restore_link`] the net leaves the link to
    /// the flap. A flap holds the hosts as they were when it began: one
    /// restarted while it runs stays cut from the other until the flap
    /// stops and the link is restored.
    pub(crate) fn flap_link(&mut self, a: &str, b: &str) -> Result<LinkFlip, NetError> {
        if !self.links.contains_key(&link_key(a, b)) {
            self.cut_lan(a, b, true)?;
            return Ok(LinkFlip::Lan {
                lan: self.lan.clone(),
                a: a.to_owned(),
                b: b.to_owned(),
            });
        }
        let ends = (
            self.edge(a)?,
            self.edge(b)?,
            self.host(a)?.host_id,
            self.host(b)?.host_id,
        );
        self.sever_link(a, b)?;
        Ok(LinkFlip::Loopback {
            a: Arc::downgrade(&ends.0),
            b: Arc::downgrade(&ends.1),
            id_a: ends.2,
            id_b: ends.3,
            live: None,
        })
    }

    /// Links the two hosts again, if both are up, once both ends have seen
    /// the severed link go. An end still holding it would refuse the new
    /// link as a second dial from the same process, and an in-process link
    /// is never dialled again.
    pub async fn restore_link(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        if !self.links.contains_key(&link_key(a, b)) {
            return self.cut_lan(a, b, false);
        }
        let severed = self
            .links
            .get(&link_key(a, b))
            .ok_or_else(|| NetError::NoLink(a.to_owned(), b.to_owned()))?
            .live
            .is_none();
        if severed {
            self.wait_direct_gone(a, b).await?;
        }
        self.links
            .get_mut(&link_key(a, b))
            .expect("the link")
            .severed = false;
        self.link_all()?;
        Ok(self.ack(format!("link {a} - {b} restored")))
    }

    /// Cuts the LAN between two hosts that are not linked in process, or
    /// lets it through again: every gate between them, now and any made
    /// later, so a pairing however it was made goes down as a dead
    /// connection does.
    pub(super) fn cut_lan(&mut self, a: &str, b: &str, cut: bool) -> Result<Ack, NetError> {
        self.host(a)?;
        self.host(b)?;
        // Only on a gated LAN does every route between two hosts run
        // through the net's gates: elsewhere a host that found its peer by
        // discovery dials the peer's own listener, which no gate stands in
        // front of.
        if a == b || !self.gated_lan {
            return Err(NetError::NoLink(a.to_owned(), b.to_owned()));
        }
        let gates = self.lan.cut(a, b, cut);
        let what = if cut { "severed" } else { "restored" };
        Ok(self.ack(if gates == 0 {
            format!(
                "LAN {a} - {b} {what}, though no route between them runs through the net's \
                 gates yet: one they find later will"
            )
        } else {
            format!("LAN {a} - {b} {what} at {gates} gates")
        }))
    }

    /// Announces a process host with a LAN listener on the net's discovery
    /// bus, as its own daemon would if it could reach the bus: the bus lives
    /// in the net's process, and the daemon in its own. A daemon on a real
    /// LAN advertises whenever it listens, so this does not wait for the
    /// host to be declared with discovery; the hosts in the net's process
    /// that browse the bus then find it, pair with it by name, and dial it
    /// again after it restarts.
    pub(super) fn advertise_process(&self, name: &str) {
        let Some(host) = self.hosts.get(name) else {
            return;
        };
        if host.process.is_none() || !host.decl.lan {
            return;
        }
        let Ok(port) = self.lan_port(name) else {
            tracing::warn!(host = name, "a process host has no LAN port to announce");
            return;
        };
        self.bus.announce(node::discovery::Advertisement {
            host_id: host.info.host_id,
            name: name.to_owned(),
            addrs: vec![SocketAddr::from(([127, 0, 0, 1], port))],
            scope: host
                .decl
                .scope
                .clone()
                .unwrap_or_else(|| self.topology.scope.clone()),
            platform: wire::Platform::here(),
        });
    }

    /// Withdraws what [`Net::advertise_process`] announced, as a daemon's
    /// goodbye would.
    pub(super) fn withdraw_process(&self, name: &str) {
        if let Some(host) = self.hosts.get(name)
            && host.process.is_some()
            && host.decl.lan
        {
            self.bus.withdraw_host(host.info.host_id);
        }
    }

    /// The host ids the net's discovery bus advertises right now, as a
    /// browser starting now would learn them.
    pub fn advertised(&self) -> Vec<Uuid> {
        use node::discovery::{Discovery as _, DiscoveryEvent};
        let mut events = self.bus.browse();
        self.bus.requery();
        let mut ids = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let DiscoveryEvent::Found(advert) = event {
                ids.push(advert.host_id);
            }
        }
        ids
    }

    /// The gate `from` dials to reach `to`'s LAN listener, made the first
    /// time it is asked for: give it to a pairing in place of `to`'s own
    /// address, and the pair can be cut and degraded there.
    pub fn pair_gate(&self, from: &str, to: &str) -> Result<SocketAddr, NetError> {
        self.host(from)?;
        let port = self.lan_port(to)?;
        Ok(self
            .lan
            .pair(from, to, SocketAddr::from(([127, 0, 0, 1], port)))?)
    }

    /// The port `host`'s LAN listener answers on, as its profile records.
    pub(super) fn lan_port(&self, host: &str) -> Result<u16, NetError> {
        let info = self.host(host)?;
        std::fs::read_to_string(
            node::profile_dir(&info.data_dir, info.profile).join(node::LAN_PORT_FILE),
        )
        .ok()
        .and_then(|text| text.trim().parse::<u16>().ok())
        .ok_or_else(|| NetError::Host {
            host: host.to_owned(),
            error: "has no LAN listener".to_owned(),
        })
    }

    /// Makes `target`'s network bad, a host's or the relay's: every gate a
    /// host's datagrams cross (its way to the relay, its LAN pairings, its
    /// front gate for clients outside the net) or every way to the relay.
    /// A link made in process carries no datagrams and is untouched.
    pub fn set_net_faults(&mut self, target: &str, faults: Faults) -> Result<Ack, NetError> {
        let gates = if target == "relay" {
            self.relay()?;
            self.relay_faults = faults;
            if let Some(gate) = &self.relay_gate {
                gate.set_faults(faults);
            }
            for (host, gate) in &self.udp {
                gate.set_faults(faults.then(self.lan.faults(host)));
            }
            self.udp.len() + usize::from(self.relay_gate.is_some())
        } else {
            self.host(target)?;
            let mut gates = self.lan.set_faults(target, faults);
            if let Some(gate) = self.udp.get(target) {
                gate.set_faults(self.relay_faults.then(faults));
                gates += 1;
            }
            gates
        };
        Ok(self.ack(format!(
            "{target}'s network: {} ({gates} gates)",
            faults.describe()
        )))
    }

    /// Links every declared pair that is not severed, not live and has both
    /// ends up.
    pub(super) fn link_all(&mut self) -> Result<(), NetError> {
        let wanted: Vec<(String, String)> = self
            .links
            .iter()
            .filter(|((a, b), link)| {
                !link.severed && link.live.is_none() && self.is_up(a) && self.is_up(b)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for (a, b) in wanted {
            let live = self
                .edge(&a)?
                .link_in_process(&self.edge(&b)?)
                .map_err(|error| NetError::Host {
                    host: a.clone(),
                    error,
                })?;
            self.links.get_mut(&(a, b)).expect("the link").live = Some(std::sync::Mutex::new(live));
        }
        Ok(())
    }

    /// Waits until the LAN port `name`'s last daemon listened on is free
    /// again, so the next daemon listens where it did and every gate and
    /// stored address still reaches it. A dead daemon's sockets die with its
    /// process; in process, the dropped listener lets go of its port only
    /// once its last connection's task has, which a client outside the net
    /// (the phone) can hold until its connection times out. A socket a test
    /// handed in is the test's to hold or let go.
    pub(super) async fn wait_lan_port(&self, name: &str) -> Result<(), NetError> {
        let host = &self.hosts[name];
        let port = std::fs::read_to_string(
            node::profile_dir(&host.info.data_dir, host.info.profile).join(node::LAN_PORT_FILE),
        )
        .ok()
        .and_then(|text| text.trim().parse::<u16>().ok())
        .filter(|_| host.decl.lan && !host.lan_handed);
        if let Some(port) = port {
            observe::until_within(
                &format!("{name}'s LAN port to be free"),
                LAN_PORT_PATIENCE,
                || {
                    let bound = std::net::UdpSocket::bind((loopback(&host.decl), port));
                    async move { bound.map(|_| ()).map_err(|error| error.to_string()) }
                },
            )
            .await?;
        }
        Ok(())
    }

    /// Waits until nothing answers on `name`'s front door, which its next
    /// daemon would take for another's and refuse to start beside. As with
    /// the LAN port, a dead daemon's socket dies with its process; in
    /// process, the dropped daemon's listener goes a moment later, once its
    /// task has been cancelled.
    pub(super) async fn wait_front_door(&self, name: &str) -> Result<(), NetError> {
        let path = &self.hosts[name].info.front_door;
        observe::until_within(
            &format!("{name}'s front door to be free"),
            FRONT_DOOR_PATIENCE,
            || async move {
                match agent_dir::local_socket::connect(path).await {
                    Ok(_) => Err("the last daemon still answers".to_owned()),
                    Err(error) if error.kind() == std::io::ErrorKind::ResourceBusy => {
                        Err(error.to_string())
                    }
                    Err(_) => Ok(()),
                }
            },
        )
        .await?;
        Ok(())
    }

    /// Crashes a host's daemon. Its agent processes keep running, in their
    /// grace, waiting for the next daemon.
    pub async fn kill_daemon(&mut self, host: &str) -> Result<Ack, NetError> {
        if let Some(process) = self.process(host)?.cloned() {
            if !self.is_up(host) {
                return Err(NetError::Down(host.to_owned()));
            }
            let pid = process.kill().await.map_err(|why| NetError::Process {
                host: host.to_owned(),
                why,
            })?;
            process.wait_down().await.map_err(|why| NetError::Process {
                host: host.to_owned(),
                why,
            })?;
            self.run_ended(host)?;
            let supervised = self.hosts[host].decl.supervised;
            // A supervisor starts its daemon again on its own, as it does
            // after any crash; a bare daemon stays down.
            self.hosts.get_mut(host).expect("the host").running = supervised;
            if !supervised {
                self.withdraw_process(host);
            }
            return Ok(self.ack(format!(
                "{host}'s daemon (pid {pid}) killed{}",
                if supervised {
                    "; its supervisor will start it again"
                } else {
                    ""
                }
            )));
        }
        self.take_down(host, Down::Crash).await?;
        Ok(self.ack(format!("{host}'s daemon killed")))
    }

    /// Has a host's daemon make way for the next as an update does, and starts
    /// that one.
    pub async fn update_daemon(&mut self, host: &str) -> Result<Ack, NetError> {
        self.take_down(host, Down::Restart).await?;
        self.restart_daemon(host).await
    }

    /// Stops a host's daemon as its person does: flushed, marked clean, and
    /// with nothing to follow it. Its agent processes keep running.
    pub async fn stop_daemon(&mut self, host: &str) -> Result<Ack, NetError> {
        if let Some(process) = self.process(host)?.cloned() {
            if !self.is_up(host) {
                return Err(NetError::Down(host.to_owned()));
            }
            process.stop().await.map_err(|why| NetError::Process {
                host: host.to_owned(),
                why,
            })?;
            self.run_ended(host)?;
            self.hosts.get_mut(host).expect("the host").running = false;
            self.withdraw_process(host);
            return Ok(self.ack(format!("{host}'s daemon stopped with amux server stop")));
        }
        self.take_down(host, Down::Stop).await?;
        Ok(self.ack(format!("{host}'s daemon stopped")))
    }

    /// Starts a host's daemon again from what its installation holds, under
    /// the same boot, and relinks its declared links.
    /// Gives a stopped host's installation a profile under `id`, another
    /// machine's, in place of its own: a machine starting under an id its
    /// peers already know, with a key of its own.
    pub fn replace_profile(&mut self, host: &str, id: ProfileId) -> Result<(), NetError> {
        let info = &mut self
            .hosts
            .get_mut(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?
            .info;
        std::fs::remove_dir_all(node::profile_dir(&info.data_dir, info.profile))?;
        node::create_profile_as(&info.data_dir, id)?;
        info.profile = id;
        info.host_id = id;
        Ok(())
    }

    pub async fn restart_daemon(&mut self, host: &str) -> Result<Ack, NetError> {
        if let Some(process) = self.process(host)?.cloned() {
            // A supervised host's daemon may already be back under its
            // supervisor; `amux server start` then says so and waits for it.
            process.start().await.map_err(|error| NetError::Start {
                host: host.to_owned(),
                error,
            })?;
            self.hosts.get_mut(host).expect("the host").running = true;
            self.advertise_process(host);
            return Ok(self.ack(format!("{host}'s daemon started with amux server start")));
        }
        self.start_host(host).await?;
        self.link_all()?;
        Ok(self.ack(format!("{host}'s daemon started")))
    }

    /// Records what has reached the drive now: the store flushed and its
    /// file as it stands. [`Net::rewind_host`] loses power back to here.
    pub async fn checkpoint_host(&mut self, host: &str) -> Result<Ack, NetError> {
        self.in_process(host, "a checkpoint of what reached the drive")?;
        let runtime = self.runtime(host)?;
        // Read on the core thread, so nothing commits between the flush and
        // the read.
        let path = runtime.dir().join(node::STORE);
        let bytes = runtime
            .read_store(move |store| {
                store.flush_to_drive().map_err(|error| error.to_string())?;
                std::fs::read(path).map_err(|error| error.to_string())
            })
            .await
            .map_err(|error| error.to_string())
            .flatten()
            .map_err(|error| NetError::Host {
                host: host.to_owned(),
                error,
            })?;
        drop(runtime);
        self.hosts.get_mut(host).expect("the host").checkpoint = Some(bytes);
        Ok(self.ack(format!("{host} checkpointed")))
    }

    /// Power loss without power: the daemon and every agent process on the
    /// host die at once; the store goes back to the last checkpoint with
    /// no WAL, each named journal is cut at its byte, and the machine comes
    /// back under a new boot id with the clean flag never set.
    pub async fn rewind_host(&mut self, host: &str, cuts: &[JournalCut]) -> Result<Ack, NetError> {
        self.in_process(host, "losing power back to a checkpoint")?;
        let checkpoint = self
            .hosts
            .get(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?
            .checkpoint
            .clone()
            .ok_or_else(|| NetError::NoCheckpoint(host.to_owned()))?;
        let mut journals = Vec::new();
        for cut in cuts {
            if self.agent(&cut.agent)?.host != host {
                return Err(NetError::Host {
                    host: host.to_owned(),
                    error: format!("agent {} runs elsewhere", cut.agent),
                });
            }
            journals.push((
                self.agent_dir(&cut.agent)?.join(agent_dir::JOURNAL),
                cut.byte,
            ));
        }
        if self.is_up(host) {
            self.take_down(host, Down::Crash).await?;
        }
        let info = self.host(host)?.clone();
        let profile_dir = node::profile_dir(&info.data_dir, info.profile);
        kill_agents_in(&[profile_dir.join(node::AGENTS)]).await?;

        let db = profile_dir.join(node::STORE);
        std::fs::write(&db, checkpoint)?;
        for suffix in ["-wal", "-shm"] {
            let mut path = db.clone().into_os_string();
            path.push(suffix);
            match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        for (journal, byte) in journals {
            journal::synthetic::cut(&journal, byte)?;
        }
        self.hosts.get_mut(host).expect("the host").boot += 1;
        self.start_host(host).await?;
        self.link_all()?;
        Ok(self.ack(format!("{host} lost power and came back")))
    }
}
