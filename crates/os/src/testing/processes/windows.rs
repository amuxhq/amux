use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

use windows_sys::Wdk::System::Threading::{
    NtQueryInformationProcess, ProcessCommandLineInformation,
};
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, UNICODE_STRING};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
};

pub(super) fn running_mentioning(text: &str) -> bool {
    !mentioning(text, PROCESS_QUERY_LIMITED_INFORMATION).is_empty()
}

pub(super) fn kill_mentioning(text: &str) {
    for process in mentioning(text, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE) {
        // SAFETY: the handle is open, with the right to terminate.
        unsafe { TerminateProcess(process.as_raw_handle(), 1) };
    }
}

/// Every process but this one whose command line contains `text`, opened
/// with `access`. One this user can't open (another user's, a protected
/// one) is not among them: a test starts nothing of that kind.
fn mentioning(text: &str, access: u32) -> Vec<OwnedHandle> {
    let this = std::process::id();
    // SAFETY: no pointers; the result is checked before it is used.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    assert!(
        snapshot != INVALID_HANDLE_VALUE,
        "the process table can't be read: {}",
        io::Error::last_os_error()
    );
    // SAFETY: a valid handle this function alone owns.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = Vec::new();
    // SAFETY: `entry` is a PROCESSENTRY32W whose dwSize says so.
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        if entry.th32ProcessID != this {
            // SAFETY: no pointers; a null handle is checked for.
            let handle = unsafe { OpenProcess(access, 0, entry.th32ProcessID) };
            if !handle.is_null() {
                // SAFETY: a valid handle this function alone owns.
                let process = unsafe { OwnedHandle::from_raw_handle(handle) };
                if command_line(&process).is_some_and(|line| line.contains(text)) {
                    found.push(process);
                }
            }
        }
        // SAFETY: as for the first.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    found
}

/// The command line `process` was started with, or None when it can't be
/// read (the process has exited, or is one this user may not query).
fn command_line(process: &OwnedHandle) -> Option<String> {
    let mut length = 0u32;
    // SAFETY: a null buffer of no length, which asks only for the length.
    unsafe {
        NtQueryInformationProcess(
            process.as_raw_handle(),
            ProcessCommandLineInformation,
            std::ptr::null_mut(),
            0,
            &mut length,
        )
    };
    if length == 0 {
        return None;
    }
    // A UNICODE_STRING followed by the text it points at; u64s align it.
    let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
    // SAFETY: the buffer holds at least the length passed.
    let status = unsafe {
        NtQueryInformationProcess(
            process.as_raw_handle(),
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast(),
            (buffer.len() * 8) as u32,
            &mut length,
        )
    };
    if status < 0 {
        return None;
    }
    // SAFETY: on success the buffer starts with a UNICODE_STRING.
    let line = unsafe { &*buffer.as_ptr().cast::<UNICODE_STRING>() };
    if line.Buffer.is_null() {
        return Some(String::new());
    }
    // SAFETY: Buffer points at Length bytes inside `buffer`, which lives on.
    let units = unsafe { std::slice::from_raw_parts(line.Buffer, usize::from(line.Length) / 2) };
    Some(String::from_utf16_lossy(units))
}
