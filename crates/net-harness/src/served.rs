//! Subprocess handle for `testnet serve`: spawns the served network in its own
//! process, waits for its JSON readiness line, talks to its TCP control door,
//! and shuts it down cleanly on `shutdown` or `Drop`.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::PREBUILT_ENV;
use crate::door::{Control, Readiness, Reply};

/// Configuration for spawning a `testnet serve` subprocess.
pub struct ServeOptions {
    pub testnet: PathBuf,
    pub topology: PathBuf,
    pub binaries: PathBuf,
    pub root_in: Option<PathBuf>,
    pub current_dir: Option<PathBuf>,
    pub stderr: Stdio,
    pub env: Vec<(String, String)>,
    pub env_remove: Vec<String>,
    pub readiness_timeout: Duration,
}

impl ServeOptions {
    pub fn new(testnet: PathBuf, topology: PathBuf, binaries: PathBuf) -> Self {
        Self {
            testnet,
            topology,
            binaries,
            root_in: None,
            current_dir: None,
            stderr: Stdio::inherit(),
            env: Vec::new(),
            env_remove: Vec::new(),
            readiness_timeout: Duration::from_secs(300),
        }
    }
}

/// A running `testnet serve` process with its parsed [`Readiness`] and lazy
/// persistent TCP control door.
pub struct ServedProcess {
    child: Option<Child>,
    pub ready: Readiness,
    door: Option<(BufReader<TcpStream>, TcpStream)>,
}

impl ServedProcess {
    pub fn spawn(options: ServeOptions) -> Result<Self, String> {
        let mut cmd = Command::new(&options.testnet);
        cmd.arg("serve").arg(&options.topology);
        if let Some(root_in) = &options.root_in {
            cmd.arg("--root-in").arg(root_in);
        }
        if let Some(dir) = &options.current_dir {
            cmd.current_dir(dir);
        }
        for key in &options.env_remove {
            cmd.env_remove(key);
        }
        for (key, value) in &options.env {
            cmd.env(key, value);
        }
        cmd.env(PREBUILT_ENV, &options.binaries)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(options.stderr);

        let mut child = cmd
            .spawn()
            .map_err(|error| format!("starting {}: {error}", options.testnet.display()))?;
        let stdout = child.stdout.take().expect("piped");
        let (sent, readiness) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = BufReader::new(stdout).read_line(&mut line);
            let _ = sent.send(line);
        });
        let ready = match readiness.recv_timeout(options.readiness_timeout) {
            Ok(line) if !line.trim().is_empty() => serde_json::from_str::<Readiness>(line.trim())
                .map_err(|error| format!("reading served net readiness: {error}")),
            Ok(_) => Err("the served net exited before it was ready".to_owned()),
            Err(_) => Err("the served net readiness timed out".to_owned()),
        };
        match ready {
            Ok(ready) => Ok(Self {
                child: Some(child),
                ready,
                door: None,
            }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    fn door(&mut self) -> Result<&mut (BufReader<TcpStream>, TcpStream), String> {
        if self.door.is_none() {
            let stream = TcpStream::connect(self.ready.control)
                .map_err(|error| format!("connecting to served door: {error}"))?;
            let reader = BufReader::new(
                stream
                    .try_clone()
                    .map_err(|error| format!("cloning served door stream: {error}"))?,
            );
            self.door = Some((reader, stream));
        }
        Ok(self.door.as_mut().expect("door just connected"))
    }

    /// Sends one [`Control`] verb over the TCP door and returns its JSON answer.
    pub fn call(&mut self, control: Control) -> Result<Value, String> {
        let encoded = serde_json::to_string(&control)
            .map_err(|error| format!("encoding {control:?}: {error}"))?;
        let (reader, writer) = self.door()?;
        writeln!(writer, "{encoded}")
            .and_then(|()| writer.flush())
            .map_err(|error| format!("writing {control:?}: {error}"))?;
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|error| format!("reading reply for {control:?}: {error}"))?;
        match serde_json::from_str::<Reply>(line.trim())
            .map_err(|error| format!("decoding reply for {control:?}: {error}"))?
        {
            Reply::Ok(value) => Ok(value),
            Reply::Error { kind, message } => Err(format!("{control:?}: {kind:?}: {message}")),
        }
    }

    /// Sends `Control::Shutdown`, waits up to 60s for a clean exit, then kills
    /// the subprocess if it is still running.
    pub fn shutdown(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        if let Ok((_, writer)) = self.door()
            && let Ok(encoded) = serde_json::to_string(&Control::Shutdown)
        {
            let _ = writeln!(writer, "{encoded}");
            let _ = writer.flush();
        }
        self.door = None;
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for ServedProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take()
            && matches!(child.try_wait(), Ok(None))
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
