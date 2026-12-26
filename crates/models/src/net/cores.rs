//! Where a net's cores are between its steps.
//!
//! A checker compares, hashes and returns to the states it meets, so its
//! net is a value: [`AsValues`] restores the one core a step feeds from its
//! checkpoint, and takes it back after. A story told once, straight
//! through, returns to nothing: [`Alive`] keeps every core and store as
//! they are from one step to the next, over directories of their own, and
//! so costs little more than the cores' own steps. The cores, their drivers
//! and the order of deliveries are the same either way.

use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};

use agent_core::Agent;
use daemon_core::payload::{CallError, JobResult, Response};
use daemon_core::{AgentId, Daemon, HostId, Job, Output, ShellWork, StartOptions};
use interpret::testkind::TestKind;
use store::Sqlite;

use super::env::{Core, HostState, Journal, Process, rehome, with_scratch};
use crate::held::Held;

/// What steps a net's cores, and where they are in between.
pub trait Cores {
    /// Where the host's files are named to be.
    fn home(&self, id: HostId) -> PathBuf;

    /// Makes the host's store, and returns it as the net holds it.
    fn added(&mut self, id: HostId) -> Held;

    /// Builds the host's core over its store, hands it to `f` and returns
    /// what `f` did.
    fn start_host(
        &mut self,
        id: HostId,
        host: &mut HostState,
        options: StartOptions,
        f: impl FnOnce(&mut Daemon) -> Vec<Output>,
    ) -> Vec<Output>;

    /// Hands the running host's core to `f` and returns what `f` did.
    fn step_host(
        &mut self,
        id: HostId,
        host: &mut HostState,
        f: impl FnOnce(&mut Daemon) -> Vec<Output>,
    ) -> Vec<Output>;

    /// The host's core is gone; its store stays.
    fn stop_host(&mut self, id: HostId, host: &mut HostState);

    fn read_store<R>(&self, id: HostId, host: &HostState, f: impl FnOnce(&Sqlite) -> R) -> R;

    /// Writes the store of a host that is down, as something other than
    /// its daemon does to its files.
    fn write_store<R>(
        &mut self,
        id: HostId,
        host: &mut HostState,
        f: impl FnOnce(&mut Sqlite) -> R,
    ) -> R;

    fn read_core<R>(&self, id: HostId, host: &HostState, f: impl FnOnce(&Daemon) -> R) -> R;

    /// An agent's journal grew by `frame`, in the segment starting at
    /// `start`.
    fn journal_grew(&mut self, id: HostId, agent: AgentId, start: u64, frame: &[u8]);

    /// Process `p` has the core it starts with.
    fn start_agent(&mut self, p: usize, process: &mut Process, core: Agent<TestKind>);

    /// Hands the process's core to `f`; none when it has none.
    fn step_agent<R>(
        &mut self,
        p: usize,
        process: &mut Process,
        f: impl FnOnce(&mut Agent<TestKind>) -> R,
    ) -> Option<R>;

    /// Takes the process's core away for good, as the checkpoint its next
    /// incarnation resumes from.
    fn end_agent(&mut self, p: usize, process: &mut Process) -> Option<Vec<u8>>;

    /// Where the hosts' jobs are done for real; none has the net answer them
    /// as if they were.
    fn ground(&mut self) -> Option<&mut dyn Ground> {
        None
    }
}

/// What a net whose cores stay alive stands on: the drivers' work that a
/// file or a repository shows, done where its hosts have their files.
pub trait Ground {
    fn job(&mut self, host: HostId, job: Job) -> JobResult;

    /// Reads a blob a call asked for.
    fn read_file(&mut self, path: &Path, range: Range<u64>) -> Result<Response, CallError>;

    /// A process starts in `dir` from `spec`.
    fn spawned(&mut self, dir: &Path, spec: &wire::AgentSpec);

    /// An agent's process writes a blob into its directory.
    fn write_blob(&mut self, dir: &Path, hash: &[u8], bytes: &[u8]);

    /// What the folder an agent works in says of its repository.
    fn read_git(&mut self, spec: &wire::AgentSpec) -> Option<wire::Git>;

    /// The host took in the end of a turn of one of its agents.
    fn turn_ended(&mut self, host: HostId);

    /// What the host's core leaves to its shell.
    fn shell(&mut self, host: HostId, work: ShellWork);
}

/// Every core a value between steps, restored for each over this thread's
/// stores and directories: how a checker holds a net.
#[derive(Clone, Copy, Debug, Default)]
pub struct AsValues;

impl Cores for AsValues {
    fn home(&self, id: HostId) -> PathBuf {
        PathBuf::from(format!("/net/{}", interpret::to_hex(&id.0)))
    }

    fn added(&mut self, id: HostId) -> Held {
        let store = Sqlite::open_in_memory(id.0).expect("a store opens in memory");
        Held {
            core: Vec::new(),
            store: store.dump().expect("a store dumps"),
        }
    }

    fn start_host(
        &mut self,
        id: HostId,
        host: &mut HostState,
        options: StartOptions,
        f: impl FnOnce(&mut Daemon) -> Vec<Output>,
    ) -> Vec<Output> {
        let home = self.home(id).join("agents");
        with_scratch(|scratch| {
            let (slot, dir) = scratch.of(id);
            dir.lay_out(&host.journals);
            let (out, print) = slot.start_with(&mut host.held, options, f);
            host.print = Some(print);
            dir.reclaimed(&mut host.journals);
            rehome(out, dir.path(), &home)
        })
    }

    fn step_host(
        &mut self,
        id: HostId,
        host: &mut HostState,
        f: impl FnOnce(&mut Daemon) -> Vec<Output>,
    ) -> Vec<Output> {
        let home = self.home(id).join("agents");
        with_scratch(|scratch| {
            let (slot, dir) = scratch.of(id);
            dir.lay_out(&host.journals);
            let (out, print) = slot.with_core(&mut host.held, f);
            host.print = Some(print);
            dir.reclaimed(&mut host.journals);
            rehome(out, dir.path(), &home)
        })
    }

    fn stop_host(&mut self, _: HostId, host: &mut HostState) {
        host.held.core = Vec::new();
        host.print = None;
    }

    fn read_store<R>(&self, id: HostId, host: &HostState, f: impl FnOnce(&Sqlite) -> R) -> R {
        with_scratch(|scratch| scratch.of(id).0.read(&host.held.store, f))
    }

    fn write_store<R>(
        &mut self,
        id: HostId,
        host: &mut HostState,
        f: impl FnOnce(&mut Sqlite) -> R,
    ) -> R {
        with_scratch(|scratch| scratch.of(id).0.write(&mut host.held, f))
    }

    fn read_core<R>(&self, id: HostId, host: &HostState, f: impl FnOnce(&Daemon) -> R) -> R {
        let mut held = host.held.clone();
        with_scratch(|scratch| scratch.of(id).0.with_core(&mut held, |daemon| f(daemon)).0)
    }

    fn journal_grew(&mut self, _: HostId, _: AgentId, _: u64, _: &[u8]) {}

    fn start_agent(&mut self, _: usize, process: &mut Process, core: Agent<TestKind>) {
        process.core = Some(Core(core.value()));
    }

    fn step_agent<R>(
        &mut self,
        _: usize,
        process: &mut Process,
        f: impl FnOnce(&mut Agent<TestKind>) -> R,
    ) -> Option<R> {
        let Core(value) = process.core.as_ref()?;
        let mut core = Agent::from_value(value).expect("an agent's value restores");
        let result = f(&mut core);
        process.core = Some(Core(core.value()));
        Some(result)
    }

    fn end_agent(&mut self, _: usize, process: &mut Process) -> Option<Vec<u8>> {
        let Core(value) = process.core.take()?;
        let core = Agent::<TestKind>::from_value(&value).expect("an agent's value restores");
        Some(core.checkpoint())
    }
}

/// Every core kept alive between steps, and every host's agents in a
/// directory of their own under `root`.
pub struct Alive<G> {
    root: PathBuf,
    ground: G,
    hosts: HashMap<HostId, Host>,
    agents: HashMap<usize, Agent<TestKind>>,
}

/// A host's core while it runs, and its store while it does not.
enum Host {
    Up(Box<Daemon>),
    Down(Box<Sqlite>),
    /// Being started or stopped.
    Changing,
}

impl<G: Ground> Alive<G> {
    pub fn new(root: PathBuf, ground: G) -> Self {
        Self {
            root,
            ground,
            hosts: HashMap::new(),
            agents: HashMap::new(),
        }
    }

    fn core(&mut self, id: HostId) -> &mut Daemon {
        match self.hosts.get_mut(&id) {
            Some(Host::Up(daemon)) => daemon,
            _ => panic!("a host that is down is not stepped"),
        }
    }

    /// Lets go of the segments the core's step reclaimed.
    fn reclaimed(&self, id: HostId, journals: &mut std::collections::BTreeMap<AgentId, Journal>) {
        for (agent, journal) in journals.iter_mut().filter(|(_, journal)| journal.len() > 1) {
            let dir = daemon_core::ingest::journal_dir(&self.home(id).join("agents"), *agent);
            let left = journal::segments(&dir).unwrap_or_default();
            journal.retain(|start, _| left.contains(start));
        }
    }
}

impl<G: Ground> Cores for Alive<G> {
    fn home(&self, id: HostId) -> PathBuf {
        self.root.join(interpret::to_hex(&id.0))
    }

    fn added(&mut self, id: HostId) -> Held {
        fs::create_dir_all(self.home(id).join("agents")).expect("a directory for agents");
        let store = Sqlite::open_in_memory(id.0).expect("a store opens in memory");
        self.hosts.insert(id, Host::Down(Box::new(store)));
        Held {
            core: Vec::new(),
            store: store::Dump::default(),
        }
    }

    fn start_host(
        &mut self,
        id: HostId,
        host: &mut HostState,
        options: StartOptions,
        f: impl FnOnce(&mut Daemon) -> Vec<Output>,
    ) -> Vec<Output> {
        let agents = self.home(id).join("agents");
        let held = self.hosts.get_mut(&id).expect("the host was added");
        let Host::Down(store) = std::mem::replace(held, Host::Changing) else {
            panic!("a host that runs is not started");
        };
        *held = Host::Up(Box::new(Daemon::new(
            *store,
            StartOptions { agents, ..options },
        )));
        self.step_host(id, host, f)
    }

    fn step_host(
        &mut self,
        id: HostId,
        host: &mut HostState,
        f: impl FnOnce(&mut Daemon) -> Vec<Output>,
    ) -> Vec<Output> {
        let out = f(self.core(id));
        self.reclaimed(id, &mut host.journals);
        out
    }

    fn stop_host(&mut self, id: HostId, _: &mut HostState) {
        let held = self.hosts.get_mut(&id).expect("the host was added");
        *held = match std::mem::replace(held, Host::Changing) {
            Host::Up(daemon) => Host::Down(Box::new(daemon.into_store())),
            down => down,
        };
    }

    fn read_store<R>(&self, id: HostId, _: &HostState, f: impl FnOnce(&Sqlite) -> R) -> R {
        match self.hosts.get(&id) {
            Some(Host::Up(daemon)) => f(daemon.store()),
            Some(Host::Down(store)) => f(store),
            _ => panic!("the host was added"),
        }
    }

    fn write_store<R>(
        &mut self,
        id: HostId,
        _: &mut HostState,
        f: impl FnOnce(&mut Sqlite) -> R,
    ) -> R {
        match self.hosts.get_mut(&id) {
            Some(Host::Down(store)) => f(store),
            _ => panic!("only a host that is down has its store written from outside"),
        }
    }

    fn read_core<R>(&self, id: HostId, _: &HostState, f: impl FnOnce(&Daemon) -> R) -> R {
        match self.hosts.get(&id) {
            Some(Host::Up(daemon)) => f(daemon),
            _ => panic!("a host that is down has no core to read"),
        }
    }

    fn journal_grew(&mut self, id: HostId, agent: AgentId, start: u64, frame: &[u8]) {
        let dir = daemon_core::ingest::journal_dir(&self.home(id).join("agents"), agent);
        fs::create_dir_all(&dir).expect("the journal directory");
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(journal::segment_path(&dir, start))
            .and_then(|mut segment| segment.write_all(frame))
            .expect("the journal is written");
    }

    fn start_agent(&mut self, p: usize, _: &mut Process, core: Agent<TestKind>) {
        self.agents.insert(p, core);
    }

    fn step_agent<R>(
        &mut self,
        p: usize,
        _: &mut Process,
        f: impl FnOnce(&mut Agent<TestKind>) -> R,
    ) -> Option<R> {
        self.agents.get_mut(&p).map(f)
    }

    fn end_agent(&mut self, p: usize, _: &mut Process) -> Option<Vec<u8>> {
        self.agents.remove(&p).map(|core| core.checkpoint())
    }

    fn ground(&mut self) -> Option<&mut dyn Ground> {
        Some(&mut self.ground)
    }
}

#[cfg(test)]
mod tests {
    use provider_script::Step;

    use super::super::{Net, agent_spec, create, prompt, workspace_done};
    use super::*;

    /// Ground that refuses nothing and keeps nothing, as the net's own
    /// fakes do.
    struct Nowhere;

    impl Ground for Nowhere {
        fn job(&mut self, _: HostId, job: Job) -> JobResult {
            match job {
                Job::Workspace(job) => workspace_done(job).unwrap_or(JobResult::Done),
                _ => JobResult::Done,
            }
        }
        fn read_file(&mut self, _: &Path, _: Range<u64>) -> Result<Response, CallError> {
            Err(CallError::NoAgent)
        }
        fn spawned(&mut self, _: &Path, _: &wire::AgentSpec) {}
        fn write_blob(&mut self, _: &Path, _: &[u8], _: &[u8]) {}
        fn read_git(&mut self, _: &wire::AgentSpec) -> Option<wire::Git> {
            None
        }
        fn turn_ended(&mut self, _: HostId) {}

        fn shell(&mut self, _: HostId, _: ShellWork) {}
    }

    fn rest<C: Cores>(net: &mut Net<C>) {
        while let Some(&lane) = net.deliverable().first() {
            net.deliver(lane);
            assert_eq!(net.failure(), None);
        }
    }

    /// Two linked hosts, an agent on the first created with a prompt and
    /// sent another once its daemon has restarted; what was delivered and what
    /// both hosts then hold of it.
    fn story<C: Cores>(mut net: Net<C>) -> (Vec<String>, [store::Dump; 2]) {
        let hosts = [HostId([1; 16]), HostId([2; 16])];
        let desk = net.add_host("desk", hosts[0], vec![hosts[1]]);
        let laptop = net.add_host("laptop", hosts[1], vec![hosts[0]]);
        net.add_link(desk, laptop);
        net.start_host(desk, [1; 32]);
        net.start_host(laptop, [2; 32]);
        rest(&mut net);
        let agent = AgentId([7; 16]);
        let turn = |text: &str| {
            let chunks = vec![text.to_owned()];
            [Step::Text { chunks }, Step::TurnEnd]
        };
        net.add_agent(agent, "worker", &[turn("one"), turn("two")].concat());
        let spec = agent_spec(agent, "/work", None, Some("go"), 60_000, net.now_ms());
        net.client_call(desk, create("worker", spec));
        rest(&mut net);
        net.stop_host(desk);
        rest(&mut net);
        net.start_host(desk, [3; 32]);
        rest(&mut net);
        let process = net
            .process_of(agent)
            .expect("the agent outlives its daemon");
        net.relay(process, prompt(b"second", "again"))
            .expect("it is connected");
        rest(&mut net);
        let held = |h| net.read_held(h, |store| store.dump().expect("a store dumps"));
        let held = [held(desk), held(laptop)];
        (net.trace().to_vec(), held)
    }

    #[test]
    fn cores_kept_alive_tell_the_story_cores_held_as_values_tell() {
        let root = tempfile::tempdir().unwrap();
        let values = story(Net::new(true));
        let alive = story(Net::of(Alive::new(root.path().to_owned(), Nowhere), true));
        assert_eq!(values.0, alive.0);
        assert!(values.1 == alive.1, "the hosts hold the same");
    }
}
