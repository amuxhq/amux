//! A server that holds sandboxes as far as anybody can tell who isn't root
//! there: what root writes down, and the calls its service answers.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::task::JoinHandle;
use tonic::{Request, Response, Status};
use vm_core::{Amounts, Server, Stage, State};
use wire::machine_service_server::MachineService;
use wire::{
    CreateVirtualMachineRequest, CreateVirtualMachineResponse, DeleteMachineCopyRequest,
    DeleteMachineCopyResponse, DeleteVirtualMachineRequest, DeleteVirtualMachineResponse,
    DescribeMachinesRequest, DescribeMachinesResponse, ListMachinesRequest, ListMachinesResponse,
    MachineLimits, MachinePower, MachinesPreparing, RunInMachineRequest, RunInMachineResponse,
    SaveMachineCopyRequest, SaveMachineCopyResponse, SetMachineLimitsRequest,
    SetMachineLimitsResponse, StartVirtualMachineRequest, StartVirtualMachineResponse,
    StopVirtualMachineRequest, StopVirtualMachineResponse, VirtualMachine,
};

use super::{Account, Places};

const GIB: u64 = 1 << 30;

#[derive(Clone)]
pub struct PretendServer {
    pub account: Account,
    pub server: Server,
    /// The command it has for `sudo`.
    pub sudo: String,
    dir: PathBuf,
    held: Arc<Mutex<Held>>,
}

#[derive(Default)]
struct Held {
    limits: MachineLimits,
    preparing: Option<MachinesPreparing>,
    machines: BTreeMap<String, VirtualMachine>,
}

impl PretendServer {
    /// One with room for five sandboxes, whose account `ada` gets root by
    /// `sudo`. All of it is kept in `dir`.
    pub fn new(dir: PathBuf) -> Self {
        fs::create_dir_all(dir.join("root")).unwrap();
        PretendServer {
            account: Account {
                uid: 1000,
                name: "ada".to_owned(),
                groups: vec!["sudo".to_owned()],
            },
            server: Server {
                is_x86_64: true,
                is_container: false,
                has_systemd: true,
                has_cgroup_2: true,
                runs_machines: true,
                is_a_machine: false,
                free_memory_mib: 58 << 10,
                all_memory_mib: 62 << 10,
                free_disk: 310 * GIB,
                has_image: true,
            },
            sudo: "false".to_owned(),
            dir,
            held: Arc::default(),
        }
    }

    pub fn places(&self) -> Places {
        Places {
            root: self.dir.join("root"),
            socket: self.dir.join("vmd"),
            sudo: self.sudo.clone(),
            look_every: Duration::from_millis(100),
            pretend: Some((self.server.clone(), self.account.clone())),
        }
    }

    /// What root writes down once somebody asked for sandboxes.
    pub fn says(&self, amounts: Amounts, stage: Stage) {
        self.held.lock().unwrap().limits = MachineLimits {
            memory_mib: u64::from(amounts.memory_gb) << 10,
            disk_bytes: u64::from(amounts.disk_gb) << 30,
        };
        let state = State {
            owner: self.account.uid,
            account: self.account.name.clone(),
            by_administrator: false,
            amounts,
            stage,
        };
        let (to, new) = (self.dir.join("root/state.json"), self.dir.join("new"));
        fs::write(&new, serde_json::to_vec(&state).unwrap()).unwrap();
        fs::rename(new, to).unwrap();
    }

    /// How far getting its image is; none once it is ready.
    pub fn prepares(&self, preparing: Option<MachinesPreparing>) {
        self.held.lock().unwrap().preparing = preparing;
    }

    /// Everything root had there is gone, as after turning it off.
    pub fn goes(&self) {
        let _ = fs::remove_file(self.dir.join("root/state.json"));
        let _ = fs::remove_file(self.dir.join("vmd"));
    }

    /// Answers as the root service does, until the task is aborted.
    pub fn serve(&self) -> JoinHandle<()> {
        let listener = tokio::net::UnixListener::bind(self.dir.join("vmd")).unwrap();
        let incoming = futures_util::stream::unfold(listener, |listener| async move {
            Some((listener.accept().await.map(|(stream, _)| stream), listener))
        });
        let serving = tonic::transport::Server::builder()
            .add_service(wire::machine_service_server(self.clone()))
            .serve_with_incoming(incoming);
        tokio::spawn(async move { serving.await.unwrap() })
    }

    fn power(&self, name: &str, power: MachinePower) {
        if let Some(machine) = self.held.lock().unwrap().machines.get_mut(name) {
            machine.power = power as i32;
        }
    }
}

type Answer<T> = Result<Response<T>, Status>;

#[tonic::async_trait]
impl MachineService for PretendServer {
    async fn describe_machines(
        &self,
        _: Request<DescribeMachinesRequest>,
    ) -> Answer<DescribeMachinesResponse> {
        let held = self.held.lock().unwrap();
        Ok(Response::new(DescribeMachinesResponse {
            server_name: "atlas".to_owned(),
            limits: Some(held.limits),
            used_disk_bytes: 23 * GIB,
            preparing: held.preparing.clone(),
            ..Default::default()
        }))
    }

    async fn set_machine_limits(
        &self,
        request: Request<SetMachineLimitsRequest>,
    ) -> Answer<SetMachineLimitsResponse> {
        let limits = request.into_inner().limits.unwrap_or_default();
        let amounts = Amounts {
            memory_gb: (limits.memory_mib >> 10) as u32,
            disk_gb: (limits.disk_bytes >> 30) as u32,
        };
        self.says(amounts, Stage::On);
        Ok(Response::new(SetMachineLimitsResponse {}))
    }

    async fn list_machines(&self, _: Request<ListMachinesRequest>) -> Answer<ListMachinesResponse> {
        let held = self.held.lock().unwrap();
        Ok(Response::new(ListMachinesResponse {
            machines: held.machines.values().cloned().collect(),
            copies: Vec::new(),
        }))
    }

    async fn create_virtual_machine(
        &self,
        request: Request<CreateVirtualMachineRequest>,
    ) -> Answer<CreateVirtualMachineResponse> {
        let CreateVirtualMachineRequest { name, size, .. } = request.into_inner();
        let machine = VirtualMachine {
            name: name.clone(),
            power: MachinePower::Running as i32,
            size,
            ..Default::default()
        };
        self.held
            .lock()
            .unwrap()
            .machines
            .insert(name, machine.clone());
        Ok(Response::new(CreateVirtualMachineResponse {
            machine: Some(machine),
        }))
    }

    async fn start_virtual_machine(
        &self,
        request: Request<StartVirtualMachineRequest>,
    ) -> Answer<StartVirtualMachineResponse> {
        self.power(&request.into_inner().name, MachinePower::Running);
        Ok(Response::new(StartVirtualMachineResponse {}))
    }

    async fn stop_virtual_machine(
        &self,
        request: Request<StopVirtualMachineRequest>,
    ) -> Answer<StopVirtualMachineResponse> {
        self.power(&request.into_inner().name, MachinePower::Asleep);
        Ok(Response::new(StopVirtualMachineResponse {}))
    }

    async fn delete_virtual_machine(
        &self,
        request: Request<DeleteVirtualMachineRequest>,
    ) -> Answer<DeleteVirtualMachineResponse> {
        let name = request.into_inner().name;
        self.held.lock().unwrap().machines.remove(&name);
        Ok(Response::new(DeleteVirtualMachineResponse {}))
    }

    async fn run_in_machine(
        &self,
        _: Request<RunInMachineRequest>,
    ) -> Answer<RunInMachineResponse> {
        Err(Status::unimplemented("nothing runs in a pretend machine"))
    }

    async fn save_machine_copy(
        &self,
        _: Request<SaveMachineCopyRequest>,
    ) -> Answer<SaveMachineCopyResponse> {
        Ok(Response::new(SaveMachineCopyResponse {}))
    }

    async fn delete_machine_copy(
        &self,
        _: Request<DeleteMachineCopyRequest>,
    ) -> Answer<DeleteMachineCopyResponse> {
        Ok(Response::new(DeleteMachineCopyResponse {}))
    }
}
