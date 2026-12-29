//! The two ends of a virtual machine on a Mac that amux itself is.

#[cfg(target_os = "macos")] // out of scope on Windows: holding sandboxes; computers use Firecracker
pub fn run(dir: &std::path::Path, asleep: bool) -> anyhow::Result<()> {
    #[cfg(target_arch = "aarch64")]
    {
        let first = if asleep {
            mac_vm::First::Wait
        } else {
            mac_vm::First::Boot
        };
        mac_vm::serve(dir, first)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (dir, asleep);
        anyhow::bail!("this Mac has an Intel processor")
    }
}

/// Tells systemd, which started this, that others may start.
#[cfg(target_os = "linux")] // out of scope on Windows: holding sandboxes; machines run Linux
pub fn say_ready() {
    let Some(socket) = std::env::var_os("NOTIFY_SOCKET") else {
        return;
    };
    let said = std::os::unix::net::UnixDatagram::unbound()
        .and_then(|from| from.send_to(b"READY=1", socket));
    if let Err(error) = said {
        tracing::warn!("systemd doesn't hear that the network is there: {error}");
    }
}
