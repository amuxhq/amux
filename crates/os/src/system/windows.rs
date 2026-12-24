//! `os::system` on Windows: the version Windows records for itself.
//!
//! `GetVersionEx` answers what the program's manifest says it supports,
//! so the registry is read instead: `CurrentMajorVersionNumber`,
//! `CurrentMinorVersionNumber`, `CurrentBuildNumber` and `UBR` (the
//! update's revision) under `HKLM\SOFTWARE\Microsoft\Windows
//! NT\CurrentVersion`, which every Windows 10 and 11 keeps.
//!
//! The host name is `GetComputerNameExW`'s DNS host name, the device name
//! Settings shows, in the case it was given (the NetBIOS name is upper
//! case and at most 15 characters).

use std::{io, ptr};

use windows_sys::Win32::Foundation::{CloseHandle, FALSE, HANDLE};
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_sys::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

use crate::Pid;
use crate::system::{MemoryMetric, MemorySample};

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

pub(super) fn version() -> Option<String> {
    let major = dword("CurrentMajorVersionNumber")?;
    let minor = dword("CurrentMinorVersionNumber")?;
    let build = string("CurrentBuildNumber")?;
    Some(match dword("UBR") {
        Some(revision) => format!("{major}.{minor}.{build}.{revision}"),
        None => format!("{major}.{minor}.{build}"),
    })
}

/// `GetNativeSystemInfo` tells a program for x64 that it is on x64; only this
/// names the processor there is.
#[cfg(target_arch = "x86_64")]
pub(super) fn on_arm() -> bool {
    use windows_sys::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_ARM64;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
    let (mut program, mut machine) = (0, 0);
    // SAFETY: this process's own handle, and two numbers it writes.
    let known = unsafe { IsWow64Process2(GetCurrentProcess(), &mut program, &mut machine) };
    known != 0 && machine == IMAGE_FILE_MACHINE_ARM64
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn dword(name: &str) -> Option<u32> {
    let (key, name) = (wide(CURRENT_VERSION), wide(name));
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: both names are NUL-terminated; `value` holds the `size`
    // bytes a DWORD is.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(value)
}

fn string(name: &str) -> Option<String> {
    let (key, name) = (wide(CURRENT_VERSION), wide(name));
    let mut buffer = [0u16; 64];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: both names are NUL-terminated; `buffer` holds `size` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let length = (size as usize / 2).min(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..length]);
    Some(text.trim_end_matches('\0').to_owned())
}

/// Windows keeps no name apart from its host name.
pub(super) fn computer_name() -> Option<String> {
    None
}

pub(super) fn host_name() -> Option<String> {
    let mut size = 0u32;
    // SAFETY: a null buffer with a size of 0 asks for the size needed,
    // which the call writes to `size`.
    unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, ptr::null_mut(), &mut size) };
    let mut buffer = vec![0u16; size as usize];
    // SAFETY: `buffer` holds the `size` characters, NUL included, the call
    // asked for; it writes the length without the NUL back to `size`.
    let named = unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            buffer.as_mut_ptr(),
            &mut size,
        )
    };
    if named == 0 {
        return None;
    }
    buffer.truncate(size as usize);
    String::from_utf16(&buffer).ok()
}

/// `PROCESS_MEMORY_COUNTERS_EX`, which the windows-sys features the
/// workspace builds don't carry (`Win32_System_ProcessStatus`).
#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCountersEx {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
}

// kernel32's export of psapi's GetProcessMemoryInfo, present since
// Windows 7. raw-dylib needs no import library.
#[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn K32GetProcessMemoryInfo(
        process: HANDLE,
        counters: *mut ProcessMemoryCountersEx,
        size: u32,
    ) -> i32;
}

pub(super) fn process_memory(pid: Pid) -> io::Result<MemorySample> {
    // SAFETY: plain call; a null handle is checked below.
    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            FALSE,
            pid,
        )
    };
    if process.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut counters = ProcessMemoryCountersEx {
        cb: size_of::<ProcessMemoryCountersEx>() as u32,
        ..ProcessMemoryCountersEx::default()
    };
    // SAFETY: `counters` is writable storage of the size passed, and
    // `process` is the handle opened above.
    let read = unsafe { K32GetProcessMemoryInfo(process, &mut counters, counters.cb) };
    let error = io::Error::last_os_error();
    // SAFETY: closing the handle opened above, once.
    unsafe { CloseHandle(process) };
    if read == 0 {
        return Err(error);
    }
    Ok(MemorySample {
        bytes: counters.private_usage as u64,
        metric: MemoryMetric::PrivateBytes,
    })
}

pub(super) fn thread_time() -> io::Result<std::time::Duration> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "a Windows thread's time is too coarse to read",
    ))
}

pub(super) fn process_time() -> io::Result<std::time::Duration> {
    thread_time()
}

pub(super) fn machine_model() -> io::Result<String> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "no Windows machine model is read",
    ))
}

pub(super) fn total_memory_bytes() -> io::Result<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `status` is initialized with its exact byte length and outlives the call.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(status.ullTotalPhys)
}

pub(super) fn raise_open_files(_wanted: u64) -> io::Result<Option<u64>> {
    Ok(None)
}
