//! Answering `MachineService` on the service's socket, and what happens
//! without being asked: getting the image and the tools ready, and putting
//! machines to sleep that say they are done.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use tokio::io::AsyncReadExt as _;
use tokio::net::{UnixListener, UnixStream};
use tokio::task::AbortHandle;
use tonic::{Request, Response, Status};
use wire::machine_service_server::MachineService;
use wire::{
    CreateVirtualMachineRequest, CreateVirtualMachineResponse, DeleteMachineCopyRequest,
    DeleteMachineCopyResponse, DeleteVirtualMachineRequest, DeleteVirtualMachineResponse,
    DescribeMachinesRequest, DescribeMachinesResponse, ListMachinesRequest, ListMachinesResponse,
    MachineLimits, MachinePower, MachineSize, RunInMachineRequest, RunInMachineResponse,
    SaveMachineCopyRequest, SaveMachineCopyResponse, SetMachineLimitsRequest,
    SetMachineLimitsResponse, StartVirtualMachineRequest, StartVirtualMachineResponse,
    StopVirtualMachineRequest, StopVirtualMachineResponse, TurnOffMachinesRequest,
    TurnOffMachinesResponse, VirtualMachine,
};

use crate::machine::{Size, clear};
use crate::service::{Done, Failed, Power, Service, TOOLS_EVERY, Told};
use crate::{image, tools};

/// Often enough that a machine writing as fast as it can doesn't fill what
/// is kept free in between.
const LOOK_AT_ROOM_EVERY: Duration = Duration::from_secs(1);
/// How long after a download failed it is tried again.
const TRY_AGAIN: Duration = Duration::from_secs(60);

/// Runs the service until it is killed. Its machines don't notice.
pub async fn serve() -> Result<()> {
    let service =
        tokio::task::spawn_blocking(|| Service::open(Path::new(crate::setup::ROOT))).await??;
    tokio::spawn(prepare(service.clone(), std::env::current_exe()?));
    let keeper = service.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(LOOK_AT_ROOM_EVERY);
            if let Err(error) = keeper.keep_room() {
                tracing::warn!("{error:#}");
            }
        }
    });
    let socket = Path::new(vm_core::SOCKET);
    let calls = Calls {
        service: service.clone(),
        requests: Arc::default(),
    };
    for name in service.names() {
        calls.listen(&name)?;
    }
    clear(socket)?;
    let listener = UnixListener::bind(socket).context("the service's socket")?;
    std::os::unix::fs::chown(socket, Some(service.config().owner), None)?;
    std::fs::set_permissions(socket, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    let incoming = futures_util::stream::unfold(listener, |listener| async move {
        Some((listener.accept().await.map(|(stream, _)| stream), listener))
    });
    tonic::transport::Server::builder()
        .add_service(wire::machine_service_server(calls))
        .serve_with_incoming(incoming)
        .await?;
    Ok(())
}

/// Gets the image and the tools, and newer tools as they come out.
async fn prepare(service: Arc<Service>, amux: PathBuf) {
    let store = service.root.join("store");
    let image = service.config().image;
    let mut has_image = false;
    loop {
        let got = async {
            if !has_image {
                let images = store.join("images");
                let current = image::ready(&images, &image, |percent| {
                    service.downloaded(percent);
                })
                .await?;
                service.image_is(current.clone());
                image::keep_only(&images, &current)?;
                has_image = true;
            }
            let tools = store.join("tools");
            if let Some(found) = tools::found(&tools)? {
                service.tools_are(found);
            }
            let newest = tools::ready(&tools, &amux).await?;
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
    /// Who hears each machine ask to be put to sleep.
    requests: Arc<std::sync::Mutex<HashMap<String, AbortHandle>>>,
}

impl Calls {
    fn listen(&self, name: &str) -> Result<()> {
        let Some(path) = self.service.request_socket(name) else {
            return Ok(());
        };
        clear(&path)?;
        let listener = UnixListener::bind(&path)?;
        self.service.hand_over(&path)?;
        let (service, asking) = (self.service.clone(), name.to_owned());
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                if asks_to_sleep(stream).await {
                    let _ = service.stop(&asking);
                }
            }
        });
        let mut requests = self
            .requests
            .lock()
            .unwrap_or_else(|held| held.into_inner());
        if let Some(earlier) = requests.insert(name.to_owned(), task.abort_handle()) {
            earlier.abort();
        }
        Ok(())
    }

    async fn ask<T: Send + 'static>(
        &self,
        call: impl FnOnce(&Arc<Service>) -> Done<T> + Send + 'static,
    ) -> Result<T, Status> {
        let service = self.service.clone();
        tokio::task::spawn_blocking(move || call(&service))
            .await
            .map_err(|error| Status::internal(error.to_string()))?
            .map_err(|failed| match failed {
                Failed::Gone => Status::not_found("There is no such sandbox on this server."),
                Failed::Full(said) => Status::resource_exhausted(said),
                Failed::Refused(said) => Status::failed_precondition(said),
                Failed::Later(error) => Status::unavailable(format!("{error:#}")),
            })
    }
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
    }
}

type Answer<T> = Result<Response<T>, Status>;

#[tonic::async_trait]
impl MachineService for Calls {
    async fn describe_machines(
        &self,
        _: Request<DescribeMachinesRequest>,
    ) -> Answer<DescribeMachinesResponse> {
        let told = self.ask(|service| {
            let config = service.config();
            let largest = service.largest();
            let name = std::fs::read_to_string("/proc/sys/kernel/hostname")?;
            Ok(DescribeMachinesResponse {
                server_name: name.trim().to_owned(),
                limits: Some(MachineLimits {
                    memory_mib: config.memory_mib,
                    disk_bytes: config.disk_bytes,
                }),
                awake_memory_mib: service.awake_mib(),
                used_disk_bytes: service.used()?,
                largest: Some(MachineSize {
                    cpus: largest.cpus,
                    memory_mib: largest.memory_mib,
                }),
                preparing: service.preparing(),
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

    async fn list_machines(&self, _: Request<ListMachinesRequest>) -> Answer<ListMachinesResponse> {
        let told = self.ask(|service| {
            Ok(ListMachinesResponse {
                machines: service.list().into_iter().map(on_the_wire).collect(),
                copies: service.copies()?,
            })
        });
        Ok(Response::new(told.await?))
    }

    async fn create_virtual_machine(
        &self,
        request: Request<CreateVirtualMachineRequest>,
    ) -> Answer<CreateVirtualMachineResponse> {
        let asked = request.into_inner();
        let name = asked.name.clone();
        let told = self
            .ask(move |service| {
                service.create(&asked.name, asked.copy.as_deref(), size(asked.size))
            })
            .await?;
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
        let asked = request.into_inner();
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

    async fn delete_virtual_machine(
        &self,
        request: Request<DeleteVirtualMachineRequest>,
    ) -> Answer<DeleteVirtualMachineResponse> {
        let name = request.into_inner().name;
        let asked = name.clone();
        self.ask(move |service| service.delete(&asked)).await?;
        let mut requests = self
            .requests
            .lock()
            .unwrap_or_else(|held| held.into_inner());
        if let Some(listening) = requests.remove(&name) {
            listening.abort();
        }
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
        self.ask(move |service| service.save_copy(&asked.name, &asked.copy))
            .await?;
        Ok(Response::new(SaveMachineCopyResponse {}))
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
