//! `mac-vm <folder> [wait]` runs the machine `<folder>/machine.json`
//! describes, or waits to be told to load a saved one.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = args.next().unwrap_or_else(|| ".".to_owned());
    let first = match args.next().as_deref() {
        Some("wait") => mac_vm::First::Wait,
        _ => mac_vm::First::Boot,
    };
    mac_vm::serve(folder.as_ref(), first)
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
fn main() {}
