use super::*;

/// `name`'s agent process, pinned by its lock once it holds it.
async fn agent_process(net: &Net, name: &str) -> os::process::ProcessRef {
    let dir = net.agent_dir(name).unwrap();
    observe::until(&format!("{name}'s agent to hold its lock"), || {
        let holder = agent_dir::lock_holder(&dir);
        async move {
            match holder {
                Ok(agent_dir::Holder::Process(process)) => Ok(process),
                other => Err(format!("{other:?}")),
            }
        }
    })
    .await
    .unwrap()
}

/// A crashed daemon's agents keep running, waiting for the next one;
/// when the net ends first, no daemon is left to stop them, and the
/// net ends them itself.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_ends_the_agents_of_a_host_whose_daemon_is_down() {
    let mut net = Net::start(
        Topology::new()
            .host("desk")
            .agent(AgentDecl::new("worker", "desk")),
    )
    .await
    .unwrap();
    let worker = agent_process(&net, "worker").await;
    net.kill_daemon("desk").await.unwrap();
    assert!(worker.alive(), "the agent outlives its daemon");
    net.shutdown().await.unwrap();
    assert!(
        !worker.alive(),
        "agent process {} outlived the net",
        worker.pid()
    );
}

/// Names the agent directory [`helper_holds_a_strangers_lock`] holds.
const STRANGER_ENV: &str = "TESTNET_TEST_STRANGER_AGENT";
/// What it prints once it holds the lock and serves the socket.
const STRANGER_HELD: &str = "testnet-test: the stranger holds its lock";

/// Not a test of its own: the process the test below starts, an agent
/// of another installation as its lock and socket show it. It takes the
/// lock of the directory [`STRANGER_ENV`] names, serves the directory's
/// agent socket, says so, and waits for its input to close. Run without
/// that variable, it does nothing.
#[test]
fn helper_holds_a_strangers_lock() {
    use std::io::Write as _;
    let Some(dir) = std::env::var_os(STRANGER_ENV) else {
        return;
    };
    let dir = Path::new(&dir);
    let _lock = agent_dir::lock(dir).unwrap().expect("the lock is free");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    std::fs::create_dir_all(dir.join(agent_dir::PRIVATE)).unwrap();
    let mut listener = {
        let _entered = runtime.enter();
        agent_dir::local_socket::LocalListener::bind(&agent_dir::agent_sock::path(dir)).unwrap()
    };
    runtime.spawn(async move {
        while let Ok(stream) = listener.accept().await {
            drop(stream);
        }
    });
    println!("{STRANGER_HELD}");
    std::io::stdout().flush().unwrap();
    let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut Vec::new());
}

/// A link inside the net to another installation's agents, as a
/// workspace or an agents folder might hold, leads teardown nowhere: the
/// net ends only the agents in its own hosts' agent folders, and
/// follows no symbolic link or junction to find them.
#[tokio::test(flavor = "multi_thread")]
async fn teardown_follows_no_link_out_of_the_net() {
    use std::io::BufRead as _;
    let net = Net::start(Topology::new().host("desk")).await.unwrap();
    let stranger = tempfile::tempdir().unwrap();
    let agents = stranger.path().join(node::AGENTS);
    let theirs = agents.join("theirs");
    std::fs::create_dir_all(&theirs).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "net::teardown_tests::helper_holds_a_strangers_lock",
            "--nocapture",
        ])
        .env(STRANGER_ENV, &theirs)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut said = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(
        said.by_ref()
            .map_while(Result::ok)
            .any(|line| line.trim() == STRANGER_HELD),
        "the stranger ended without taking its lock: {:?}",
        child.wait()
    );
    std::thread::spawn(move || said.for_each(drop));
    let desk = net.host("desk").unwrap().clone();
    std::fs::create_dir_all(&desk.work).unwrap();
    os::testing::faults::link_dir(stranger.path(), &desk.work.join("elsewhere")).unwrap();
    let own = node::profile_dir(&desk.data_dir, desk.profile).join(node::AGENTS);
    std::fs::create_dir_all(&own).unwrap();
    os::testing::faults::link_dir(&theirs, &own.join("linked")).unwrap();

    net.shutdown().await.unwrap();
    let alive = child.try_wait().unwrap().is_none();
    drop(child.stdin.take());
    let _ = child.wait();
    assert!(alive, "teardown ended another installation's agent");
}
