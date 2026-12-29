use std::fs;
use std::path::Path;

use vm_core::Computer;

/// What this machine has, by what anybody on it may read.
pub fn facts() -> Computer {
    let read = |path| fs::read_to_string(path).unwrap_or_default();
    let is = |path| Path::new(path).exists();
    Computer {
        mac: None,
        is_x86_64: cfg!(target_arch = "x86_64"),
        is_container: is("/run/systemd/container") || is("/.dockerenv"),
        has_systemd: is("/run/systemd/system"),
        has_cgroup_2: is("/sys/fs/cgroup/cgroup.controllers"),
        runs_machines: false,
        is_a_machine: false,
        all_memory_mib: 0,
        free_disk: os::fs::free_space(Path::new("/var/lib")).unwrap_or(0),
        has_image: vm_core::image().is_some(),
    }
    .reading(&read("/proc/cpuinfo"), &read("/proc/meminfo"))
}
