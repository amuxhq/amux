use super::*;

impl Net {
    // --- observations ------------------------------------------------------

    /// Opens a Subscribe stream on `agent` at `host`, which may be its own
    /// host or one holding its replica, and records it.
    pub async fn observe(&self, host: &str, agent: &str, tail: u32) -> Result<Observer, NetError> {
        let id = self.agent(agent)?.id;
        self.observe_id(host, agent, id, tail).await
    }

    /// [`Net::observe`] for any agent the host holds, declared or not:
    /// one a client created is known only by its id.
    pub async fn observe_id(
        &self,
        host: &str,
        agent: &str,
        id: Uuid,
        tail: u32,
    ) -> Result<Observer, NetError> {
        if self.process(host)?.is_some() {
            let stream = self
                .person(host)
                .await?
                .sessions()
                .subscribe(id.as_bytes(), tail)
                .await?;
            let (incoming, reader) = forward_events(stream);
            return Ok(ObserverOf::new(
                format!("{agent} observed at {host}"),
                incoming,
                reader,
            ));
        }
        let mut subscription = self
            .runtime(host)?
            .subscribe_session(id.as_bytes(), tail)
            .await?;
        let (sender, incoming) = mpsc::unbounded_channel();
        let reader = tokio::spawn(async move {
            while let Some(event) = subscription.next().await {
                if sender.send((*event).clone()).is_err() {
                    return;
                }
            }
        });
        Ok(ObserverOf::new(
            format!("{agent} observed at {host}"),
            incoming,
            reader,
        ))
    }

    /// Opens a SubscribeInventory stream on `host` and records it.
    pub async fn observe_inventory(&self, host: &str) -> Result<InventoryObserver, NetError> {
        if self.process(host)?.is_some() {
            let stream = self.person(host).await?.inventory().subscribe().await?;
            let (incoming, reader) = forward_events(stream);
            return Ok(ObserverOf::new(
                format!("inventory at {host}"),
                incoming,
                reader,
            ));
        }
        let mut subscription = self.runtime(host)?.subscribe_inventory().await?;
        let (sender, incoming) = mpsc::unbounded_channel();
        let reader = tokio::spawn(async move {
            while let Some(event) = subscription.next().await {
                if sender.send((*event).clone()).is_err() {
                    return;
                }
            }
        });
        Ok(ObserverOf::new(
            format!("inventory at {host}"),
            incoming,
            reader,
        ))
    }

    /// The bytes an in-process link between `a` and `b` has carried, both
    /// ways, since it was last dialled: what crossing between the hosts
    /// costs on the wire. None while the link is down or not in process.
    pub fn link_carried(&self, a: &str, b: &str) -> Option<u64> {
        let link = self.links.get(&link_key(a, b))?;
        let live = link.live.as_ref()?;
        Some(live.lock().unwrap().carried())
    }

    /// Whether both ends of a link route to each other directly now.
    pub async fn link_up(&self, a: &str, b: &str) -> bool {
        if matches!(self.process(a), Ok(Some(_))) || matches!(self.process(b), Ok(Some(_))) {
            return self.sees_direct(a, b).await && self.sees_direct(b, a).await;
        }
        let (Ok(edge_a), Ok(edge_b), Ok(info_a), Ok(info_b)) =
            (self.edge(a), self.edge(b), self.host(a), self.host(b))
        else {
            return false;
        };
        edge_a.via(info_b.host_id).await == LiveRoute::Direct
            && edge_b.via(info_a.host_id).await == LiveRoute::Direct
    }

    /// Whether `near`'s inventory lists `far` online over a direct route, local or not,
    /// once it has caught up: what a process host's link looks like from
    /// outside it.
    pub(super) async fn sees_direct(&self, near: &str, far: &str) -> bool {
        let (Ok(far_id), Ok(mut inventory)) = (
            self.host(far).map(|info| info.host_id),
            self.observe_inventory(near).await,
        ) else {
            return false;
        };
        let Ok(events) = inventory
            .observe_until(observe::inventory_caught_up, PATIENCE)
            .await
        else {
            return false;
        };
        observe::inventory_hosts(events).iter().any(|host| {
            host.host_id() == far_id.as_bytes()
                && matches!(
                    host.online(),
                    Some(wire::RouteKind::Direct | wire::RouteKind::Local)
                )
        })
    }

    /// Waits until the link between two hosts is up, or down on both ends.
    pub async fn wait_link(&self, a: &str, b: &str, up: bool) -> Result<(), NetError> {
        let (id_a, id_b) = (self.host(a)?.host_id, self.host(b)?.host_id);
        let what = format!("link {a} - {b} {}", if up { "up" } else { "down" });
        let wanted = if up {
            LiveRoute::Direct
        } else {
            LiveRoute::Offline
        };
        observe::until(&what, || async {
            let via_ab = match self.edge(a) {
                Ok(edge) => edge.via(id_b).await,
                Err(_) => LiveRoute::Offline,
            };
            let via_ba = match self.edge(b) {
                Ok(edge) => edge.via(id_a).await,
                Err(_) => LiveRoute::Offline,
            };
            (via_ab == wanted && via_ba == wanted)
                .then_some(())
                .ok_or_else(|| format!("{a} -> {b} {via_ab:?}, {b} -> {a} {via_ba:?}"))
        })
        .await?;
        Ok(())
    }

    /// Waits until neither end of a link routes to the other over it. Unlike
    /// the link being down, this holds while a third host still reaches
    /// across.
    pub(super) async fn wait_direct_gone(&self, a: &str, b: &str) -> Result<(), NetError> {
        let (id_a, id_b) = (self.host(a)?.host_id, self.host(b)?.host_id);
        let what = format!("the severed link {a} - {b} to go at both ends");
        observe::until(&what, || async {
            for (near, far, name) in [(a, id_b, a), (b, id_a, b)] {
                if let Ok(edge) = self.edge(near)
                    && edge.via(far).await == LiveRoute::Direct
                {
                    return Err(format!("{name} still routes direct"));
                }
            }
            Ok(())
        })
        .await?;
        Ok(())
    }

    /// Checks the replica block invariant for `agent` at `host` against
    /// its origin, at a settled moment: `host`'s rows for it are empty or
    /// one contiguous block ending at the origin's newest row, at the
    /// origin's revisions.
    pub async fn assert_block_invariant(&self, host: &str, agent: &str) -> Result<(), NetError> {
        let agent = self.agent(agent)?.clone();
        self.block_invariant_at(host, &agent.host, &agent.key())
            .await
    }

    pub(super) async fn block_invariant_at(
        &self,
        host: &str,
        origin: &str,
        key: &AgentKey,
    ) -> Result<(), NetError> {
        self.in_process(host, "the block invariant reads both stores and")?;
        self.in_process(origin, "the block invariant reads both stores and")?;
        let block = |host: String| {
            let key = key.clone();
            async move {
                let runtime = self.runtime(&host)?;
                runtime
                    .read_store(move |store| {
                        let block = invariant::block(store, &key)?;
                        let turns = invariant::turns(store, &key, &block)?;
                        Ok((block, turns))
                    })
                    .await
                    .map_err(|error| error.to_string())
                    .flatten()
                    .map_err(|error| NetError::Host { host, error })
            }
        };
        let (replica, replica_turns) = block(host.to_owned()).await?;
        let (origin, origin_turns) = block(origin.to_owned()).await?;
        invariant::check(&replica, &invariant::as_copied(&origin, &replica_turns))?;
        invariant::check_turns(&replica_turns, &origin_turns)?;
        Ok(())
    }

    // --- fences ------------------------------------------------------------
    //
    // A test asserts about a host only after the host's own cursors say
    // the step it triggered has landed there. These waits name the
    // condition in the runtime's terms and wake on the store write that
    // satisfies it, so nothing is inferred from time or from a proxy.

    /// Waits on `host`'s store, reading it again after every write, until
    /// `probe` answers what it found. Each `Err` is what the probe saw
    /// instead, and the last one is reported if [`PATIENCE`] passes.
    pub(super) async fn on_write<T>(
        &self,
        host: &str,
        what: &str,
        patience: Duration,
        probe: impl Fn(&store::Sqlite) -> Result<T, String> + Send + Sync + 'static,
    ) -> Result<T, NetError>
    where
        T: Send + 'static,
    {
        let probe = std::sync::Arc::new(probe);
        let runtime = self.runtime(host)?;
        let mut writes = runtime.committed();
        let deadline = tokio::time::Instant::now() + patience;
        loop {
            // Marked seen before the read, so a write landing between the
            // read and the wait is a change the wait returns on.
            writes.borrow_and_update();
            let probe = probe.clone();
            let read = runtime.read_store(move |store| probe(store));
            let seen = match tokio::time::timeout_at(deadline, read).await {
                Ok(Ok(Ok(found))) => return Ok(found),
                Ok(Ok(Err(seen))) => seen,
                Ok(Err(stopped)) => {
                    return Err(Stuck::Closed {
                        what: what.to_owned(),
                        seen: stopped.to_string(),
                    }
                    .into());
                }
                Err(_) => {
                    return Err(Stuck::Hung {
                        what: what.to_owned(),
                        waited: patience,
                    }
                    .into());
                }
            };
            match tokio::time::timeout_at(deadline, writes.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => {
                    return Err(Stuck::Closed {
                        what: what.to_owned(),
                        seen,
                    }
                    .into());
                }
                Err(_) => {
                    return Err(Stuck::Deadline {
                        what: what.to_owned(),
                        waited: patience,
                        seen,
                    }
                    .into());
                }
            }
        }
    }

    /// [`Net::on_write`] for a process host, whose store the net cannot
    /// read: follows the agent's outline as a client does, on a Subscribe
    /// stream, filling in what its opening tail left out with ListEntries,
    /// and asks `probe` again on every event. Each event arrives once, so
    /// this needs no polling; a stream that ends is opened again.
    /// Subscribing on a host that only holds a replica can start
    /// replicating, which the in-process wait does not.
    pub(super) async fn on_rows<T>(
        &self,
        host: &str,
        agent: &NetAgent,
        what: &str,
        patience: Duration,
        mut probe: impl FnMut(&Outline) -> Result<T, String>,
    ) -> Result<T, NetError> {
        use futures_util::StreamExt as _;
        let deadline = tokio::time::Instant::now() + patience;
        let mut seen = String::from("nothing yet");
        loop {
            let sessions = self.person(host).await?.sessions();
            let mut outline = Outline::default();
            let mut stream = match tokio::time::timeout_at(
                deadline,
                sessions.subscribe(agent.id.as_bytes(), 200),
            )
            .await
            {
                Ok(Ok(stream)) => stream,
                Ok(Err(refused)) => return Err(refused.into()),
                Err(_) => {
                    return Err(Stuck::Deadline {
                        what: what.to_owned(),
                        waited: patience,
                        seen,
                    }
                    .into());
                }
            };
            loop {
                let event = match tokio::time::timeout_at(deadline, stream.next()).await {
                    Ok(Some(Ok(event))) => event,
                    // The stream lagged, reset or closed: open it again and
                    // look afresh, which only moves forward.
                    Ok(_) => break,
                    Err(_) => {
                        return Err(Stuck::Deadline {
                            what: what.to_owned(),
                            waited: patience,
                            seen,
                        }
                        .into());
                    }
                };
                match event.of {
                    Some(wire::session_event::Of::Item(item)) => outline.item(item),
                    Some(wire::session_event::Of::Turn(entry)) => outline.turn(entry),
                    Some(wire::session_event::Of::CaughtUp(_)) => {
                        // The opening is capped: everything older comes
                        // page by page.
                        let mut before = outline.oldest();
                        while let Some(order) = before.filter(|order| *order > 1) {
                            let page = sessions
                                .list_entries(agent.id.as_bytes(), Some(order), 500)
                                .await?;
                            for entry in page.entries {
                                match entry.of {
                                    Some(wire::entry::Of::Item(item)) => outline.item(item),
                                    Some(wire::entry::Of::Turn(entry)) => outline.turn(entry),
                                    None => {}
                                }
                            }
                            let oldest = outline.oldest();
                            if page.exhausted || oldest >= before {
                                break;
                            }
                            before = oldest;
                        }
                    }
                    _ => continue,
                }
                match probe(&outline) {
                    Ok(found) => return Ok(found),
                    Err(now) => seen = now,
                }
            }
        }
    }

    /// How long to wait on `agent`: a real provider's turn takes far longer
    /// than a script's.
    pub(super) fn patience_for(&self, agent: &NetAgent) -> Duration {
        match agent.provider {
            Provider::Real => REAL_PATIENCE,
            Provider::Fake => PATIENCE,
        }
    }

    /// Waits until `host` holds `agent`'s row at `order`: its newest row
    /// is that one or a later one. After it, what the host holds through
    /// `order` is what its store reports, on the origin and on a replica
    /// alike: the rows, not yet their final text, since a streamed row
    /// lands empty and its text in later writes. A test that asserts what
    /// a replica's rows say waits on [`Net::current`] first.
    pub async fn fence(&self, host: &str, agent: &str, order: u64) -> Result<(), NetError> {
        let at = self.agent(agent)?.clone();
        let key = at.key();
        let what = format!("{host} to hold {agent}'s row at order {order}");
        let patience = self.patience_for(&at);
        if self.process(host)?.is_some() {
            return self
                .on_rows(host, &at, &what, patience, |outline| {
                    match outline.newest() {
                        Some(held) if held >= order => Ok(()),
                        Some(held) => Err(format!("newest order {held}")),
                        None => Err("no rows".to_owned()),
                    }
                })
                .await;
        }
        self.on_write(host, &what, patience, move |store| {
            probes::holds_order(store, &key, order)
        })
        .await
    }

    /// Waits until the `k`th turn of `agent` (counting from one) has
    /// ended on its own host, and returns the order of its last row, so
    /// another host can be fenced to it. Counts the ended turn records the
    /// host holds.
    pub async fn turn_ended(&self, agent: &str, k: usize) -> Result<u64, NetError> {
        assert!(k >= 1, "turns count from one");
        let at = self.agent(agent)?.clone();
        let key = at.key();
        let what = format!("{agent}'s turn {k} to end");
        let patience = self.patience_for(&at);
        if self.process(&at.host)?.is_some() {
            return self
                .on_rows(&at.host, &at, &what, patience, |outline| {
                    let ends: Vec<u64> = outline
                        .turns
                        .values()
                        .filter(|turn| turn.ended_at_ms.is_some())
                        .map(|turn| turn.last_order)
                        .collect();
                    ends.get(k - 1)
                        .copied()
                        .ok_or_else(|| format!("{} turns ended", ends.len()))
                })
                .await;
        }
        self.on_write(&at.host, &what, patience, move |store| {
            probes::turn_end(store, &key, k)
        })
        .await
    }

    /// Waits until the input `agent` accepted under `input_id` has
    /// settled on its own host: the row that reflects it exists. Returns
    /// that row's order. A rejected input never settles; rejection is
    /// the answer `send` and `input` return.
    pub async fn input_settled(&self, agent: &str, input_id: &[u8]) -> Result<u64, NetError> {
        let patience = self.patience_of(agent)?;
        self.input_settled_within(agent, input_id, patience).await
    }

    /// How long a wait on `agent` allows by default: longer for a real
    /// provider's.
    pub fn patience_of(&self, agent: &str) -> Result<Duration, NetError> {
        Ok(self.patience_for(self.agent(agent)?))
    }

    /// [`Net::input_settled`] with its own deadline.
    pub async fn input_settled_within(
        &self,
        agent: &str,
        input_id: &[u8],
        patience: Duration,
    ) -> Result<u64, NetError> {
        let at = self.agent(agent)?.clone();
        let key = at.key();
        let what = format!("{agent}'s input {} to settle", hex(input_id));
        if self.process(&at.host)?.is_some() {
            return self
                .on_rows(&at.host, &at, &what, patience, |outline| {
                    outline
                        .items
                        .values()
                        .find(|item| item.input_id == input_id)
                        .map(|item| item.order)
                        .ok_or_else(|| "no row carries it".to_owned())
                })
                .await;
        }
        let input_id = input_id.to_vec();
        self.on_write(&at.host, &what, patience, move |store| {
            probes::settled(store, &key, &input_id)
        })
        .await
    }

    /// Waits until `host` holds what the origin holds for `agent`: caught
    /// up through the origin's newest revision, with the block intact.
    /// Reads both hosts, so it looks again every poll rather than waking
    /// on one host's writes.
    pub async fn current(&self, host: &str, agent: &str) -> Result<(), NetError> {
        let at = self.agent(agent)?.clone();
        self.current_at(host, &at.host, at.key(), agent).await
    }

    /// [`Net::current`] for an agent the net did not declare, as a fleet
    /// lists it: a provider's subagent, which its parent's provider
    /// starts.
    pub async fn current_listed(&self, host: &str, agent: &wire::Agent) -> Result<(), NetError> {
        let origin = self.host_of(&agent.host_id)?;
        let key = AgentKey::new(agent.host_id.clone(), agent.agent_id.clone());
        self.current_at(host, &origin, key, &agent.name).await
    }

    /// The name of the host whose id is `host_id`.
    pub(super) fn host_of(&self, host_id: &[u8]) -> Result<String, NetError> {
        self.hosts
            .values()
            .find(|host| host.info.host_id.as_bytes() == host_id)
            .map(|host| host.info.name.clone())
            .ok_or_else(|| NetError::NoHost(hex(host_id)))
    }

    pub(super) async fn current_at(
        &self,
        host: &str,
        origin: &str,
        key: AgentKey,
        agent: &str,
    ) -> Result<(), NetError> {
        let what = format!("{agent}'s replica at {host} to be current");
        observe::until(&what, || async {
            let newest = {
                let runtime = self.runtime(origin).map_err(|error| error.to_string())?;
                let key = key.clone();
                runtime
                    .read_store(move |store| probes::origin_newest(store, &key))
                    .await
                    .map_err(|error| error.to_string())??
            };
            {
                let runtime = self.runtime(host).map_err(|error| error.to_string())?;
                let key = key.clone();
                runtime
                    .read_store(move |store| probes::replica_current(store, &key, newest))
                    .await
                    .map_err(|error| error.to_string())??;
            }
            self.block_invariant_at(host, origin, &key)
                .await
                .map_err(|error| error.to_string())
        })
        .await?;
        Ok(())
    }

    // --- releases ----------------------------------------------------------

    /// The release feed's address, for a supervised host's config; a
    /// discard address when no host is supervised.
    pub(super) fn feed_url(&self) -> String {
        self.feed
            .as_ref()
            .map_or_else(|| "http://127.0.0.1:9".to_owned(), Feed::url)
    }

    /// Gives a supervised host its own copy of the build under test,
    /// stamped as an old version so any release published later is newer.
    /// A copy, never a link: an update swaps files beside it.
    pub(super) fn install_supervised(&self, host: &str) -> Result<(), NetError> {
        let install = self.hosts[host].dir.join("install");
        std::fs::create_dir_all(&install)?;
        let amux = install.join(os::paths::exe_name("amux"));
        node::release::restamp(&self.binaries.amux(), &amux, SUPERVISED_VERSION)?;
        crate::feed::warm(&amux);
        Ok(())
    }

    /// Publishes the build under test as `version` on `channel`'s feed, to
    /// `rollout` percent of hosts (all when none), or a build that exits at
    /// once when `broken`, and has every supervised host check now rather
    /// than at its hourly check. Answers what each host's supervisor said.
    pub async fn publish_release(
        &self,
        version: &str,
        channel: &str,
        rollout: Option<u8>,
        broken: bool,
    ) -> Result<Ack, NetError> {
        let feed = self.feed.as_ref().ok_or_else(|| NetError::Host {
            host: "feed".to_owned(),
            error: "no host is supervised, so nothing takes releases".to_owned(),
        })?;
        feed.publish(&self.binaries.amux(), version, channel, rollout, broken)
            .map_err(|error| NetError::Host {
                host: "feed".to_owned(),
                error,
            })?;
        let mut answers = Vec::new();
        for (name, host) in &self.hosts {
            if !host.decl.supervised || !host.running {
                continue;
            }
            let data_dir = host.info.data_dir.clone();
            let answer = observe::until(&format!("{name}'s supervisor to take a check"), || {
                let data_dir = data_dir.clone();
                async move {
                    let said = node::supervisor::ask(
                        &data_dir,
                        node::supervisor::Request::Check,
                        Duration::from_secs(20),
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                    // Busy installing or starting: it says to try again.
                    if said.contains("try again") {
                        Err(said)
                    } else {
                        Ok(said)
                    }
                }
            })
            .await?;
            answers.push(format!("{name}: {answer}"));
        }
        Ok(self.ack(format!(
            "{} {version} published on {channel}{}; {}",
            if broken { "a broken" } else { "build" },
            rollout.map(|n| format!(" to {n}%")).unwrap_or_default(),
            if answers.is_empty() {
                "no supervised host is up to check".to_owned()
            } else {
                answers.join("; ")
            }
        )))
    }

    // --- teardown ----------------------------------------------------------

    /// Stops every agent and shuts every daemon down cleanly. The explicit
    /// end of a net; dropping one kills what it can and is for panics.
    pub async fn shutdown(mut self) -> Result<(), NetError> {
        let names: Vec<String> = self.hosts.keys().cloned().collect();
        for name in &names {
            if let Ok(runtime) = self.runtime(name) {
                for id in runtime.live() {
                    let _ = tokio::time::timeout(PATIENCE, runtime.kill_agent(id)).await;
                }
            }
        }
        for name in &names {
            if !self.is_up(name) {
                continue;
            }
            match self.hosts[name].process.clone() {
                Some(process) => {
                    let _ = process.stop().await;
                    // A supervised host whose daemon was killed may still be
                    // starting it again as the stop comes, and a stop that
                    // failed leaves its daemon running: both die here.
                    process.kill_all().await.map_err(|why| NetError::Process {
                        host: name.clone(),
                        why,
                    })?;
                }
                None => self.take_down(name, Down::Restart).await?,
            }
        }
        // Agents of hosts that were down at the end have no daemon to
        // stop them, and a daemon's own kill may not have finished: every
        // agent of the net is found by its lock and ended here.
        kill_agents_in(&self.agents_folders()).await?;
        Ok(())
    }

    /// Every agents folder of the net's hosts ([`agents_folders`]): where
    /// teardown looks for the agents it ends, and nowhere else.
    pub(super) fn agents_folders(&self) -> Vec<PathBuf> {
        self.hosts
            .values()
            .flat_map(|host| agents_folders(&host.info.data_dir))
            .collect()
    }
}
