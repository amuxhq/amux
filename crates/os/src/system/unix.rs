//! `os::system` on Unix: `sysctl` on Apple systems, the system property
//! on Android, `uname` elsewhere; `gethostname`, and on macOS `scutil`'s
//! Computer Name.

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(super) fn version() -> Option<String> {
    let name = c"kern.osproductversion";
    let mut buf = [0u8; 64];
    let mut len = buf.len();
    // SAFETY: `buf` and `len` describe a writable buffer that outlives the
    // call; the name is a NUL-terminated string.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    let text = &buf[..len.min(buf.len())];
    let text = text.split(|byte| *byte == 0).next().unwrap_or_default();
    Some(String::from_utf8_lossy(text).into_owned())
}

/// The Android release ("14"), not the kernel's, which says nothing of the
/// system a person has.
#[cfg(target_os = "android")]
pub(super) fn version() -> Option<String> {
    let mut value = [0 as std::ffi::c_char; libc::PROP_VALUE_MAX as usize];
    // SAFETY: the name is NUL-terminated, and `value` holds the
    // PROP_VALUE_MAX bytes the call may write, NUL included.
    let len = unsafe {
        libc::__system_property_get(c"ro.build.version.release".as_ptr(), value.as_mut_ptr())
    };
    if len <= 0 {
        return None;
    }
    // SAFETY: the call NUL-terminates what it writes.
    let release = unsafe { std::ffi::CStr::from_ptr(value.as_ptr()) };
    Some(release.to_string_lossy().into_owned())
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
pub(super) fn version() -> Option<String> {
    // SAFETY: uname fills the zeroed struct it is handed.
    let mut name: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut name) } != 0 {
        return None;
    }
    // SAFETY: uname NUL-terminates each field.
    let release = unsafe { std::ffi::CStr::from_ptr(name.release.as_ptr()) };
    Some(release.to_string_lossy().into_owned())
}

/// The Computer Name a Mac keeps apart from its host name.
#[cfg(target_os = "macos")]
pub(super) fn computer_name() -> Option<String> {
    let output = std::process::Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let name = String::from_utf8(output.stdout).ok()?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Every other Unix has only its host name.
#[cfg(not(target_os = "macos"))]
pub(super) fn computer_name() -> Option<String> {
    None
}

pub(super) fn host_name() -> Option<String> {
    // POSIX bounds a host name at 255 bytes, so this holds one and its NUL.
    let mut buf = [0u8; 256];
    // SAFETY: `buf` is writable for the `buf.len()` bytes handed over.
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return None;
    }
    let end = buf.iter().position(|byte| *byte == 0).unwrap_or(buf.len());
    String::from_utf8(buf[..end].to_vec()).ok()
}

#[cfg(target_os = "macos")]
mod host_metrics {
    use std::ffi::CString;
    use std::io;
    use std::mem::MaybeUninit;

    use crate::Pid;
    use crate::system::{MemoryMetric, MemorySample};

    const TASK_VM_INFO: libc::task_flavor_t = 22;

    // TASK_VM_INFO_REV1 is the stable prefix through `phys_footprint`.
    #[repr(C)]
    struct TaskVmInfoRev1 {
        virtual_size: u64,
        region_count: libc::integer_t,
        page_size: libc::integer_t,
        resident_size: u64,
        resident_size_peak: u64,
        device: u64,
        device_peak: u64,
        internal: u64,
        internal_peak: u64,
        external: u64,
        external_peak: u64,
        reusable: u64,
        reusable_peak: u64,
        purgeable_volatile_pmap: u64,
        purgeable_volatile_resident: u64,
        purgeable_volatile_virtual: u64,
        compressed: u64,
        compressed_peak: u64,
        compressed_lifetime: u64,
        phys_footprint: u64,
    }

    unsafe extern "C" {
        static mach_task_self_: libc::mach_port_t;
        fn task_name_for_pid(
            target_task: libc::mach_port_t,
            pid: libc::pid_t,
            task: *mut libc::mach_port_t,
        ) -> libc::kern_return_t;
        fn mach_port_deallocate(
            task: libc::mach_port_t,
            name: libc::mach_port_t,
        ) -> libc::kern_return_t;
    }

    pub(in crate::system) fn process_memory(pid: Pid) -> io::Result<MemorySample> {
        let pid = libc::pid_t::try_from(pid)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "pid exceeds pid_t"))?;
        // SAFETY: libSystem initializes the caller's task send right before
        // process startup.
        let own_task = unsafe { mach_task_self_ };
        let borrowed = pid == std::process::id() as libc::pid_t;
        let mut task = own_task;
        if !borrowed {
            // SAFETY: `task` points to writable storage and `pid` is a valid
            // pid_t. A successful call initializes the send right.
            let result = unsafe { task_name_for_pid(own_task, pid, &mut task) };
            if result != libc::KERN_SUCCESS {
                return sample_via_rusage(pid);
            }
        }

        let mut info = MaybeUninit::<TaskVmInfoRev1>::zeroed();
        let mut count = (size_of::<TaskVmInfoRev1>() / size_of::<libc::natural_t>())
            as libc::mach_msg_type_number_t;
        // SAFETY: `info` is aligned writable storage for `count` natural_t
        // words, and TASK_VM_INFO_REV1 initializes the entire prefix.
        let result = unsafe {
            libc::task_info(
                task,
                TASK_VM_INFO,
                info.as_mut_ptr().cast::<libc::integer_t>(),
                &mut count,
            )
        };
        if !borrowed {
            // SAFETY: a successful task_name_for_pid gave this process a send
            // right, which is released exactly once here.
            let _ = unsafe { mach_port_deallocate(own_task, task) };
        }
        if result != libc::KERN_SUCCESS {
            return sample_via_rusage(pid);
        }
        // SAFETY: task_info succeeded with the full REV1 count.
        let info = unsafe { info.assume_init() };
        Ok(MemorySample {
            bytes: info.phys_footprint,
            metric: MemoryMetric::PhysicalFootprint,
        })
    }

    /// `struct proc_regioninfo`.
    #[repr(C)]
    struct Region {
        kinds: [u32; 4],
        offset: u64,
        behavior: u32,
        user_wired_count: u32,
        user_tag: u32,
        pages_resident: u32,
        pages_shared_now_private: u32,
        pages_swapped_out: u32,
        pages_dirtied: u32,
        counts: [u32; 7],
        address: u64,
        size: u64,
    }

    pub(in crate::system) fn written_memory(pid: Pid) -> io::Result<u64> {
        const PROC_PIDREGIONINFO: libc::c_int = 7;
        let pid = libc::pid_t::try_from(pid)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "pid exceeds pid_t"))?;
        let mut pages = 0;
        let mut at = 0;
        loop {
            let mut region = MaybeUninit::<Region>::zeroed();
            let size = size_of::<Region>() as libc::c_int;
            // SAFETY: there is room for one region of that size.
            let wrote = unsafe {
                libc::proc_pidinfo(
                    pid,
                    PROC_PIDREGIONINFO,
                    at,
                    region.as_mut_ptr().cast(),
                    size,
                )
            };
            if wrote != size {
                // It answers none past the last region.
                return match at {
                    0 => Err(io::Error::last_os_error()),
                    // SAFETY: sysconf has no pointer arguments.
                    _ => Ok(pages * unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64),
                };
            }
            // SAFETY: the kernel filled all of it, and any bytes are numbers.
            let region = unsafe { region.assume_init() };
            pages += u64::from(region.pages_dirtied) + u64::from(region.pages_swapped_out);
            at = region.address + region.size;
        }
    }

    fn sample_via_rusage(pid: libc::pid_t) -> io::Result<MemorySample> {
        let mut usage = MaybeUninit::<libc::rusage_info_v0>::zeroed();
        // SAFETY: the buffer has the exact layout requested by
        // RUSAGE_INFO_V0 and is initialized on success.
        let result =
            unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V0, usage.as_mut_ptr().cast()) };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: proc_pid_rusage succeeded and initialized the V0 buffer.
        let usage = unsafe { usage.assume_init() };
        Ok(MemorySample {
            bytes: usage.ri_phys_footprint,
            metric: MemoryMetric::PhysicalFootprint,
        })
    }

    pub(in crate::system) fn machine_model() -> io::Result<String> {
        let name = CString::new("hw.model").expect("static sysctl name");
        let mut length = 0;
        // SAFETY: the first call requests only the required buffer length.
        if unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut length,
                std::ptr::null_mut(),
                0,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut bytes = vec![0_u8; length];
        // SAFETY: `bytes` owns `length` writable bytes and no new value is supplied.
        if unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                bytes.as_mut_ptr().cast(),
                &mut length,
                std::ptr::null_mut(),
                0,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        bytes.truncate(length);
        while bytes.last() == Some(&0) {
            bytes.pop();
        }
        String::from_utf8(bytes).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("hw.model was not UTF-8: {error}"),
            )
        })
    }
}

#[cfg(target_os = "linux")]
mod host_metrics {
    use std::io;

    use crate::Pid;
    use crate::system::{MemoryMetric, MemorySample};

    pub(in crate::system) fn process_memory(pid: Pid) -> io::Result<MemorySample> {
        let statm = std::fs::read_to_string(format!("/proc/{pid}/statm"))?;
        let resident_pages = statm
            .split_whitespace()
            .nth(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "statm has no RSS field"))?
            .parse::<u64>()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        // SAFETY: sysconf has no pointer arguments and _SC_PAGESIZE has no
        // side effects. A non-positive answer is handled as an error.
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let page_size = u64::try_from(page_size)
            .map_err(|_| io::Error::other("sysconf(_SC_PAGESIZE) failed"))?;
        let bytes = resident_pages
            .checked_mul(page_size)
            .ok_or_else(|| io::Error::other("RSS byte count overflowed"))?;
        Ok(MemorySample {
            bytes,
            metric: MemoryMetric::Rss,
        })
    }

    pub(in crate::system) fn machine_model() -> io::Result<String> {
        Ok(
            std::fs::read_to_string("/sys/devices/virtual/dmi/id/product_name")?
                .trim()
                .to_owned(),
        )
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod host_metrics {
    use std::io;

    use crate::Pid;
    use crate::system::MemorySample;

    pub(in crate::system) fn process_memory(_pid: Pid) -> io::Result<MemorySample> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "process memory sampling is not supported on this platform",
        ))
    }

    pub(in crate::system) fn machine_model() -> io::Result<String> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "machine model is not supported on this platform",
        ))
    }
}

#[cfg(target_os = "macos")]
pub(super) use host_metrics::written_memory;
pub(super) use host_metrics::{machine_model, process_memory};

#[cfg(not(target_os = "macos"))]
pub(super) fn written_memory(_: crate::Pid) -> std::io::Result<u64> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(super) fn thread_time() -> std::io::Result<std::time::Duration> {
    time_of(libc::CLOCK_THREAD_CPUTIME_ID)
}

pub(super) fn process_time() -> std::io::Result<std::time::Duration> {
    time_of(libc::CLOCK_PROCESS_CPUTIME_ID)
}

fn time_of(clock: libc::clockid_t) -> std::io::Result<std::time::Duration> {
    let mut ran = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ran` is a timespec for the call to fill in.
    if unsafe { libc::clock_gettime(clock, &mut ran) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(std::time::Duration::new(
        ran.tv_sec as u64,
        ran.tv_nsec as u32,
    ))
}

#[cfg(target_os = "macos")]
pub(super) fn total_memory_bytes() -> std::io::Result<u64> {
    let mut mem: u64 = 0;
    let mut len = size_of::<u64>();
    // SAFETY: `mem` and `len` describe a writable `u64` that outlives the call.
    let rc = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut mem).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(mem)
}

#[cfg(target_os = "linux")]
pub(super) fn total_memory_bytes() -> std::io::Result<u64> {
    let content = std::fs::read_to_string("/proc/meminfo")?;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb: u64 = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| std::io::Error::other("malformed MemTotal in /proc/meminfo"))?;
            return Ok(kb.saturating_mul(1024));
        }
    }
    Err(std::io::Error::other("MemTotal not found in /proc/meminfo"))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn total_memory_bytes() -> std::io::Result<u64> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "total memory is not supported on this platform",
    ))
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn told_number(name: &std::ffi::CStr) -> std::io::Result<libc::c_int> {
    let mut val: libc::c_int = 0;
    let mut len = size_of::<libc::c_int>();
    // SAFETY: `val` and `len` describe a writable `c_int` that outlives the call.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut val).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    match rc {
        0 => Ok(val),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(target_os = "macos")]
pub(super) fn memory_level() -> std::io::Result<super::MemoryLevel> {
    let free = told_number(c"kern.memorystatus_level")?;
    let pressure = told_number(c"kern.memorystatus_vm_pressure_level")?;
    Ok(super::MemoryLevel {
        free_percent: free.clamp(0, 100) as u32,
        is_warning: pressure >= 2,
        is_critical: pressure >= 4,
    })
}

#[cfg(not(target_os = "macos"))]
pub(super) fn memory_level() -> std::io::Result<super::MemoryLevel> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "only macOS says how short of memory it is",
    ))
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn max_files_per_proc() -> Option<u64> {
    let val = told_number(c"kern.maxfilesperproc").ok()?;
    (val > 0).then_some(val as u64)
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
fn max_files_per_proc() -> Option<u64> {
    None
}

pub(super) fn raise_open_files(wanted: u64) -> std::io::Result<Option<u64>> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is a valid rlimit struct for the kernel to fill and read.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // `libc::rlim_t` is `u64` on every Unix amux builds for.
        let mut target: libc::rlim_t = wanted.min(limit.rlim_max);
        if let Some(ceiling) = max_files_per_proc() {
            target = target.min(ceiling);
        }
        if limit.rlim_cur < target {
            limit.rlim_cur = target;
            if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
    }
    Ok(Some(limit.rlim_cur))
}
