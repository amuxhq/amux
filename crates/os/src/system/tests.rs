use super::*;

/// Every desktop system says its version, which starts with a number:
/// Windows' `10.0.<build>.<revision>`, macOS's product version, Linux's
/// kernel release.
#[test]
fn the_system_says_its_version() {
    let version = version().expect("a version");
    assert!(
        version.starts_with(|c: char| c.is_ascii_digit()) && version.contains('.'),
        "{version}"
    );
    if std::env::consts::OS == "windows" {
        let parts: Vec<&str> = version.split('.').collect();
        assert!(
            (3..=4).contains(&parts.len()) && parts.iter().all(|part| part.parse::<u32>().is_ok()),
            "{version}"
        );
    }
}

#[test]
fn a_host_name_loses_its_mdns_suffix() {
    assert_eq!(without_mdns_suffix("Adas-MacBook.local"), "Adas-MacBook");
    assert_eq!(without_mdns_suffix("build-host"), "build-host");
}

/// Every desktop system names itself, in text a host name could be, with
/// no mDNS suffix; on Linux, the kernel's host name.
#[test]
fn the_system_names_this_computer() {
    let name = computer_name().expect("a name");
    assert!(!name.trim().is_empty() && !name.contains('\0'), "{name:?}");
    assert!(!name.ends_with(".local"), "{name}");
    if let Ok(kernel) = std::fs::read_to_string("/proc/sys/kernel/hostname") {
        let kernel = kernel.trim();
        assert_eq!(name, kernel.strip_suffix(".local").unwrap_or(kernel));
    }
}

#[test]
fn a_threads_time_moves_as_it_runs() {
    let Ok(began) = super::thread_time() else {
        return; // Windows does not say.
    };
    while super::thread_time().unwrap() == began {
        std::hint::spin_loop();
    }
    assert!(super::thread_time().unwrap() > began);
}

#[test]
fn open_file_limit_can_be_raised() {
    let limit = super::raise_open_files(4096).expect("raise_open_files succeeds");
    if let Some(effective) = limit {
        assert!(effective >= 256, "effective limit {effective}");
    }
}

/// What was only asked for isn't written, and what was written is, at once.
#[cfg(unix)] // out of scope on Windows: holding sandboxes
#[test]
fn a_process_has_the_memory_it_wrote() {
    const SIZE: usize = 256 << 20;
    let has = || super::written_memory(std::process::id()).unwrap();
    if super::written_memory(std::process::id()).is_err() {
        return; // Only a Mac says.
    }
    let before = has();
    let mut some = vec![0u8; SIZE];
    let asked = has();
    some.iter_mut().step_by(4096).for_each(|byte| *byte = 1);
    let written = has();
    drop(std::hint::black_box(some));
    let half = SIZE as u64 / 2;
    assert!(asked < before + half, "{before}, {asked}");
    assert!(written > asked + half, "{asked}, {written}");
}
