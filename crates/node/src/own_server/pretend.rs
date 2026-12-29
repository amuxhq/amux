//! A server that holds sandboxes as far as anybody can tell who isn't root
//! there: what root writes down, and the calls its service answers.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sandbox_core::provider::{From, Machine, MachineName, Power, ProviderError, Size};
use sandbox_providers::SandboxProvider;
use tokio::task::JoinHandle;
use tonic::{Request, Response, Status, Streaming};
use vm_core::{Amounts, Server, Stage, State};
use wire::machine_service_server::MachineService;
use wire::update_machine_service_request::Part;
use wire::{
    CreateVirtualMachineRequest, CreateVirtualMachineResponse, DeleteMachineCopyRequest,
    DeleteMachineCopyResponse, DeleteVirtualMachineRequest, DeleteVirtualMachineResponse,
    DescribeMachinesRequest, DescribeMachinesResponse, ListMachinesRequest, ListMachinesResponse,
    MachineLimits, MachinePower, MachinesPreparing, RunInMachineRequest, RunInMachineResponse,
    SaveMachineCopyRequest, SaveMachineCopyResponse, SetMachineLimitsRequest,
    SetMachineLimitsResponse, StartVirtualMachineRequest, StartVirtualMachineResponse,
    StopVirtualMachineRequest, StopVirtualMachineResponse, TurnOffMachinesRequest,
    TurnOffMachinesResponse, UpdateMachineServiceRequest, UpdateMachineServiceResponse,
    VirtualMachine,
};

use super::{Account, GRANTED, Places};

const GIB: u64 = 1 << 30;

#[derive(Clone)]
pub struct PretendServer {
    pub account: Account,
    server: Arc<Mutex<Server>>,
    /// Who says what is written there next.
    pub by_administrator: bool,
    dir: PathBuf,
    held: Arc<Mutex<Held>>,
    /// Where its machines are, for a test that has something run on them.
    machines: Option<Arc<dyn SandboxProvider>>,
}

/// How a server's `sudo` takes being asked.
#[derive(Clone, Copy, Debug)]
pub enum Sudo {
    Missing,
    /// It asks for nothing.
    Free,
    /// It asks for this password.
    Asks(&'static str),
    /// It lets this account do nothing.
    DoesNotKnow,
}

#[derive(Default)]
struct Held {
    limits: MachineLimits,
    preparing: Option<MachinesPreparing>,
    machines: BTreeMap<String, VirtualMachine>,
    asked_too_soon: usize,
    version: String,
    handed: Option<(Vec<u8>, Vec<u8>)>,
}

impl PretendServer {
    /// One with room for five sandboxes, whose account `ada` gets root by
    /// `sudo`, for `open sesame`. All of it is kept in `dir`.
    pub fn new(dir: PathBuf) -> Self {
        fs::create_dir_all(dir.join("root")).unwrap();
        let server = PretendServer {
            account: Account {
                uid: 1000,
                name: "ada".to_owned(),
                groups: vec!["sudo".to_owned()],
            },
            server: Arc::new(Mutex::new(Server {
                mac: None,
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
            })),
            by_administrator: false,
            dir,
            held: Arc::default(),
            machines: None,
        };
        server.sudo(Sudo::Asks("open sesame"));
        server
    }

    /// The same server, whose machines are these from now on.
    pub fn with_machines(self, machines: Arc<dyn SandboxProvider>) -> Self {
        PretendServer {
            machines: Some(machines),
            ..self
        }
    }

    /// The machine called `name`, where machines are more than their names.
    async fn there(&self, name: &str) -> Result<Option<There<'_>>, Status> {
        let Some(at) = &self.machines else {
            return Ok(None);
        };
        let all = at.list().await.map_err(said)?;
        let found = all.machine(&MachineName(name.to_owned()));
        let machine = found.ok_or_else(|| Status::not_found("There is no such sandbox."))?;
        Ok(Some((at, machine.clone())))
    }

    pub fn places(&self) -> Places {
        Places {
            root: self.dir.join("root"),
            socket: self.dir.join("vmd"),
            channel: "stable".to_owned(),
            sudo: self.dir.join("sudo").to_str().unwrap().to_owned(),
            look_every: Duration::from_millis(100),
            own: None,
            pretend: Some((self.server.clone(), self.account.clone())),
        }
    }

    /// Has its `sudo` be this one from now on. What it lets through puts
    /// sandboxes on with what it was asked for.
    pub fn sudo(&self, sudo: Sudo) {
        let (dir, account) = (self.dir.display(), &self.account);
        let check = match sudo {
            Sudo::Missing => return drop(fs::remove_file(self.dir.join("sudo"))),
            Sudo::Free => String::new(),
            Sudo::Asks(password) => format!(
                "[ \"$2\" = -S ] || {{ echo 'sudo: a password is required' >&2; exit 1; }}\n\
                 printf '[sudo] password for {}: ' >&2\n\
                 read -r typed\n\
                 [ \"$typed\" = '{password}' ] || {{\n\
                 echo 'Sorry, try again.' >&2; echo 'sudo: no password was provided' >&2; exit 1; }}\n",
                account.name
            ),
            Sudo::DoesNotKnow => format!(
                "echo '{} is not in the sudoers file.' >&2; exit 1\n",
                account.name
            ),
        };
        let script = format!(
            "#!/bin/sh\n\
             printf '%s\\n' \"$*\" >> '{dir}/asked'\n\
             {check}\
             [ \"$3\" = true ] && exit 0\n\
             while [ $# -gt 1 ]; do\n\
             case \"$1\" in --memory) memory=$2 ;; --disk) disk=$2 ;; esac\n\
             shift\n\
             done\n\
             echo {GRANTED}\n\
             printf '{{\"owner\":{},\"account\":\"{}\",\"by_administrator\":false,\
             \"amounts\":{{\"memory_gb\":%s,\"disk_gb\":%s}},\"stage\":\"on\"}}' \
             \"$memory\" \"$disk\" > '{dir}/new'\n\
             mv '{dir}/new' '{dir}/root/state.json'\n",
            account.uid, account.name,
        );
        let (to, new) = (self.dir.join("sudo"), self.dir.join("sudo.new"));
        fs::write(&new, script).unwrap();
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(new, to).unwrap();
    }

    /// How much of its disk is free from now on.
    pub fn has_free(&self, disk_gb: u64) {
        self.server.lock().unwrap().free_disk = disk_gb * GIB;
    }

    /// Everything its `sudo` was run with, a line for each time.
    pub fn asked(&self) -> String {
        fs::read_to_string(self.dir.join("asked")).unwrap_or_default()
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
            by_administrator: self.by_administrator,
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

    /// Which amux root's part says it is.
    pub fn runs(&self, version: &str) {
        self.held.lock().unwrap().version = version.to_owned();
    }

    /// The manifest and the program it was last handed.
    pub fn handed(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        self.held.lock().unwrap().handed.take()
    }

    /// How often a machine was asked for while it got its image.
    pub fn asked_too_soon(&self) -> usize {
        self.held.lock().unwrap().asked_too_soon
    }

    /// Has somebody be at work on its sandboxes until what this answers goes.
    pub fn at_work(&self) -> fs::File {
        let lock = fs::File::create(self.dir.join("root").join(vm_core::AT_WORK)).unwrap();
        lock.lock().unwrap();
        lock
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

type There<'a> = (&'a Arc<dyn SandboxProvider>, Machine);

fn said(error: ProviderError) -> Status {
    let said = error.to_string();
    match error {
        ProviderError::Gone => Status::not_found(said),
        ProviderError::TooManyAwake { .. } => Status::resource_exhausted(said),
        _ => Status::unavailable(said),
    }
}

fn size(size: Option<wire::MachineSize>) -> Size {
    let size = size.unwrap_or_default();
    Size {
        cpus: size.cpus,
        memory_gb: size.memory_mib / 1024,
    }
}

fn on_the_wire(machine: Machine) -> VirtualMachine {
    let power = match machine.power {
        Power::Starting => MachinePower::Starting,
        Power::Running => MachinePower::Running,
        Power::Stopping => MachinePower::Stopping,
        Power::Asleep => MachinePower::Asleep,
        Power::Broken => MachinePower::Broken,
    };
    VirtualMachine {
        name: machine.name.0,
        power: power as i32,
        ..Default::default()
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
            version: held.version.clone(),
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

    async fn turn_off_machines(
        &self,
        _: Request<TurnOffMachinesRequest>,
    ) -> Answer<TurnOffMachinesResponse> {
        if let Some(at) = &self.machines {
            for machine in at.list().await.map_err(said)?.machines {
                at.delete(&machine.id).await.map_err(said)?;
            }
        }
        self.held.lock().unwrap().machines.clear();
        self.goes();
        Ok(Response::new(TurnOffMachinesResponse {}))
    }

    async fn update_machine_service(
        &self,
        request: Request<Streaming<UpdateMachineServiceRequest>>,
    ) -> Answer<UpdateMachineServiceResponse> {
        let (mut parts, mut handed) = (request.into_inner(), (Vec::new(), Vec::new()));
        while let Some(part) = parts.message().await? {
            match part.part {
                Some(Part::Manifest(manifest)) => handed.0 = manifest,
                Some(Part::Program(bytes)) => handed.1.extend(bytes),
                None => {}
            }
        }
        self.held.lock().unwrap().handed = Some(handed);
        Ok(Response::new(UpdateMachineServiceResponse {}))
    }

    async fn list_machines(&self, _: Request<ListMachinesRequest>) -> Answer<ListMachinesResponse> {
        if let Some(at) = &self.machines {
            let all = at.list().await.map_err(said)?.machines;
            return Ok(Response::new(ListMachinesResponse {
                machines: all.into_iter().map(on_the_wire).collect(),
                copies: Vec::new(),
            }));
        }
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
        let CreateVirtualMachineRequest {
            name, size: asked, ..
        } = request.into_inner();
        {
            let mut held = self.held.lock().unwrap();
            if held.preparing.is_some() {
                held.asked_too_soon += 1;
                return Err(Status::unavailable("Still getting ready"));
            }
        }
        if let Some(at) = &self.machines {
            let name = MachineName(name);
            let made = at.create(&name, &From::Base, size(asked));
            let made = made.await.map_err(said)?;
            return Ok(Response::new(CreateVirtualMachineResponse {
                machine: Some(on_the_wire(made)),
            }));
        }
        let machine = VirtualMachine {
            name: name.clone(),
            power: MachinePower::Running as i32,
            size: asked,
            ..Default::default()
        };
        let mut held = self.held.lock().unwrap();
        held.machines.insert(name, machine.clone());
        Ok(Response::new(CreateVirtualMachineResponse {
            machine: Some(machine),
        }))
    }

    async fn start_virtual_machine(
        &self,
        request: Request<StartVirtualMachineRequest>,
    ) -> Answer<StartVirtualMachineResponse> {
        let asked = request.into_inner();
        if let Some((at, machine)) = self.there(&asked.name).await? {
            at.start(&machine.id, size(asked.size))
                .await
                .map_err(said)?;
        }
        self.power(&asked.name, MachinePower::Running);
        Ok(Response::new(StartVirtualMachineResponse {}))
    }

    async fn stop_virtual_machine(
        &self,
        request: Request<StopVirtualMachineRequest>,
    ) -> Answer<StopVirtualMachineResponse> {
        let name = request.into_inner().name;
        if let Some((at, machine)) = self.there(&name).await? {
            at.stop(&machine.id).await.map_err(said)?;
        }
        self.power(&name, MachinePower::Asleep);
        Ok(Response::new(StopVirtualMachineResponse {}))
    }

    async fn delete_virtual_machine(
        &self,
        request: Request<DeleteVirtualMachineRequest>,
    ) -> Answer<DeleteVirtualMachineResponse> {
        let name = request.into_inner().name;
        if let Some((at, machine)) = self.there(&name).await? {
            at.delete(&machine.id).await.map_err(said)?;
        }
        self.held.lock().unwrap().machines.remove(&name);
        Ok(Response::new(DeleteVirtualMachineResponse {}))
    }

    async fn run_in_machine(
        &self,
        request: Request<RunInMachineRequest>,
    ) -> Answer<RunInMachineResponse> {
        let asked = request.into_inner();
        let Some((at, machine)) = self.there(&asked.name).await? else {
            return Err(Status::unimplemented("nothing runs in a pretend machine"));
        };
        let ran = at.run(&machine.id, &asked.script, &asked.input);
        let ran = ran.await.map_err(said)?;
        Ok(Response::new(RunInMachineResponse {
            exit_code: ran.exit_code,
            stdout: ran.stdout,
            stderr: ran.stderr,
        }))
    }

    async fn save_machine_copy(
        &self,
        _: Request<SaveMachineCopyRequest>,
    ) -> Answer<SaveMachineCopyResponse> {
        Ok(Response::new(SaveMachineCopyResponse::default()))
    }

    async fn delete_machine_copy(
        &self,
        _: Request<DeleteMachineCopyRequest>,
    ) -> Answer<DeleteMachineCopyResponse> {
        Ok(Response::new(DeleteMachineCopyResponse {}))
    }
}
