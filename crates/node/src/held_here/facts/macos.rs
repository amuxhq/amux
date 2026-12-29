use std::path::Path;

use vm_core::Computer;

/// What this Mac has.
pub fn facts() -> Computer {
    let number = |name: &str| -> u64 {
        let told = std::process::Command::new("sysctl")
            .args(["-n", name])
            .output();
        let told = told.map(|told| String::from_utf8_lossy(&told.stdout).trim().parse());
        told.ok().and_then(Result::ok).unwrap_or(0)
    };
    let all_memory_mib = os::system::total_memory_bytes().unwrap_or(0) >> 20;
    let version = os::system::version().unwrap_or_default();
    let major = version
        .split('.')
        .next()
        .and_then(|major| major.parse().ok());
    Computer {
        mac: Some(vm_core::Mac {
            is_apple_silicon: cfg!(target_arch = "aarch64"),
            is_new_enough: major.unwrap_or(0) >= 15,
        }),
        is_x86_64: false,
        is_container: false,
        has_systemd: false,
        has_cgroup_2: false,
        runs_machines: number("kern.hv_support") == 1,
        is_a_machine: false,
        all_memory_mib,
        free_disk: os::fs::free_space(Path::new("/System/Volumes/Data")).unwrap_or(0),
        has_image: false,
    }
}
