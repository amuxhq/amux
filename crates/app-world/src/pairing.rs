//! Devices finding each other, pairing and parting, answered by what
//! answers in the node over the devices' own cores. What stands in for the
//! outside is how one reaches another: the local network a test puts two
//! on, and an SSH that asks what a test has it ask.

use std::collections::BTreeMap;
use std::future::{pending, poll_fn};
use std::net::{IpAddr, SocketAddr};
use std::task::Poll;

use app_core::kit::{Request, Response};
use daemon_core::host_set::Candidate;
use daemon_core::pairing::{Asking, INVITATION_SECRET_LEN, OverSsh, PairFailure};
use daemon_core::payload::{self, CallError, ClientRequest};
use daemon_core::trust::{PUBKEY_LEN, Reachability, TrustStore};
use daemon_core::{CallId, Daemon, HostId, Input};
use futures_util::stream::{LocalBoxStream, StreamExt as _, poll_fn as stream_of};
use models::net::address_of;
use node::handle::{Host as _, worked_out};
use node::pairing::{self, Known, Pairs, Reached};
use uuid::Uuid;
use wire::add_over_ssh_request::Of;
use wire::add_over_ssh_response::News;
use wire::pairing_error::Reason;
use wire::{AddFailed, AddFailure, AddStage, ErrorCode};

use crate::carry::{Answering, Written};
use crate::here::Here;
use crate::inside::{Device, Inside};
use crate::install;

impl Device {
    /// What it shows a device it is to pair with.
    pub(crate) fn shown(&self) -> wire::PairingIdentity {
        wire::PairingIdentity {
            host_id: self.shell.id.0.to_vec(),
            pubkey: self
                .shell
                .id
                .0
                .iter()
                .copied()
                .cycle()
                .take(PUBKEY_LEN)
                .collect(),
            name: self.shell.name(),
            platform: self.shell.install.platform() as i32,
        }
    }
}

/// A machine a person reaches over SSH from another, under its own name.
pub(crate) struct Ssh {
    from: usize,
    to: usize,
    /// What ssh asks its person first, and the one reply it takes.
    asks: Vec<(String, String)>,
}

impl Inside {
    /// Makes sure a connection can be made between the two.
    pub(crate) fn connect(&mut self, a: usize, b: usize) {
        let between = |l| [(a, b), (b, a)].contains(&self.net.link_ends(l));
        if !(0..self.net.links()).any(between) {
            self.net.add_link(a, b);
        }
    }

    pub(crate) fn nearby(&mut self, a: usize, b: usize) {
        self.near.push((a, b));
        self.look_around();
    }

    /// The daemon of every device on a local network hears who else is. Each
    /// profile of a device is a host of its own there.
    pub(crate) fn look_around(&mut self) {
        let near: Vec<_> = self
            .near
            .iter()
            .flat_map(|&(a, b)| [(a, b), (b, a)])
            .collect();
        let mut found = BTreeMap::<usize, Vec<Candidate>>::new();
        for (a, b) in near {
            let [here, there] = [a, b].map(|at| {
                let install = self.devices[at].shell.install.clone();
                self.of_install(&install)
            });
            for &at in &here {
                for &other in &there {
                    self.connect(at, other);
                    let shown = self.devices[other].shown();
                    let host = self.devices[other].shell.id;
                    found.entry(at).or_default().push(Candidate {
                        host,
                        platform: shown.platform(),
                        name: shown.name,
                        addrs: vec![address_of(host).to_string()],
                    });
                }
            }
        }
        for (at, found) in found {
            self.net.feed(at, Input::Candidates { found });
        }
        self.heard_net();
    }

    pub(crate) fn reaches_over_ssh(&mut self, from: usize, to: usize, asks: &[(&str, &str)]) {
        self.connect(from, to);
        let asks = asks
            .iter()
            .map(|(asks, takes)| ((*asks).to_owned(), (*takes).to_owned()));
        let asks = asks.collect();
        self.ssh.push(Ssh { from, to, asks });
    }
}

impl Pairs for Here {
    type Answers = LocalBoxStream<'static, Result<payload::Response, CallError>>;
    /// The device at the far end.
    type Line = usize;

    async fn calls(&self, request: ClientRequest) -> (CallId, Self::Answers) {
        let (call, said) = self.opens(request);
        (call, said.boxed_local())
    }

    fn trusted<R>(&self, read: impl FnOnce(&TrustStore) -> R) -> R {
        let read = self.look(|inside| {
            let read = |daemon: &Daemon| read(daemon.trust());
            inside.net.with_daemon(self.at, read)
        });
        read.expect("a daemon that answers runs")
    }

    fn shown(&self) -> wire::PairingIdentity {
        self.look(|inside| inside.devices[self.at].shown())
    }

    fn listed(&self) -> Vec<SocketAddr> {
        vec![self.address()]
    }

    fn reached(&self) -> Reached {
        let address = self.address();
        let IpAddr::V4(addr) = address.ip() else {
            unreachable!("a device here has an IPv4 address");
        };
        Reached {
            page: "https://amux.sh".to_owned(),
            port: address.port(),
            addrs: vec![addr],
            typed: vec![address],
        }
    }

    fn secret(&self) -> [u8; INVITATION_SECRET_LEN] {
        self.look(|inside| inside.rng.bytes())
    }

    async fn dial(&self, addr: SocketAddr, within_ms: u64) -> Result<usize, PairFailure> {
        self.reach(within_ms, |inside, at| {
            let there = |device: &Device| address_of(device.shell.id) == addr;
            let far = inside.devices.iter().position(there)?;
            inside.net.reaches(at, far).then_some(far)
        })
        .await
    }

    async fn dial_through(
        &self,
        host: HostId,
        forwarder: HostId,
        within_ms: u64,
    ) -> Result<usize, PairFailure> {
        self.reach(within_ms, |inside, at| {
            let find = |id| {
                inside
                    .devices
                    .iter()
                    .position(|device| device.shell.id == id)
            };
            let (through, far) = (find(forwarder)?, find(host)?);
            let carried = inside.net.reaches(at, through) && inside.net.reaches(through, far);
            carried.then_some(far)
        })
        .await
    }

    async fn ask_over(&self, far: usize, asking: Asking) -> PairFailure {
        let back = Reachability::Direct {
            addrs: vec![self.address()],
        };
        let asked = self.act(|inside| {
            let shown = inside.devices[far].shown();
            inside.net.ask_peer(self.at, asking, far, shown, Some(back))
        });
        poll_fn(|_| {
            let fell = self.look(|inside| inside.net.fell_through(self.at, asked));
            fell.map_or(Poll::Pending, Poll::Ready)
        })
        .await
    }

    async fn over_ssh(&self, known: Known) -> Vec<wire::SshMachine> {
        self.look(|inside| {
            let reached = inside.ssh.iter().filter(|ssh| ssh.from == self.at);
            let names = reached.map(|ssh| inside.devices[ssh.to].shell.install.name.clone());
            let new = names.filter(|name| !known.has(name));
            new.map(|name| wire::SshMachine {
                target: name.clone(),
                name,
                user: "person".to_owned(),
                in_config: true,
                ..wire::SshMachine::default()
            })
            .collect()
        })
    }

    async fn sleep(&self, ms: u64) {
        let until = self.now_ms() + ms as i64;
        self.waits(until, |_| None::<()>).await;
    }

    // The net lets go of an unpaired device's links as the core forgets it.
    async fn let_go(&self, host: HostId) {
        let offers = self.shell.sign_ins.borrow();
        offers.forget(Uuid::from_bytes(host.0));
    }
}

impl Here {
    fn address(&self) -> SocketAddr {
        self.look(|inside| address_of(inside.devices[self.at].shell.id))
    }

    /// The device `to` finds from here, once there is a way to it.
    async fn reach(
        &self,
        within_ms: u64,
        to: impl Fn(&Inside, usize) -> Option<usize>,
    ) -> Result<usize, PairFailure> {
        let until = self.now_ms() + within_ms as i64;
        let far = self.waits(until, |inside| to(inside, self.at)).await;
        far.ok_or_else(|| PairFailure::new(Reason::Unreachable, "nothing answered"))
    }
}

/// The asks waiting in any profile of the device, now and whenever they
/// move.
pub(crate) fn asks(here: Here) -> Answering {
    let mut said = None;
    Box::pin(stream_of(move |_| {
        let asks = here.look(|inside| {
            let profiles = inside.of_install(&here.shell.install).into_iter();
            let asks = profiles.filter_map(|at| {
                let read = |daemon: &Daemon| daemon.pairing().status().ask.clone();
                let ask = inside.net.with_daemon(at, read)??;
                let profile = Uuid::from_bytes(inside.devices[at].shell.id.0);
                Some(pairing::waiting_ask(profile, ask))
            });
            asks.collect::<Vec<_>>()
        });
        let now = wire::SubscribeAsksResponse { asks };
        if said.as_ref() == Some(&now) {
            return Poll::Pending;
        }
        said = Some(now.clone());
        Poll::Ready(Some(Ok(Response::PairingAsks(Box::new(now)))))
    }))
}

/// Answers an ask in the profile it waits in.
pub(crate) async fn answer_ask(
    here: &Here,
    request: wire::AnswerAskRequest,
) -> Result<wire::AnswerAskResponse, wire::Error> {
    let profile = install::there(here, &request.profile_id)?;
    let at = here.look(|inside| inside.device_of(profile));
    let there = Here::new(here.place, at.expect("the profile is there"));
    pairing::answer_ask(&there, request).await
}

pub(crate) fn ask_to_pair(here: Here, request: wire::AskToPairRequest) -> Answering {
    match pairing::ask_to_pair(Box::new(here), request) {
        Ok(news) => Box::pin(news.map(|said| Ok(Response::AskToPair(Box::new(said?))))),
        Err(error) => refused(error),
    }
}

pub(crate) fn invite(here: Here, request: wire::InviteRequest) -> Answering {
    match pairing::invite(Box::new(here), request) {
        Ok(news) => Box::pin(news.map(|said| Ok(Response::Invite(Box::new(said?))))),
        Err(error) => refused(error),
    }
}

fn refused(error: wire::Error) -> Answering {
    Box::pin(futures_util::stream::iter([Err(error)]))
}

/// Adds the machine the first request names over SSH. The two ends are the
/// devices' own cores; ssh between them, and what amux at the far end says
/// of itself, are made up here, and tell what the node's own session tells.
pub(crate) fn add_over_ssh(
    here: Here,
    request: wire::AddOverSshRequest,
    written: Written,
) -> Answering {
    let Some(Of::Add(machine)) = request.of else {
        return refused(wire::Error::new(
            ErrorCode::InvalidArgument,
            "name the machine to add first",
        ));
    };
    Box::pin(
        worked_out(async move |events| {
            let tell = async |news| {
                let news = wire::AddOverSshResponse { news: Some(news) };
                let _ = events.send(Ok(news)).await;
            };
            if let Err(failed) = add(&here, &machine, &written, &tell).await {
                tell(News::Failed(failed)).await;
            }
        })
        .map(|said| Ok(Response::AddOverSsh(Box::new(said?)))),
    )
}

async fn add(
    here: &Here,
    machine: &wire::AddMachine,
    written: &Written,
    tell: &impl AsyncFn(News),
) -> Result<(), AddFailed> {
    let failed = |stage: AddStage, message: String| AddFailed {
        stage: stage as i32,
        reason: AddFailure::Unspecified as i32,
        message,
    };
    tell(News::Doing(AddStage::Connect as i32)).await;
    let found = here.look(|inside| {
        // Who it signs in as is ssh's to use; the rest names the machine.
        let host = machine.target.rsplit('@').next().unwrap_or_default();
        let named =
            |ssh: &&Ssh| ssh.from == here.at && inside.devices[ssh.to].shell.install.name == host;
        let ssh = inside.ssh.iter().find(named)?;
        Some((ssh.to, ssh.asks.clone()))
    });
    let Some((far, asks)) = found else {
        let message = format!("ssh: Could not resolve hostname {}", machine.target);
        return Err(failed(AddStage::Connect, message));
    };
    for (text, takes) in asks {
        let secret = !text.contains("(yes/no");
        tell(News::Question(wire::SshQuestion { text, secret })).await;
        if reply(written).await != takes {
            let message = "Permission denied, please try again.".to_owned();
            return Err(failed(AddStage::Connect, message));
        }
    }
    let there = Here::new(here.place, far);
    let account = |device: &Here| {
        let account = device.shell.account.clone();
        account.session_token()?;
        account.record()?.email
    };
    let own = account(&there);
    tell(News::Found(wire::SshFound {
        version: "1.0.0".to_owned(),
        account: own.clone().unwrap_or_default(),
        ..wire::SshFound::default()
    }))
    .await;
    tell(News::Doing(AddStage::Start as i32)).await;
    tell(News::Doing(AddStage::Pair as i32)).await;
    let addrs = |device: &Here| device.listed().iter().map(ToString::to_string).collect();
    let refused = |error: wire::Error| failed(AddStage::Pair, error.message);
    let from_here = OverSsh {
        addrs: addrs(here),
        ..OverSsh::default()
    };
    (pairing::pair_over_ssh(&there, here.shown(), from_here).await).map_err(refused)?;
    let to_there = OverSsh {
        target: Some(machine.target.clone()),
        addrs: addrs(&there),
        introduce: machine.introduce,
    };
    (pairing::pair_over_ssh(here, there.shown(), to_there).await).map_err(refused)?;
    let (peer, others): (Vec<_>, Vec<_>) = pairing::list_peers(here)
        .into_iter()
        .partition(|peer| peer.host_id == there.shown().host_id);
    let others = others.into_iter().filter(|_| machine.introduce);
    if let (true, None, Some(email)) = (machine.sign_in, own, account(here)) {
        tell(News::Doing(AddStage::SignIn as i32)).await;
        let session_token = here.look(|inside| inside.cloud.session(&email));
        let request = wire::BindProfileRequest {
            profile_id: Some(there.shell.id.0.to_vec()),
            cloud_url: crate::cloud::SERVICE.to_owned(),
            session_token,
            adopt_non_pristine: true,
        };
        let signed_in = there.bind(request).await;
        signed_in.map_err(|error| failed(AddStage::SignIn, error.message))?;
    }
    tell(News::Added(wire::AddedMachine {
        peer: peer.into_iter().next(),
        run_there: String::new(),
        others: others.map(|peer| peer.name).collect(),
    }))
    .await;
    Ok(())
}

/// What the person at the app replies next.
async fn reply(written: &Written) -> String {
    let next = poll_fn(|_| {
        written
            .borrow_mut()
            .pop_front()
            .map_or(Poll::Pending, Poll::Ready)
    });
    match next.await {
        Request::AddOverSsh(request) => match request.of {
            Some(Of::Reply(reply)) => reply,
            // The node reads nothing else once it has begun.
            _ => pending().await,
        },
        other => unreachable!("{:?} was written to an SSH session", other.kind()),
    }
}
