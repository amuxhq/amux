//! Answering `MachineService` on the service's socket, and what happens
//! without being asked: getting the image and the tools ready, and putting
//! machines to sleep that say they are done.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use futures_util::StreamExt as _;
use futures_util::stream::BoxStream;
use semver::Version;
use tokio::io::AsyncReadExt as _;
use tokio::net::{UnixListener, UnixStream};
use tokio::task::JoinSet;
use tonic::{Request, Response, Status, Streaming};
use wire::machine_service_server::MachineService;
use wire::{
    CreateVirtualMachineRequest, CreateVirtualMachineResponse, DeleteMachineCopyRequest,
    DeleteMachineCopyResponse, DeleteVirtualMachineRequest, DeleteVirtualMachineResponse,
    DescribeMachinesRequest, DescribeMachinesResponse, HoldVirtualMachineRequest,
    HoldVirtualMachineResponse, ListMachinesRequest, ListMachinesResponse, MachineCopy,
    MachineLimits, MachinePower, MachineSize, RunInMachineRequest, RunInMachineResponse,
    SaveMachineCopyRequest, SaveMachineCopyResponse, SetMachineLimitsRequest,
    SetMachineLimitsResponse, SleepMachinesRequest, SleepMachinesResponse,
    StartVirtualMachineRequest, StartVirtualMachineResponse, StopVirtualMachineRequest,
    StopVirtualMachineResponse, TurnOffMachinesRequest, TurnOffMachinesResponse,
    UpdateMachineServiceRequest, UpdateMachineServiceResponse, VirtualMachine,
};

use crate::machine::{Size, clear};
use crate::service::{Done, FIRECRACKER, Failed, Looked, Power, Service, TOOLS_EVERY, Told};
use crate::{guest, host, image, setup, tools};

/// Often enough that a machine writing as fast as it can doesn't fill what
/// is kept free in between.
const LOOK_AT_ROOM_EVERY: Duration = Duration::from_secs(1);
const LOOK_AT_NETWORK_EVERY: Duration = Duration::from_secs(60);
/// And that one that takes memory as fast as it can doesn't.
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// How far a machine's clock may be from this computer's.
const OFF_BY: Duration = Duration::from_secs(1);
/// How long after a download failed it is tried again.
const TRY_AGAIN: Duration = Duration::from_secs(60);
/// The most links a machine has open at once. It needs one; the last may be
/// a moment in going as it dials the next.
const OPEN_LINKS: usize = 4;
/// How much of a link is read at a time.
const BUFFER: usize = 256 * 1024;

/// Runs a server's service until it is killed or told to end. Its machines
/// don't notice, unless the server goes down: then they are put to sleep.
/// `version` is which amux this is.
pub async fn serve(version: Version) -> Result<()> {
    let open = || {
        let root = Path::new(setup::ROOT);
        setup::mount_pool(root)?;
        let fingerprint = host::fingerprint(FIRECRACKER)?;
        Service::open(root, fingerprint, |store, config| {
            Ok(Arc::new(host::Server::ready(store, config.network)?))
        })
    };
    let service = tokio::task::spawn_blocking(open).await??;
    let socket = listen_on(Path::new(vm_core::SOCKET), service.config().owner)?;
    tokio::select! {
        answered = answer_on(socket, service.clone(), version) => answered,
        told = os::signal::terminated() => {
            told?;
            let end = move || {
                if host::is_going_down() {
                    service.sleep_all();
                }
                // What a machine still runs for somebody would be waited for.
                std::process::exit(0)
            };
            tokio::task::spawn_blocking(end).await?
        }
    }
}

/// The service's socket, for the account whose id is `owner`. Whoever asks
/// from here on is answered once the service is.
pub fn listen_on(socket: &Path, owner: u32) -> Result<UnixListener> {
    clear(socket)?;
    let listener = UnixListener::bind(socket).context("the service's socket")?;
    std::os::unix::fs::chown(socket, Some(owner), None)?;
    std::fs::set_permissions(socket, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    Ok(listener)
}

/// Keeps room for the machines and their clocks right, until nothing else has
/// the service.
fn keep(service: &Weak<Service>) {
    // Neither moves while the computer sleeps, and only one of them is told
    // the time by others.
    let ahead = || {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        (since.unwrap_or_default(), Instant::now())
    };
    let mut before = ahead();
    let (mut looked, mut wait) = (Looked::default(), LOOK_AT_ROOM_EVERY);
    let mut network = Instant::now();
    loop {
        std::thread::sleep(wait);
        let Some(service) = service.upgrade() else {
            return;
        };
        wait = match service.keep_room(&mut looked) {
            Ok(true) => LOOK_AGAIN,
            Ok(false) => LOOK_AT_ROOM_EVERY,
            Err(error) => {
                tracing::warn!("{error:#}");
                LOOK_AT_ROOM_EVERY
            }
        };
        service.find_ended();
        let now = ahead();
        let should_be = before.0 + (now.1 - before.1);
        if should_be.abs_diff(now.0) > OFF_BY {
            service.set_clocks();
            before = now;
        }
        if network.elapsed() > LOOK_AT_NETWORK_EVERY {
            network = Instant::now();
            if let Err(error) = service.host().keep_network() {
                tracing::warn!("the machines' network: {error:#}");
            }
        }
    }
}

/// Answers for `service` on `socket`, and gets what its machines need.
pub async fn answer_on(
    socket: UnixListener,
    service: Arc<Service>,
    version: Version,
) -> Result<()> {
    let mut at_work = JoinSet::new();
    at_work.spawn(prepare(service.clone()));
    let keeper = Arc::downgrade(&service);
    std::thread::spawn(move || keep(&keeper));
    let calls = Calls {
        service: service.clone(),
        listening: Arc::default(),
        version,
        updating: Arc::default(),
    };
    for name in service.names() {
        calls.listen(&name)?;
    }
    let incoming = futures_util::stream::unfold(socket, |listener| async move {
        Some((listener.accept().await.map(|(stream, _)| stream), listener))
    });
    tonic::transport::Server::builder()
        .add_service(wire::machine_service_server(calls))
        .serve_with_incoming(incoming)
        .await?;
    Ok(())
}

/// Gets the image and the tools, and newer tools as they come out.
async fn prepare(service: Arc<Service>) {
    let store = service.root.join("store");
    let image = service.config().image;
    let mut current = None;
    loop {
        let got = async {
            let image = if let Some(current) = &current {
                PathBuf::clone(current)
            } else {
                let images = store.join("images");
                // The one before does while a newer one downloads.
                if let Some(found) = image::found(&images)? {
                    service.image_is(found);
                }
                let downloaded = |percent| service.downloaded(percent);
                let ready = service.host().image(&images, &image, &downloaded).await?;
                service.image_is(ready.clone());
                image::keep_only(&images, &ready)?;
                current.insert(ready).clone()
            };
            let tools = store.join("tools");
            if let Some(found) = tools::found(&tools)? {
                service.tools_are(found);
            }
            let newest = service.host().tools(&tools, &image).await?;
            service.tools_are(newest.clone());
            tools::keep_only(&tools, &newest)?;
            anyhow::Ok(())
        }
        .await;
        let wait = match got {
            Ok(()) => TOOLS_EVERY,
            Err(error) => {
                tracing::warn!("{error:#}");
                service.went_wrong(format!("{error:#}"));
                TRY_AGAIN
            }
        };
        tokio::time::sleep(wait).await;
    }
}

struct Calls {
    service: Arc<Service>,
    /// Who hears what each machine asks, and carries its links.
    listening: Arc<std::sync::Mutex<HashMap<String, JoinSet<()>>>>,
    version: Version,
    /// One newer amux is taken in at a time.
    updating: Arc<tokio::sync::Mutex<()>>,
}

impl Calls {
    /// Answers what the machine called `name` asks of its server, each kind
    /// on a socket of its own: which machine it is follows from where it
    /// came out, never from what it says.
    fn listen(&self, name: &str) -> Result<()> {
        let mut tasks = JoinSet::new();
        for port in [guest::REQUESTS, guest::LINKS] {
            let Some(path) = self.service.socket(name, port) else {
                return Ok(());
            };
            clear(&path)?;
            let listener = UnixListener::bind(&path)?;
            self.service.hand_over(&path)?;
            let (service, asking) = (self.service.clone(), name.to_owned());
            tasks.spawn(async move {
                match port {
                    guest::LINKS => take_links(service, asking, listener).await,
                    _ => take_requests(service, asking, listener).await,
                }
            });
        }
        let mut listening = self
            .listening
            .lock()
            .unwrap_or_else(|held| held.into_inner());
        listening.insert(name.to_owned(), tasks);
        Ok(())
    }

    /// Has the machine called `name` link to the profile a call was for.
    async fn link_to(&self, name: String, socket: Option<PathBuf>) -> Result<(), Status> {
        match socket {
            Some(socket) => {
                self.ask(move |service| service.link_to(&name, socket))
                    .await
            }
            None => Ok(()),
        }
    }

    async fn ask<T: Send + 'static>(
        &self,
        call: impl FnOnce(&Arc<Service>) -> Done<T> + Send + 'static,
    ) -> Result<T, Status> {
        let service = self.service.clone();
        tokio::task::spawn_blocking(move || call(&service))
            .await
            .map_err(|error| Status::internal(error.to_string()))?
            .map_err(answer)
    }

    async fn take_up(&self, parts: Streaming<UpdateMachineServiceRequest>) -> Done<()> {
        let _one = self.updating.lock().await;
        let config = self.service.config();
        let host = self.service.host();
        host.take_up(&self.version, &config, parts.boxed()).await
    }
}

fn answer(failed: Failed) -> Status {
    match failed {
        Failed::Gone => Status::not_found("There is no such sandbox on this server."),
        Failed::Full(said) => Status::resource_exhausted(said),
        Failed::Refused(said) => Status::failed_precondition(said),
        Failed::Later(error) => Status::unavailable(format!("{error:#}")),
    }
}

async fn take_requests(service: Arc<Service>, name: String, listener: UnixListener) {
    while let Ok((stream, _)) = listener.accept().await {
        if asks_to_sleep(stream).await {
            let _ = service.stop(&name);
        }
    }
}

/// Carries each connection of the machine's to where the profile that has it
/// takes links. What is on it proves itself there.
async fn take_links(service: Arc<Service>, name: String, listener: UnixListener) {
    let mut open = JoinSet::new();
    while let Ok((line, _)) = listener.accept().await {
        while open.try_join_next().is_some() {}
        if open.len() >= OPEN_LINKS {
            tracing::warn!(machine = name, "too many connections at once");
            continue;
        }
        let Some((socket, cut)) = service.links_to(&name) else {
            continue;
        };
        let (owner, machine) = (service.config().owner, name.clone());
        open.spawn(async move {
            let carried = tokio::select! {
                carried = carry(line, &socket, owner) => carried,
                () = cut => Ok(()),
            };
            if let Err(error) = carried {
                tracing::info!(machine, "its link ended: {error:#}");
            }
        });
    }
}

async fn carry(mut line: UnixStream, socket: &Path, owner: u32) -> Result<()> {
    let mut link = UnixStream::connect(agent_dir::local_socket::address(socket)?)
        .await
        .context("amux isn't taking links")?;
    // The owner said where, and this service may open any socket on the
    // server: it opens theirs for them and nobody else's.
    anyhow::ensure!(link.peer_cred()?.uid() == owner, "that isn't its amux");
    tokio::io::copy_bidirectional_with_sizes(&mut line, &mut link, BUFFER, BUFFER).await?;
    Ok(())
}

/// Where the profile a call is for takes links.
fn links_to<T>(request: &Request<T>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;

    let said = request.metadata().get_bin(vm_core::LINK_SOCKET)?;
    let path = said.to_bytes().ok()?.to_vec();
    Some(std::ffi::OsString::from_vec(path).into())
}

async fn asks_to_sleep(mut stream: UnixStream) -> bool {
    let mut asked = [0; 6];
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut asked));
    matches!(read.await, Ok(Ok(_))) && &asked == b"sleep\n"
}

fn size(size: Option<MachineSize>) -> Size {
    let size = size.unwrap_or_default();
    Size {
        cpus: size.cpus,
        memory_mib: size.memory_mib,
    }
}

fn on_the_wire(told: Told) -> VirtualMachine {
    let power = match told.power {
        Power::Starting => MachinePower::Starting,
        Power::Running => MachinePower::Running,
        Power::Stopping => MachinePower::Stopping,
        Power::Asleep => MachinePower::Asleep,
        Power::Paused => MachinePower::Paused,
        Power::Broken => MachinePower::Broken,
    };
    VirtualMachine {
        name: told.name,
        power: power.into(),
        size: Some(MachineSize {
            cpus: told.size.cpus,
            memory_mib: told.size.memory_mib,
        }),
        address: told.address,
        problem: told.problem,
        made_at_ms: told.made_at_ms,
        held_memory_mib: told.held_mib,
        held_disk_bytes: told.disk_bytes,
        ran_out_of_memory: told.ran_out,
    }
}

type Answer<T> = Result<Response<T>, Status>;

#[tonic::async_trait]
impl MachineService for Calls {
    type HoldVirtualMachineStream = BoxStream<'static, Result<HoldVirtualMachineResponse, Status>>;

    async fn hold_virtual_machine(
        &self,
        request: Request<HoldVirtualMachineRequest>,
    ) -> Answer<Self::HoldVirtualMachineStream> {
        let name = request.into_inner().name;
        let watched = self.ask(move |service| service.watch(&name)).await?;
        let held = futures_util::stream::once(async move {
            let _watched = watched;
            std::future::pending().await
        });
        Ok(Response::new(held.boxed()))
    }

    async fn describe_machines(
        &self,
        _: Request<DescribeMachinesRequest>,
    ) -> Answer<DescribeMachinesResponse> {
        let version = self.version.to_string();
        let told = self.ask(move |service| {
            let config = service.config();
            let largest = service.largest();
            let short = service.short()?;
            Ok(DescribeMachinesResponse {
                server_name: os::system::computer_name().unwrap_or_default(),
                limits: Some(MachineLimits {
                    memory_mib: config.memory_mib,
                    disk_bytes: config.disk_bytes,
                }),
                awake_memory_mib: service.held_mib(),
                used_disk_bytes: service.used()?,
                largest: Some(MachineSize {
                    cpus: largest.cpus,
                    memory_mib: largest.memory_mib,
                }),
                preparing: service.preparing(),
                version,
                short_disk_bytes: short.disk_bytes,
                wanted_free_bytes: short.wanted_free,
            })
        });
        Ok(Response::new(told.await?))
    }

    async fn set_machine_limits(
        &self,
        request: Request<SetMachineLimitsRequest>,
    ) -> Answer<SetMachineLimitsResponse> {
        let limits = request
            .into_inner()
            .limits
            .ok_or_else(|| Status::invalid_argument("no limits"))?;
        self.ask(move |service| service.set_limits(limits.memory_mib, limits.disk_bytes))
            .await?;
        Ok(Response::new(SetMachineLimitsResponse {}))
    }

    async fn turn_off_machines(
        &self,
        _: Request<TurnOffMachinesRequest>,
    ) -> Answer<TurnOffMachinesResponse> {
        self.ask(|service| service.turn_off()).await?;
        Ok(Response::new(TurnOffMachinesResponse {}))
    }

    async fn update_machine_service(
        &self,
        request: Request<Streaming<UpdateMachineServiceRequest>>,
    ) -> Answer<UpdateMachineServiceResponse> {
        self.take_up(request.into_inner()).await.map_err(answer)?;
        Ok(Response::new(UpdateMachineServiceResponse {}))
    }

    async fn list_machines(&self, _: Request<ListMachinesRequest>) -> Answer<ListMachinesResponse> {
        let told = self.ask(|service| {
            Ok(ListMachinesResponse {
                machines: service.list().into_iter().map(on_the_wire).collect(),
                copies: service
                    .copies()?
                    .into_iter()
                    .map(|(name, disk_bytes)| MachineCopy { name, disk_bytes })
                    .collect(),
            })
        });
        Ok(Response::new(told.await?))
    }

    async fn create_virtual_machine(
        &self,
        request: Request<CreateVirtualMachineRequest>,
    ) -> Answer<CreateVirtualMachineResponse> {
        let links_to = links_to(&request);
        let asked = request.into_inner();
        let name = asked.name.clone();
        let told = self
            .ask(move |service| {
                service.create(&asked.name, asked.copy.as_deref(), size(asked.size))
            })
            .await?;
        self.link_to(name.clone(), links_to).await?;
        self.listen(&name)
            .map_err(|error| Status::unavailable(format!("{error:#}")))?;
        Ok(Response::new(CreateVirtualMachineResponse {
            machine: Some(on_the_wire(told)),
        }))
    }

    async fn start_virtual_machine(
        &self,
        request: Request<StartVirtualMachineRequest>,
    ) -> Answer<StartVirtualMachineResponse> {
        let links_to = links_to(&request);
        let asked = request.into_inner();
        self.link_to(asked.name.clone(), links_to).await?;
        self.ask(move |service| service.start(&asked.name, size(asked.size)))
            .await?;
        Ok(Response::new(StartVirtualMachineResponse {}))
    }

    async fn stop_virtual_machine(
        &self,
        request: Request<StopVirtualMachineRequest>,
    ) -> Answer<StopVirtualMachineResponse> {
        let asked = request.into_inner();
        self.ask(move |service| service.stop(&asked.name)).await?;
        Ok(Response::new(StopVirtualMachineResponse {}))
    }

    async fn sleep_machines(
        &self,
        _: Request<SleepMachinesRequest>,
    ) -> Answer<SleepMachinesResponse> {
        self.ask(|service| {
            service.sleep_all();
            Ok(())
        })
        .await?;
        Ok(Response::new(SleepMachinesResponse {}))
    }

    async fn delete_virtual_machine(
        &self,
        request: Request<DeleteVirtualMachineRequest>,
    ) -> Answer<DeleteVirtualMachineResponse> {
        let name = request.into_inner().name;
        let asked = name.clone();
        self.ask(move |service| service.delete(&asked)).await?;
        let mut listening = self
            .listening
            .lock()
            .unwrap_or_else(|held| held.into_inner());
        listening.remove(&name);
        Ok(Response::new(DeleteVirtualMachineResponse {}))
    }

    async fn run_in_machine(
        &self,
        request: Request<RunInMachineRequest>,
    ) -> Answer<RunInMachineResponse> {
        let asked = request.into_inner();
        let output = self
            .ask(move |service| service.run(&asked.name, &asked.script, &asked.input))
            .await?;
        Ok(Response::new(RunInMachineResponse {
            exit_code: output.code,
            stdout: output.stdout,
            stderr: output.stderr,
        }))
    }

    async fn save_machine_copy(
        &self,
        request: Request<SaveMachineCopyRequest>,
    ) -> Answer<SaveMachineCopyResponse> {
        let asked = request.into_inner();
        let saved = self.ask(move |service| service.save_copy(&asked.name, &asked.copy));
        let disk_bytes = saved.await?;
        Ok(Response::new(SaveMachineCopyResponse { disk_bytes }))
    }

    async fn delete_machine_copy(
        &self,
        request: Request<DeleteMachineCopyRequest>,
    ) -> Answer<DeleteMachineCopyResponse> {
        let asked = request.into_inner();
        self.ask(move |service| service.delete_copy(&asked.copy))
            .await?;
        Ok(Response::new(DeleteMachineCopyResponse {}))
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt as _;

    use super::*;

    /// The owner says where a machine's line goes, and root opens it: a
    /// socket that is somebody else's gets nothing.
    #[tokio::test]
    async fn a_line_goes_to_the_owners_socket_and_nobody_elses() {
        let dir = std::env::temp_dir().join(format!("vmd-line-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("link.sock");
        clear(&socket).unwrap();
        let listener = UnixListener::bind(&socket).unwrap();
        let own = listener.local_addr().unwrap();
        let own = own.as_pathname().unwrap().metadata().unwrap();
        let own = std::os::unix::fs::MetadataExt::uid(&own);
        for (owner, arrives) in [(own, true), (own + 1, false)] {
            let (mut inside, line) = UnixStream::pair().unwrap();
            inside.write_all(b"hello").await.unwrap();
            inside.shutdown().await.unwrap();
            let carried = carry(line, &socket, owner);
            let taken = async {
                let (mut link, _) = listener.accept().await.unwrap();
                let mut said = Vec::new();
                link.read_to_end(&mut said).await.unwrap();
                said
            };
            let (carried, said) = tokio::join!(carried, taken);
            assert_eq!(carried.is_ok(), arrives);
            assert_eq!(said, if arrives { &b"hello"[..] } else { b"" });
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
