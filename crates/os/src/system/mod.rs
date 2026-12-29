//! What the operating system is: its version, as a person would name it,
//! and the name it gives this computer.

use std::io;
use std::time::Duration;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(test)]
mod tests;

/// Which residency measure [`process_memory`] read on this platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryMetric {
    /// Darwin's ledger-backed physical footprint from `TASK_VM_INFO`.
    PhysicalFootprint,
    /// Linux's resident set size from `/proc/<pid>/statm`.
    Rss,
    /// Windows' private bytes (`PrivateUsage` from `GetProcessMemoryInfo`).
    PrivateBytes,
}

impl MemoryMetric {
    /// The exact name performance reports use.
    pub const fn name(self) -> &'static str {
        match self {
            Self::PhysicalFootprint => "physical footprint",
            Self::Rss => "RSS",
            Self::PrivateBytes => "private bytes",
        }
    }
}

/// One residency reading from [`process_memory`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemorySample {
    pub bytes: u64,
    pub metric: MemoryMetric,
}

impl MemorySample {
    pub const fn name(self) -> &'static str {
        self.metric.name()
    }
}

/// The process `pid`'s memory: macOS's physical footprint, Linux's resident set,
/// Windows' private bytes. Returns `Unsupported` on mobile platforms.
pub fn process_memory(pid: crate::Pid) -> io::Result<MemorySample> {
    imp::process_memory(pid)
}

/// What the process `pid` wrote, in bytes, wherever that is by now. A Mac counts
/// a page twice in [`process_memory`] that a virtual machine and the process
/// that holds it both use; here it is one. Every page is looked at, which takes
/// up to a tenth of a second where there are gigabytes of them. Returns
/// `Unsupported` anywhere but on a Mac.
#[cfg(unix)]
pub fn written_memory(pid: crate::Pid) -> io::Result<u64> {
    imp::written_memory(pid)
}

/// How long the calling thread has run on a processor, which on a busy
/// machine is less than the time that passed. Returns `Unsupported` on
/// Windows, which counts it only by the scheduler's 16 ms tick.
pub fn thread_time() -> io::Result<Duration> {
    imp::thread_time()
}

/// How long all of this process's threads have run on processors. Returns
/// `Unsupported` on Windows, as [`thread_time`] does.
pub fn process_time() -> io::Result<Duration> {
    imp::process_time()
}

/// The machine's hardware model (`hw.model` on macOS, DMI product name on
/// Linux). Returns `Unsupported` where no hardware model is read.
pub fn machine_model() -> io::Result<String> {
    imp::machine_model()
}

/// What macOS says of the memory of a Mac.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryLevel {
    /// What it could give to programs, of all there is.
    pub free_percent: u32,
    /// It asks programs for some back.
    pub is_warning: bool,
    /// It is about to end some.
    pub is_critical: bool,
}

/// Returns `Unsupported` anywhere but on a Mac.
#[cfg(unix)]
pub fn memory_level() -> io::Result<MemoryLevel> {
    imp::memory_level()
}

/// The machine's total physical memory in bytes. Returns `Unsupported` on
/// platforms that do not expose it.
pub fn total_memory_bytes() -> io::Result<u64> {
    imp::total_memory_bytes()
}

/// Raises the calling process's soft open-file-descriptor limit (`RLIMIT_NOFILE`
/// on Unix) up to `wanted`, clamped to the hard limit and kernel per-process
/// ceiling. Returns the resulting soft limit on Unix, or `Ok(None)` on Windows.
pub fn raise_open_files(wanted: u64) -> io::Result<Option<u64>> {
    imp::raise_open_files(wanted)
}

/// The operating system's version: the product version on macOS and iOS
/// (`15.1`), the Android release (`14`), the kernel release on Linux and
/// every other Unix, and on Windows `major.minor.build.revision`
/// (`10.0.26100.2605`; Windows 11 is 10.0 from build 22000). `None` when
/// the system won't say.
pub fn version() -> Option<String> {
    imp::version().filter(|version| !version.is_empty())
}

/// Whether this is a program for x64 that Windows runs on an Arm processor,
/// which has programs of its own.
pub fn runs_x64_on_arm() -> bool {
    #[cfg(all(windows, target_arch = "x86_64"))]
    return imp::on_arm();
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    false
}

/// The name this computer goes by for a person: on macOS its Computer Name
/// (System Settings, General, Sharing), which a Mac keeps apart from its
/// network host name, and otherwise, or when macOS won't say, the host
/// name without the `.local` suffix mDNS gives it. Windows' host name is
/// its device name, `GetComputerNameExW`'s DNS host name in the case it
/// was given. macOS runs `scutil` for its Computer Name. `None` when the
/// system won't say, or says it in bytes that are no text.
pub fn computer_name() -> Option<String> {
    imp::computer_name()
        .or_else(|| imp::host_name().map(|host_name| without_mdns_suffix(&host_name).to_owned()))
        .filter(|name| !name.is_empty())
}

/// A host name without the `.local` suffix mDNS gives it.
fn without_mdns_suffix(host_name: &str) -> &str {
    host_name.strip_suffix(".local").unwrap_or(host_name)
}
