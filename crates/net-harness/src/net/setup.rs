use super::*;

impl Net {
    // --- setting up ----------------------------------------------------------

    /// As a host set up long ago: setting up dismissed, so a client opens
    /// on home. Its default profile, or the one labelled `profile`.
    pub async fn set_up(&self, host: &str, profile: Option<&str>) -> Result<Ack, NetError> {
        use wire::answer_onboarding_request::Answer;
        let mut door = self.front_door(host).await?;
        let profile_id = match profile {
            None => Vec::new(),
            Some(label) => door
                .list_profiles(wire::ListProfilesRequest {})
                .await
                .map_err(|status| NetError::Refused(Box::new(status)))?
                .into_inner()
                .profiles
                .into_iter()
                .find(|profile| profile.label == label)
                .map(|profile| profile.id)
                .ok_or_else(|| NetError::Host {
                    host: host.to_owned(),
                    error: format!("no profile labelled {label:?}"),
                })?,
        };
        door.answer_onboarding(wire::AnswerOnboardingRequest {
            profile_id,
            answer: Some(Answer::Dismiss(wire::Empty {})),
        })
        .await
        .map_err(|status| NetError::Refused(Box::new(status)))?;
        Ok(self.ack(format!("{host} is set up")))
    }

    /// Approves the browser sign-in showing `code` as `account`, as the
    /// person who opened the approval page and signed in does.
    pub fn approve_sign_in(&self, code: &str, account: &str) -> Result<Ack, NetError> {
        let relay = self.relay()?;
        if !relay.device_codes().iter().any(|started| started == code) {
            return Err(NetError::Host {
                host: "relay".to_owned(),
                error: format!(
                    "no sign-in shows {code}; started: {:?}",
                    relay.device_codes()
                ),
            });
        }
        if relay.user(account).is_none() {
            return Err(TopologyError::UnknownAccount {
                host: "relay".to_owned(),
                account: account.to_owned(),
            }
            .into());
        }
        relay.approve_device(code, account);
        Ok(self.ack(format!("{code} approved as {account}")))
    }

    /// Answers the account a paired host offered `host`'s profile, once
    /// one is offered: what the offer named, and the profile after.
    pub async fn answer_offer(
        &self,
        host: &str,
        accept: bool,
    ) -> Result<(wire::SignInOffer, wire::Profile), NetError> {
        let refused = |status: tonic::Status| NetError::Refused(Box::new(status));
        let mut admin = self.admin(host).await?;
        let mut offers = admin
            .subscribe_sign_in_offers(wire::SubscribeSignInOffersRequest {})
            .await
            .map_err(refused)?
            .into_inner();
        let offer = tokio::time::timeout(PATIENCE, async {
            loop {
                match offers.message().await {
                    Ok(Some(said)) => {
                        if let Some(offer) = said.offers.into_iter().next() {
                            return Ok(offer);
                        }
                    }
                    Ok(None) => return Err("the offers stream ended".to_owned()),
                    Err(status) => return Err(status.message().to_owned()),
                }
            }
        })
        .await
        .map_err(|_| NetError::Host {
            host: host.to_owned(),
            error: "no paired host offered an account".to_owned(),
        })?
        .map_err(|error| NetError::Host {
            host: host.to_owned(),
            error,
        })?;
        let profile = admin
            .answer_sign_in_offer(wire::AnswerSignInOfferRequest {
                host_id: offer.host_id.clone(),
                accept,
            })
            .await
            .map_err(refused)?
            .into_inner()
            .profile
            .expect("an answered offer names the profile");
        Ok((offer, profile))
    }

    /// Answers the ask `host` shows, once a device asks to pair with it, as
    /// the person there pressing They Match or Not Now: the ask, with the
    /// number both devices show. A yes answers once the two are paired.
    pub async fn answer_ask(&self, host: &str, pair: bool) -> Result<wire::WaitingAsk, NetError> {
        use crate::pairing::{NO, YES};
        let refused = |status: tonic::Status| NetError::Refused(Box::new(status));
        let mut pairer = self.pairer(host).await?;
        let ask = tokio::time::timeout(PATIENCE, pairer.asked())
            .await
            .map_err(|_| NetError::Host {
                host: host.to_owned(),
                error: "no device asked to pair with it".to_owned(),
            })?
            .map_err(refused)?;
        pairer
            .answer(&ask.token, if pair { YES } else { NO })
            .await
            .map_err(refused)?;
        Ok(ask)
    }

    /// The person on `host` offers its account to the device it trusts as
    /// `to`, as the "Also sign in" choice does after pairing: the device is
    /// a host of the net, or one outside it by the name it paired with;
    /// with none, the one device outside the net `host` trusts. Answers the
    /// device as `host` trusts it.
    pub async fn offer_sign_in(
        &self,
        host: &str,
        to: Option<&str>,
    ) -> Result<wire::Peer, NetError> {
        let refused = |status: tonic::Status| NetError::Refused(Box::new(status));
        let in_net = |id: &[u8]| {
            self.hosts
                .values()
                .any(|net| net.info.host_id.as_bytes() == id)
        };
        let wanted = to.and_then(|to| self.host(to).ok().map(|net| net.host_id));
        let mut admin = self.admin(host).await?;
        let peers = admin
            .list_peers(wire::ListPeersRequest {})
            .await
            .map_err(refused)?
            .into_inner()
            .peers;
        let mut matching = peers.into_iter().filter(|peer| match (to, &wanted) {
            (_, Some(id)) => peer.host_id == id.as_bytes(),
            (Some(to), None) => peer.name == to,
            (None, None) => !in_net(&peer.host_id),
        });
        let peer = match (matching.next(), matching.next()) {
            (Some(peer), None) => peer,
            (found, _) => {
                return Err(NetError::Host {
                    host: host.to_owned(),
                    error: match found {
                        Some(_) => format!("{host} trusts more than one device outside the net"),
                        None => format!("{host} trusts no device {to:?}"),
                    },
                });
            }
        };
        admin
            .offer_sign_in(wire::OfferSignInRequest {
                host_id: peer.host_id.clone(),
            })
            .await
            .map_err(refused)?;
        Ok(peer)
    }

    /// A person on `from` starts an agent named `name` on `host`, as a
    /// client there does: the host's name resolved among those `from`
    /// knows, and the create addressed to it, which `from` carries there.
    pub async fn create_from(
        &self,
        from: &str,
        host: &str,
        name: &str,
    ) -> Result<wire::Agent, NetError> {
        let work = self.host(host)?.work.to_string_lossy().into_owned();
        let person = self.person(from).await?;
        let at = person.inventory().resolve_host(host).await?;
        Ok(person
            .host(at.host_id())
            .agents()
            .create(wire::CreateAgentRequest {
                agent_id: Uuid::new_v4().as_bytes().to_vec(),
                name: Some(name.to_owned()),
                folder: work,
                provider: "claude".into(),
                ..wire::CreateAgentRequest::default()
            })
            .await?)
    }

    /// The host's setting up as its daemon keeps it, and its settings.
    pub async fn onboarding(
        &self,
        host: &str,
    ) -> Result<(wire::Onboarding, wire::Settings), NetError> {
        let refused = |status: tonic::Status| NetError::Refused(Box::new(status));
        let mut door = self.front_door(host).await?;
        let onboarding = door
            .subscribe_onboarding(wire::SubscribeOnboardingRequest::default())
            .await
            .map_err(refused)?
            .into_inner()
            .message()
            .await
            .map_err(refused)?
            .and_then(|response| response.onboarding)
            .ok_or_else(|| NetError::Host {
                host: host.to_owned(),
                error: "the onboarding stream ended".to_owned(),
            })?;
        let settings = door
            .get_settings(wire::GetSettingsRequest {})
            .await
            .map_err(refused)?
            .into_inner()
            .settings
            .expect("settings are answered");
        Ok((onboarding, settings))
    }

    /// Changes what `account` has bought, and has each host signed in to
    /// it learn that at once, as the host where a purchase or a
    /// cancellation happened does: an in-process host asks for its
    /// entitlement over its relay link. A process host's daemon offers no
    /// socket that asks it to, so its profile is signed out and in again,
    /// which forgets the relay token it keeps between launches and dials
    /// the relay afresh for a credential of the new tier; its relay link
    /// drops for that moment.
    pub async fn set_tier(&mut self, account: &str, tier: TierDecl) -> Result<Ack, NetError> {
        self.relay()?.set_tier(account, tier.into());
        if let Some(declared) = self.topology.relay.as_mut() {
            for known in declared
                .accounts
                .iter_mut()
                .filter(|known| known.name == account)
            {
                known.tier = tier;
            }
        }
        let up: Vec<String> = self
            .hosts
            .keys()
            .filter(|name| self.is_up(name))
            .cloned()
            .collect();
        let wanted = match tier {
            TierDecl::Pro => wire::Tier::Pro,
            TierDecl::Free => wire::Tier::Free,
        };
        let mut told = Vec::new();
        for host in up {
            let profile = self.host(&host)?.profile;
            let info = self
                .front_door(&host)
                .await?
                .list_profiles(wire::ListProfilesRequest {})
                .await
                .map_err(|status| NetError::Refused(Box::new(status)))?
                .into_inner()
                .profiles
                .into_iter()
                .find(|info| info.id == profile.as_bytes());
            // Only a host whose relay link is up has anything to learn now;
            // any other learns the tier when its link comes up.
            if !info.is_some_and(|info| {
                info.account_name == account && info.relay_connected().is_some()
            }) {
                continue;
            }
            if self.process(&host)?.is_none() {
                self.edge(&host)?
                    .refresh_entitlement()
                    .await
                    .map_err(|error| NetError::Host {
                        host: host.clone(),
                        error,
                    })?;
            } else {
                self.admin(&host)
                    .await?
                    .sign_out(wire::SignOutRequest {})
                    .await
                    .map_err(|status| NetError::Refused(Box::new(status)))?;
                self.sign_in(&host, account).await?;
            }
            let what = format!("{host}'s relay link on {tier:?}");
            observe::until(&what, || async {
                let info = self
                    .front_door(&host)
                    .await
                    .map_err(|error| error.to_string())?
                    .list_profiles(wire::ListProfilesRequest {})
                    .await
                    .map_err(|status| status.message().to_owned())?
                    .into_inner()
                    .profiles
                    .into_iter()
                    .find(|info| info.id == profile.as_bytes());
                let seen = info.as_ref().map(|info| &info.cloud);
                (info
                    .as_ref()
                    .and_then(wire::Profile::relay_connected)
                    .map(wire::RelayConnected::tier)
                    == Some(wanted))
                .then_some(())
                .ok_or_else(|| format!("cloud {seen:?}"))
            })
            .await?;
            told.push(host);
        }
        Ok(self.ack(format!(
            "{account} is on {tier:?}{}",
            if told.is_empty() {
                String::new()
            } else {
                format!("; {} learned it", told.join(", "))
            }
        )))
    }

    /// The address of a gate in front of `host`'s LAN listener, started
    /// the first time it is asked for. A client that dials it instead of
    /// the host reaches the host through a network the net can slow down
    /// or make lossy with [`Net::set_lan_faults`]; the host's own address
    /// stays as it was, so a pairing link has to be rewritten to name the
    /// gate. Only a running host with a LAN listener has one.
    pub async fn lan_gate(&mut self, host: &str) -> Result<SocketAddr, NetError> {
        let port = self.lan_port(host).map_err(|_| NetError::Host {
            host: host.to_owned(),
            error: "has no LAN listener to gate".to_owned(),
        })?;
        Ok(self.lan.front(
            host,
            Some(SocketAddr::new(loopback(&self.hosts[host].decl), port)),
            self.client_ip,
        )?)
    }

    /// The SSH target that reaches `host`: give it to a peer as its way
    /// there. The stand-in on the PATH runs the far host's `amux` for it.
    pub fn ssh_target(&self, host: &str) -> Result<String, NetError> {
        Ok(self.host(host)?.dir.to_string_lossy().into_owned())
    }

    /// Puts an imitated router of `kind` in front of `host`'s link socket,
    /// now if it runs and on every start after; its links migrate onto the
    /// router's public port. In-process hosts only.
    pub fn set_router(&mut self, host: &str, kind: RouterKind) -> Result<Ack, NetError> {
        self.in_process(host, "a router in front of the link socket")?;
        self.hosts
            .get_mut(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?
            .decl
            .router = Some(kind);
        if self.is_up(host) {
            self.put_behind(host, Router::new(kind, ROUTER_IDLE)?)?;
        }
        Ok(self.ack(format!("{host} behind a {kind:?} router")))
    }

    /// Puts the running daemon of `host` behind `router`, cutting off the
    /// socket it had on any earlier one.
    pub(super) fn put_behind(&mut self, host: &str, router: Arc<Router>) -> Result<(), NetError> {
        let attached = crate::router::Attached::new(router.clone());
        self.edge(host)?.rebind(attached.clone())?;
        let held = self.hosts.get_mut(host).expect("the host");
        if let Some(earlier) = held.attached.replace(attached) {
            earlier.cut();
        }
        held.router = Some(router);
        Ok(())
    }

    /// Moves `host` onto another network, as a phone leaving Wi-Fi does: its
    /// link socket is rebound to a fresh port, or behind a fresh router of
    /// the same kind with new public ports, its links migrate, and its path
    /// machines are told as a phone's are. In-process hosts that run only.
    pub fn change_network(&mut self, host: &str) -> Result<Ack, NetError> {
        self.in_process(host, "changing the network under the link socket")?;
        let edge = self.edge(host)?;
        let decl = self.hosts[host].decl.clone();
        let to = match decl.router {
            Some(kind) => {
                let router = Router::new(kind, ROUTER_IDLE)?;
                let to = node::socket::Datagrams::local_addr(router.as_ref())?;
                self.put_behind(host, router)?;
                to
            }
            None => {
                let substrate = node::socket::LinkSocket::bind_dual_stack(
                    SocketAddr::new(loopback(&decl), 0),
                    None,
                )?;
                let to = substrate.local_addr()?;
                edge.rebind(substrate)?;
                to
            }
        };
        // As a phone's runtime hears from its path monitor: every path
        // machine probes its paths again from the new network.
        let told = edge.network_changed()?;
        Ok(self.ack(format!(
            "{host} moved to another network, now at {to}; {told} path machines told"
        )))
    }

    /// The path carrying `host`'s link to `peer` now, by `host`'s link log:
    /// the path its last line for the peer names, or none once none of its
    /// running daemon's links to the peer is up. A host can hold several
    /// links to one peer, as a server holds the link of a phone's killed
    /// process until it times out beside the next process's, and one path
    /// carries them all; the old link going down leaves the new one up.
    pub fn carrying_path(
        &self,
        host: &str,
        peer: &str,
    ) -> Result<Option<node::link_log::PathKind>, NetError> {
        use node::link_log::LinkTransition;
        let peer = self.host(peer)?.host_id;
        let ended = self.hosts[host].ended_runs_logged;
        let (mut up, mut path) = (0usize, None);
        for event in self.link_log(host)?.iter().skip(ended) {
            if event.peer != peer {
                continue;
            }
            match event.event {
                LinkTransition::Up => {
                    up += 1;
                    path = Some(event.path);
                }
                LinkTransition::PathChanged => path = Some(event.path),
                LinkTransition::Down => up = up.saturating_sub(1),
                LinkTransition::CaughtUp => {}
            }
        }
        Ok(path.filter(|_| up > 0))
    }

    /// Notes that `host`'s daemon has ended: every line its log holds now
    /// is of a run that is gone.
    pub(super) fn run_ended(&mut self, host: &str) -> Result<(), NetError> {
        let logged = self.link_log(host)?.len();
        self.hosts
            .get_mut(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?
            .ended_runs_logged = logged;
        Ok(())
    }

    /// What the gate in front of `host`'s LAN listener does to each
    /// datagram from now on: delay, loss, or neither.
    pub fn set_lan_faults(&self, host: &str, faults: Faults) -> Result<Ack, NetError> {
        if !self.lan.has_front(host) {
            return Err(NetError::Host {
                host: host.to_owned(),
                error: "has no LAN gate; ask for one first".to_owned(),
            });
        }
        self.lan.set_front_faults(host, faults);
        Ok(self.ack(format!("{host}'s LAN gate: {}", faults.describe())))
    }

    /// A gate in front of the relay's QUIC carrier, which a client outside
    /// the net dials in the relay's place so its packets can be delayed or
    /// lost; the same gate on every ask.
    pub async fn relay_gate(&mut self) -> Result<SocketAddr, NetError> {
        if let Some(gate) = &self.relay_gate {
            return Ok(gate.addr());
        }
        let gate = match self.client_ip {
            Some(ip) => self.relay()?.gate_on(ip)?,
            None => self.relay()?.gate().await?,
        };
        let addr = gate.addr();
        self.relay_gate = Some(gate);
        Ok(addr)
    }

    /// Takes UDP away from the host's way to the relay, or gives it back:
    /// datagrams through its gate are dropped both ways while blocked.
    pub fn block_udp(&self, host: &str, blocked: bool) -> Result<Ack, NetError> {
        let gate = self
            .udp
            .get(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?;
        gate.block(blocked);
        Ok(self.ack(format!(
            "UDP to the relay {} for {host}",
            if blocked { "blocked" } else { "open" }
        )))
    }

    /// Makes `a` forget `b`, as unpairing does: `b`'s key leaves `a`'s
    /// trust store and the links between them close.
    pub async fn untrust(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        let peer = self.host(b)?.host_id;
        if self.process(a)?.is_some() {
            self.admin(a)
                .await?
                .unpair(wire::UnpairRequest {
                    host_id: peer.as_bytes().to_vec(),
                    others_too: false,
                })
                .await
                .map_err(|status| NetError::Refused(Box::new(status)))?;
            return Ok(self.ack(format!("{a} no longer trusts {b}")));
        }
        self.edge(a)?
            .unpair(peer.as_bytes(), false)
            .await
            .map_err(|error| NetError::Host {
                host: a.to_owned(),
                error: error.message().to_owned(),
            })?;
        Ok(self.ack(format!("{a} no longer trusts {b}")))
    }

    /// Takes a host's daemon down. Its links drop as its sockets would, and
    /// this returns once nothing of that run is left in the process.
    pub(super) async fn take_down(&mut self, name: &str, how: Down) -> Result<(), NetError> {
        let host = self
            .hosts
            .get_mut(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?;
        let daemon = host
            .daemon
            .take()
            .ok_or_else(|| NetError::Down(name.to_owned()))?
            .into_inner()
            .unwrap_or_else(|poison| poison.into_inner());
        host.runtime = Weak::new();
        // Whatever of the daemon outlives it in this process hears and
        // sends nothing on its router from now on: a crash at once, a clean
        // stop once its last words are out.
        let attached: Vec<Arc<crate::router::Attached>> = host
            .attached
            .take()
            .into_iter()
            .chain(
                host.others
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .values()
                    .map(|behind| behind.attached.clone()),
            )
            .collect();
        for ((a, b), link) in &mut self.links {
            if a == name || b == name {
                link.live = None;
            }
        }
        let runs: Vec<Weak<ProfileRuntime>> =
            daemon.profiles().iter().map(Arc::downgrade).collect();
        let closes: Vec<_> = daemon.profiles().iter().map(|run| run.closed()).collect();
        if how != Down::Crash {
            let host_id = host.info.host_id;
            let stop = async {
                match how {
                    Down::Stop => daemon.stop_for_good().await,
                    _ => daemon.shutdown().await,
                }
            };
            let stop = stop.instrument(crate::link_log::stopping(host_id));
            tokio::time::timeout(PATIENCE, stop)
                .await
                .map_err(|_| Stuck::Deadline {
                    what: format!("{name}'s clean stop"),
                    waited: PATIENCE,
                    seen: crate::link_log::stop_step(host_id)
                        .map_or("no step begun".to_owned(), |step| format!("stuck {step}")),
                })??;
            for attached in attached {
                attached.cut();
            }
        } else {
            for attached in attached {
                attached.cut();
            }
            drop(daemon);
        }
        observe::until(&format!("{name}'s runtime to be gone"), || {
            let live = runs.iter().filter(|run| run.upgrade().is_some()).count();
            async move {
                (live == 0)
                    .then_some(())
                    .ok_or_else(|| format!("{live} runtime references live"))
            }
        })
        .await?;
        // The runtime can be gone with its store still open, closing when
        // the core's step ends. A store closing late writes its WAL into
        // its file, so a host taken down to have its store replaced, as a
        // rewind does, waits for the close.
        tokio::time::timeout(PATIENCE, futures_util::future::join_all(closes))
            .await
            .map_err(|_| Stuck::Deadline {
                what: format!("{name}'s stores to close"),
                waited: PATIENCE,
                seen: "a store still open".to_owned(),
            })?;
        self.run_ended(name)
    }
}
