//! A person's own Linux computer, by the calls the service on it answers.

use std::time::Duration;

use async_trait::async_trait;
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef, Power,
    ProviderError, RunOutput, SavedCopy, Size, Takes,
};
use tonic::body::Body;
use tonic::client::GrpcService;
use tonic::codegen::{Body as HttpBody, Bytes, StdError};
use tonic::{Code, Status};
use wire::machine_service_client::MachineServiceClient;
use wire::{
    CreateMachineRequest, DeleteMachineCopyRequest, DeleteMachineRequest, DescribeMachinesRequest,
    HoldMachineRequest, ListMachinesRequest, MachineCopy, MachinePower, RunInMachineRequest,
    SandboxSize, SaveMachineCopyRequest, StartMachineRequest, StopMachineRequest,
};

use crate::SandboxProvider;

/// Runs inside, as root, and asks the computer over the machine's own socket.
const SLEEP: &str = "echo sleep | socat - VSOCK-CONNECT:2:1025";
/// The machine's own line to the amux on its computer (`crates/vmd`).
const LINE: &str = "exec socat -b 65536 - VSOCK-CONNECT:2:1026";
/// Being awake is free there, and each sleep writes a few GB to its disk.
const IDLE: Duration = Duration::from_secs(15 * 60);

/// A computer, reached over `T`: the service's own socket on that computer, and
/// a link to the computer's daemon from anywhere else.
pub struct Device<T> {
    calls: MachineServiceClient<T>,
    base: Option<String>,
    /// How long a sandbox there has nothing to do before it sleeps.
    pub idle: Duration,
    /// The memory one may have there, in GB, smallest first, and what it has
    /// when nobody chose.
    pub sizes: (Vec<u32>, u32),
}

impl<T> Device<T>
where
    T: GrpcService<Body> + Clone + Send + Sync + 'static,
    T::Future: Send,
    T::Error: Into<StdError>,
    T::ResponseBody: HttpBody<Data = Bytes> + Send + 'static,
    <T::ResponseBody as HttpBody>::Error: Into<StdError> + Send,
{
    /// `base` is what new machines there begin as, where that is known.
    pub fn new(to: T, base: Option<String>) -> Self {
        Device {
            calls: wire::machine_service_client(to),
            idle: IDLE,
            base,
            sizes: (vec![2, 4, 8], 8),
        }
    }
}

fn error(status: Status) -> ProviderError {
    let said = status.message().to_owned();
    match status.code() {
        Code::NotFound => ProviderError::Gone,
        Code::FailedPrecondition | Code::InvalidArgument | Code::Unimplemented => {
            ProviderError::Plan { said }
        }
        Code::Unauthenticated => ProviderError::SignIn { said },
        Code::ResourceExhausted => ProviderError::TooManyAwake { said },
        _ => ProviderError::busy(said),
    }
}

fn size(size: Size) -> Option<SandboxSize> {
    Some(SandboxSize {
        cpus: size.cpus,
        memory_gb: size.memory_gb,
    })
}

fn machine(told: wire::Machine) -> Machine {
    let (power, word) = match told.power() {
        MachinePower::Starting => (Power::Starting, "starting"),
        MachinePower::Running => (Power::Running, "running"),
        MachinePower::Stopping => (Power::Stopping, "falling asleep"),
        MachinePower::Asleep => (Power::Asleep, "asleep"),
        MachinePower::Paused => (Power::Paused, "waiting for memory"),
        MachinePower::Broken | MachinePower::Unspecified => (Power::Broken, "without its disk"),
    };
    Machine {
        id: MachineRef(told.name.clone()),
        name: MachineName(told.name),
        power,
        said: if told.problem.is_empty() {
            word.to_owned()
        } else {
            told.problem
        },
        made_at: u64::try_from(told.made_at_ms).ok(),
        asleep_since: None,
        takes: Some(Takes {
            memory_mib: told.held_memory_mib,
            disk_bytes: told.held_disk_bytes,
        }),
        repository: told.repository,
        ran_out: told.ran_out_of_memory,
    }
}

#[async_trait]
impl<T> SandboxProvider for Device<T>
where
    T: GrpcService<Body> + Clone + Send + Sync + 'static,
    T::Future: Send,
    T::Error: Into<StdError>,
    T::ResponseBody: HttpBody<Data = Bytes> + Send + 'static,
    <T::ResponseBody as HttpBody>::Error: Into<StdError> + Send,
{
    fn facts(&self) -> Facts {
        // A computer gives less where it has less.
        let size = |memory_gb| Size { cpus: 8, memory_gb };
        let (sizes, usual) = &self.sizes;
        Facts {
            deadline: None,
            sleeps_itself: Some(SLEEP.to_owned()),
            stays_awake: None,
            links_with: Some(LINE.to_owned()),
            idle: self.idle,
            memory: None,
            touch_every: None,
            counts_refused: false,
            default_size: size(*usual),
            sizes: sizes.iter().copied().map(size).collect(),
            resizes: true,
            base: self.base.clone(),
            updates: None,
        }
    }

    async fn check(&self) -> Result<Account, ProviderError> {
        let mut calls = self.calls.clone();
        let told = calls.describe_machines(DescribeMachinesRequest {}).await;
        told.map_err(error)?;
        // It is called what the person calls that device.
        Ok(Account {
            label: String::new(),
        })
    }

    async fn list(&self) -> Result<Listing, ProviderError> {
        let mut calls = self.calls.clone();
        let all = calls.list_machines(ListMachinesRequest {}).await;
        let all = all.map_err(error)?.into_inner();
        Ok(Listing {
            machines: all.machines.into_iter().map(machine).collect(),
            copies: all.copies.into_iter().map(listed).collect(),
        })
    }

    async fn create(
        &self,
        name: &MachineName,
        from: &From,
        asked: Size,
        repository: &str,
    ) -> Result<Machine, ProviderError> {
        let request = CreateMachineRequest {
            name: name.0.clone(),
            size: size(asked),
            copy: match from {
                From::Base => None,
                From::Copy(copy) => Some(copy.0.clone()),
            },
            repository: repository.to_owned(),
        };
        let mut calls = self.calls.clone();
        let made = calls.create_machine(request).await;
        let made = made.map_err(error)?.into_inner().machine;
        made.map(machine)
            .ok_or_else(|| ProviderError::busy("The computer answered without a machine."))
    }

    async fn start(&self, id: &MachineRef, asked: Size) -> Result<(), ProviderError> {
        let request = StartMachineRequest {
            name: id.0.clone(),
            size: size(asked),
        };
        let mut calls = self.calls.clone();
        calls.start_machine(request).await.map_err(error)?;
        Ok(())
    }

    async fn stop(&self, id: &MachineRef) -> Result<(), ProviderError> {
        let name = id.0.clone();
        let mut calls = self.calls.clone();
        let stopped = calls.stop_machine(StopMachineRequest { name });
        stopped.await.map_err(error)?;
        Ok(())
    }

    async fn watch(&self, name: &MachineName) {
        let name = name.0.clone();
        let mut calls = self.calls.clone();
        let held = calls.hold_machine(HoldMachineRequest { name });
        if let Ok(mut held) = held.await {
            while let Ok(Some(_)) = held.get_mut().message().await {}
        }
    }

    async fn delete(&self, id: &MachineRef) -> Result<(), ProviderError> {
        let name = id.0.clone();
        let mut calls = self.calls.clone();
        let deleted = calls.delete_machine(DeleteMachineRequest { name });
        deleted.await.map_err(error)?;
        Ok(())
    }

    /// A machine there has no time to be stopped at.
    async fn set_deadline(&self, _: &MachineRef, _: Duration) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn run(
        &self,
        id: &MachineRef,
        script: &str,
        input: &[u8],
    ) -> Result<RunOutput, ProviderError> {
        let request = RunInMachineRequest {
            name: id.0.clone(),
            script: script.to_owned(),
            input: input.to_vec(),
        };
        let mut calls = self.calls.clone();
        let output = calls.run_in_machine(request).await;
        let output = output.map_err(error)?.into_inner();
        Ok(RunOutput {
            exit_code: output.exit_code,
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }

    async fn save_copy(
        &self,
        id: &MachineRef,
        name: &CopyName,
    ) -> Result<SavedCopy, ProviderError> {
        let request = SaveMachineCopyRequest {
            name: id.0.clone(),
            copy: name.0.clone(),
        };
        let mut calls = self.calls.clone();
        let saved = calls.save_machine_copy(request).await.map_err(error)?;
        Ok(listed(MachineCopy {
            name: name.0.clone(),
            disk_bytes: saved.into_inner().disk_bytes,
        }))
    }

    async fn delete_copy(&self, gone: &CopyRef) -> Result<(), ProviderError> {
        let copy = gone.0.clone();
        let mut calls = self.calls.clone();
        let deleted = calls.delete_machine_copy(DeleteMachineCopyRequest { copy });
        deleted.await.map_err(error)?;
        Ok(())
    }
}

fn listed(copy: MachineCopy) -> SavedCopy {
    SavedCopy {
        id: CopyRef(copy.name.clone()),
        name: CopyName(copy.name),
        idle_since: None,
        disk_bytes: Some(copy.disk_bytes).filter(|bytes| *bytes > 0),
    }
}
