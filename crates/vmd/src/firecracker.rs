//! Asking one Firecracker process, over its socket.

use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use vm_core::Process;

use crate::host::Place;
use crate::machine::{Machine, Made};

/// Saving 8 GB to a slow disk takes minutes.
const PATIENCE: Duration = Duration::from_secs(600);
/// From a process starting to its socket answering.
const STARTS_WITHIN: Duration = Duration::from_secs(5);

fn ask(socket: &Path, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
    let mut stream = UnixStream::connect(socket).context("Firecracker isn't answering")?;
    stream.set_read_timeout(Some(PATIENCE))?;
    let body = body.map(Value::to_string).unwrap_or_default();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: vm\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    let (status, body) = read_response(&mut stream).with_context(|| format!("{method} {path}"))?;
    if status >= 300 {
        bail!("{method} {path}: {}", String::from_utf8_lossy(&body));
    }
    if body.is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_slice(&body)?)
}

fn read_response(stream: &mut impl std::io::Read) -> Result<(u16, Vec<u8>)> {
    let mut got = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        if let Some(end) = got.windows(4).position(|four| four == b"\r\n\r\n") {
            let head = std::str::from_utf8(&got[..end])?;
            let status = head.split(' ').nth(1).context("no status")?.parse()?;
            let length: usize = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .map_or(Ok(0), |(_, value)| value.trim().parse())?;
            let mut body = got.split_off(end + 4);
            let had = body.len();
            body.resize(length.max(had), 0);
            stream.read_exact(&mut body[had..])?;
            return Ok((status, body));
        }
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            bail!("Firecracker ended without an answer");
        }
        got.extend_from_slice(&buffer[..read]);
    }
}

/// What a live process is doing. One that was only just started is given
/// time to open its socket.
pub fn state(socket: &Path) -> Result<Process> {
    let started = Instant::now();
    let said = loop {
        match ask(socket, "GET", "/", None) {
            Ok(said) => break said,
            Err(error) if started.elapsed() > STARTS_WITHIN => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    match said["state"].as_str() {
        Some("Running") => Ok(Process::Running),
        Some("Paused") => Ok(Process::Paused),
        Some("Not started") => Ok(Process::Empty),
        other => bail!("Firecracker says it is {other:?}"),
    }
}

pub fn set_running(socket: &Path, running: bool) -> Result<()> {
    let state = if running { "Resumed" } else { "Paused" };
    ask(socket, "PATCH", "/vm", Some(&json!({ "state": state })))?;
    Ok(())
}

/// Writes the pages in use into `memory`, leaving what else is in that file:
/// after a wake the rest of them are only there.
pub fn save(socket: &Path, state: &Path, memory: &Path) -> Result<()> {
    let body = json!({
        "snapshot_type": "Diff",
        "snapshot_path": state,
        "mem_file_path": memory,
        "sync_snapshot_files": true,
    });
    ask(socket, "PUT", "/snapshot/create", Some(&body))?;
    Ok(())
}

pub fn load(socket: &Path, state: &Path, memory: &Path) -> Result<()> {
    let body = json!({
        "snapshot_path": state,
        "mem_backend": { "backend_type": "File", "backend_path": memory },
        "resume_vm": true,
    });
    ask(socket, "PUT", "/snapshot/load", Some(&body))?;
    Ok(())
}

/// What a machine is started with.
pub fn boot_config(machine: &Machine, place: Place, made: &Made) -> serde_json::Value {
    let id = machine.id();
    let (inside, outside) = (place.inside(), place.outside());
    let name = &machine.name;
    let args = format!(
        "root=/dev/vda rw console=ttyS0 quiet loglevel=3 reboot=k panic=1 net.ifnames=0 \
         systemd.show_status=no systemd.hostname={name} systemd.machine_id={id} \
         ip={inside}::{outside}:255.255.255.252:{name}:eth0:none:{outside}"
    );
    let drive = |id: &str, own: bool| {
        json!({
            "drive_id": id,
            "path_on_host": machine.file(id),
            "is_root_device": own,
            "is_read_only": !own,
            // Without this the machine's flushes are ignored, and a power
            // cut loses what a database had made sure of.
            "cache_type": "Writeback",
            // Files deleted inside give their room back.
            "discard": own,
        })
    };
    json!({
        "boot-source": { "kernel_image_path": machine.file("kernel"), "boot_args": args },
        "machine-config": {
            "vcpu_count": made.size.cpus,
            "mem_size_mib": made.size.memory_mib,
        },
        "drives": [drive("disk", true), drive("tools", false)],
        "network-interfaces": [{
            "iface_id": "eth0",
            "guest_mac": place.mac(),
            "host_dev_name": place.tap(),
        }],
        // What it stops using goes back to the computer while it runs.
        // Nothing is ever taken from it.
        "balloon": {
            "amount_mib": 0,
            "deflate_on_oom": false,
            "free_page_reporting": true,
        },
        "vsock": { "guest_cid": 3, "uds_path": machine.file("vsock") },
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::machine::Size;

    const SIZE: Size = Size {
        cpus: 2,
        memory_mib: 4096,
    };

    /// A stream that hands out one byte at a time.
    struct Drip(Vec<u8>);

    impl std::io::Read for Drip {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() || into.is_empty() {
                return Ok(0);
            }
            into[0] = self.0.remove(0);
            Ok(1)
        }
    }

    /// Without it a computer never gets back what a machine once used.
    #[test]
    fn a_machine_starts_able_to_give_memory_back() {
        let machine = Machine::of_a_test(PathBuf::from("/machines/a"));
        let place = Place {
            network: [10, 213],
            number: 1,
        };
        let made = Made {
            number: 1,
            copy: None,
            repository: String::new(),
            asked: SIZE,
            size: SIZE,
            at_ms: 0,
            links_to: None,
        };
        let config = boot_config(&machine, place, &made);
        assert_eq!(config["balloon"]["free_page_reporting"], json!(true));
        assert_eq!(config["balloon"]["amount_mib"], json!(0));
    }

    #[test]
    fn an_answer_in_pieces_is_read_whole() {
        let answer = b"HTTP/1.1 400 \r\nServer: x\r\nContent-length: 5\r\n\r\nwrong";
        let (status, body) = read_response(&mut Drip(answer.to_vec())).unwrap();
        assert_eq!((status, body.as_slice()), (400, &b"wrong"[..]));
        assert!(read_response(&mut Drip(answer[..40].to_vec())).is_err());
    }
}
