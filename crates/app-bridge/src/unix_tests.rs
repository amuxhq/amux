//! The wait a watcher makes on the wake descriptor and the stop latch.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::*;

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn start_config(dir: &TempDir) -> StartConfig {
    StartConfig {
        data_dir: dir.0.to_string_lossy().into_owned(),
        device_name: "test-phone".into(),
        log_path: None,
        discovery_scope: String::new(),
        lan: false,
        lan_bind: None,
        relay_tcp: None,
        relay_quic: None,
        relay_root: None,
        telemetry: false,
        auto_reports: false,
    }
}

#[test]
fn a_ring_wakes_the_wait_and_a_stop_ends_it() {
    let dir = TempDir::new("app-bridge-wake");
    let runtime = runtime_start(start_config(&dir)).expect("start runtime");

    let _ = runtime.step();
    runtime.ring();
    assert_eq!(runtime.wait_wake(5_000), 1);

    let (ended, end) = std::sync::mpsc::channel();
    let watched = Arc::clone(&runtime);
    let watcher = std::thread::spawn(move || {
        loop {
            let ready = watched.wait_wake(-1);
            if ready < 0 {
                let _ = ended.send(ready);
                return;
            }
        }
    });
    runtime.stop();
    assert_eq!(
        end.recv_timeout(Duration::from_secs(30)),
        Ok(-1),
        "the stop ends the wait"
    );
    watcher.join().expect("watcher");
    assert_eq!(runtime.wait_wake(0), -1);
}

#[test]
fn an_interrupt_ends_the_wait_even_after_a_step_drained_the_wake() {
    let dir = TempDir::new("app-bridge-interrupt");
    let runtime = runtime_start(start_config(&dir)).expect("start runtime");

    runtime.interrupt_wake();
    let _ = runtime.step();
    let (ended, end) = std::sync::mpsc::channel();
    let watched = Arc::clone(&runtime);
    let watcher = std::thread::spawn(move || {
        let _ = ended.send(watched.wait_wake(-1));
    });
    assert_eq!(
        end.recv_timeout(Duration::from_secs(5)),
        Ok(-1),
        "the interrupt still ends the wait"
    );
    watcher.join().expect("watcher");
    runtime.interrupt_wake();
    assert_eq!(runtime.wait_wake(-1), -1);
    runtime.stop();
    assert_eq!(runtime.wait_wake(0), -1);
}
