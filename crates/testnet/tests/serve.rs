//! `testnet serve` from a client's point of view: a topology file started
//! by the built binary publishes its readiness as one line, the amux binary
//! lists a served host's agents through that host's own config, and the
//! door answers a driver's verbs until it is told to shut down.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use net_harness::door::{ErrorKind, Readiness, Reply};
use net_harness::{PATIENCE, until};
use serde_json::{Value, json};

/// A connection to the door that sends one request per line and reads one
/// reply per line.
struct Door {
    stream: BufReader<TcpStream>,
}

impl Door {
    fn connect(addr: SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).expect("the door answers");
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        Self {
            stream: BufReader::new(stream),
        }
    }

    fn send_raw(&mut self, line: &str) {
        let stream = self.stream.get_mut();
        stream.write_all(line.as_bytes()).unwrap();
        stream.write_all(b"\n").unwrap();
    }

    fn reply(&mut self) -> Reply {
        let mut line = String::new();
        self.stream.read_line(&mut line).expect("a reply line");
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{line:?}: {error}"))
    }

    fn call(&mut self, request: Value) -> Reply {
        self.send_raw(&request.to_string());
        self.reply()
    }

    fn ok(&mut self, request: Value) -> Value {
        match self.call(request.clone()) {
            Reply::Ok(value) => value,
            Reply::Error { kind, message } => panic!("{request}: {kind:?}: {message}"),
        }
    }
}

/// The served process, killed if the test fails before it shuts down.
struct Served(std::process::Child);

impl Drop for Served {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn error_kind(reply: Reply) -> ErrorKind {
    match reply {
        Reply::Error { kind, .. } => kind,
        Reply::Ok(value) => panic!("an error, not {value}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_door_serves_a_topology_to_a_real_client_once_it_publishes_readiness() {
    let dir = tempfile::tempdir().unwrap();
    let topology = dir.path().join("two-hosts.json");
    std::fs::write(
        &topology,
        json!({
            "hosts": [{"name": "desk"}, {"name": "laptop"}],
            "links": [{"a": "desk", "b": "laptop"}],
            "agents": [
                {"name": "writer", "host": "desk", "prompt": "write",
                 "script": {"steps": [{"text": {"chunks": ["a draft"]}}, "turn_end"]}},
                {"name": "reviewer", "host": "laptop", "kind": "codex"}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let mut served = Served(
        Command::new(source_tree::bin!("testnet"))
            .arg("serve")
            .arg(&topology)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("testnet serve starts"),
    );
    // Readiness is one line, published once the net is ready: nothing is
    // assumed by sleeping.
    let mut stdout = BufReader::new(served.0.stdout.take().unwrap());
    let readiness: Readiness = tokio::task::spawn_blocking(move || {
        let mut line = String::new();
        stdout.read_line(&mut line).expect("a readiness line");
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{line:?}: {error}"))
    })
    .await
    .unwrap();
    assert_eq!(
        readiness
            .hosts
            .iter()
            .map(|host| host.name.as_str())
            .collect::<Vec<_>>(),
        ["desk", "laptop"]
    );
    assert_eq!(readiness.agents.len(), 2);

    // The real client: the amux binary, pointed at the served host's
    // installation config, lists its agent.
    let desk = &readiness.hosts[0];
    let listed = tokio::process::Command::new(net_harness::Binaries::built().amux())
        .arg("--config")
        .arg(&desk.config)
        .arg("ls")
        .env_remove("AMUX_LOG")
        .output()
        .await
        .unwrap();
    let listing = String::from_utf8_lossy(&listed.stdout);
    assert!(
        listed.status.success() && listing.contains("writer"),
        "amux ls: {listing}\n{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    println!("amux ls against the served desk:\n{listing}");

    let control = readiness.control;
    tokio::task::spawn_blocking(move || {
        let mut door = Door::connect(control);
        // Dispatch and results.
        // The laptop's fleet is its own agent and, once its inventory of
        // the desk has caught up, the desk's.
        let deadline = Instant::now() + PATIENCE;
        loop {
            let inventory = door.ok(json!({"Inventory": {"host": "laptop"}}));
            let mut names: Vec<&str> = inventory["agents"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|agent| agent["name"].as_str())
                .collect();
            names.sort_unstable();
            assert!(names.contains(&"reviewer"), "{names:?}");
            if names == ["reviewer", "writer"] {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the desk's agent never listed: {names:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        // Beside the agents, the hosts they run on, with the trust a
        // client filters them by.
        let inventory = door.ok(json!({"Inventory": {"host": "laptop"}}));
        assert!(
            inventory["hosts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|host| host["name"] == "desk" && host["trust"] == "TRUSTED"),
            "{inventory}"
        );
        assert_eq!(
            door.ok(json!({"Link": {"a": "desk", "b": "laptop"}}))["up"],
            true
        );
        door.ok(json!({"Sever": {"a": "desk", "b": "laptop"}}));
        let deadline = Instant::now() + PATIENCE;
        while door.ok(json!({"Link": {"a": "desk", "b": "laptop"}}))["up"] == true {
            assert!(Instant::now() < deadline, "the severed link stays up");
            std::thread::sleep(Duration::from_millis(50));
        }
        door.ok(json!({"Restore": {"a": "desk", "b": "laptop"}}));

        // Validation and error propagation, typed.
        assert_eq!(
            error_kind(door.call(json!({"Sever": {"a": "desk"}}))),
            ErrorKind::Invalid
        );
        door.send_raw("not json");
        assert_eq!(error_kind(door.reply()), ErrorKind::Invalid);
        assert_eq!(
            error_kind(door.call(json!({"KillDaemon": {"host": "nowhere"}}))),
            ErrorKind::Invalid
        );
        assert_eq!(
            error_kind(door.call(json!({"Rewind": {"host": "desk"}}))),
            ErrorKind::Refused,
            "no checkpoint yet"
        );

        // Ordering: requests written together are answered in order.
        door.send_raw(
            &[
                json!({"Link": {"a": "desk", "b": "nowhere"}}),
                json!({"OpenGate": {"name": "g"}}),
                json!({"Block": {"host": "laptop", "agent": "writer"}}),
            ]
            .map(|request| request.to_string())
            .join("\n"),
        );
        assert_eq!(error_kind(door.reply()), ErrorKind::Invalid);
        assert!(matches!(door.reply(), Reply::Ok(value) if value["installed"] == "gate g open"));
        assert_eq!(door.reply(), Reply::Ok(json!("holds")));

        // Teardown: Shutdown answers, the process ends, the socket closes.
        assert_eq!(door.ok(json!("Shutdown")), json!("shut down"));
    })
    .await
    .unwrap();
    let exited = until("testnet serve to exit after Shutdown", || {
        std::future::ready(
            served
                .0
                .try_wait()
                .unwrap()
                .ok_or_else(|| "still running".to_owned()),
        )
    })
    .await
    .unwrap();
    assert!(exited.success(), "{exited:?}");
    assert!(
        TcpStream::connect(control).is_err(),
        "the control socket closed"
    );
}
