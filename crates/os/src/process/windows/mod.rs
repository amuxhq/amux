//! Windows: creation flags, handle hygiene, the agent's Job Object and
//! process handles.

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{
    AsRawHandle as _, FromRawHandle as _, IntoRawHandle as _, OwnedHandle, RawHandle,
};
use std::os::windows::process::CommandExt as _;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED,
    ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, FILETIME, GetHandleInformation, HANDLE,
    HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
    SetStdHandle,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
#[cfg(feature = "async")]
use windows_sys::Win32::System::JobObjects::TerminateJobObject;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject,
};
#[cfg(feature = "async")]
use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP,
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, GetPriorityClass,
    GetProcessId, GetProcessTimes, IDLE_PRIORITY_CLASS, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SUSPEND_RESUME,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, ProcessPowerThrottling, QueryFullProcessImageNameW,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, SetProcessInformation, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{Descendant, Detach, Given, Replaced, Spawnable, Spawned, Stream};
use crate::Pid;

#[cfg(test)]
pub(super) mod tests;
#[cfg(feature = "async")]
mod wait;

/// Every background process's flags (see [`Detach`]).
const BACKGROUND: u32 = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB;

pub(super) fn detach(cmd: &mut std::process::Command, _how: Detach) {
    cmd.creation_flags(BACKGROUND);
}

/// Windows has no process groups to kill: a job holds what a process
/// starts.
pub(super) fn own_group(_cmd: &mut std::process::Command) {}

/// Below normal, which Windows hands on to every process started from one
/// that has it. The only creation flag of a command std starts: it replaces
/// any set before.
pub(super) fn give_way(cmd: &mut std::process::Command) {
    cmd.creation_flags(BELOW_NORMAL_PRIORITY_CLASS);
}

pub(super) fn gives_way() -> bool {
    // SAFETY: this process's own handle, which needs no closing.
    let class = unsafe { GetPriorityClass(GetCurrentProcess()) };
    matches!(class, BELOW_NORMAL_PRIORITY_CLASS | IDLE_PRIORITY_CLASS)
}

pub(super) fn answer_promptly() {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        // This process decides its execution speed, and decides against
        // throttling it.
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: this process, and a live structure of the size named. Windows
    // before 10 1709 refuses it and throttles nothing.
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            std::ptr::from_ref(&state).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
}

/// Windows has no sessions to lead: a process stays in its starter's job
/// unless [`super::spawn_background`] breaks it away.
pub(super) fn own_session(_cmd: &mut std::process::Command) {}

/// A process this one started, by its own handle.
#[derive(Debug)]
pub struct Process {
    handle: OwnedHandle,
    pid: Pid,
}

pub(super) type Background = Process;
#[cfg(feature = "async")]
pub(super) type AsyncBackground = Process;

pub(super) fn spawn_background<C: Spawnable>(
    cmd: &mut C,
    given: Given<'_>,
) -> io::Result<Spawned<C::Child>> {
    let (process, breakaway_refused) = start_breaking_away(cmd.std_command(), &given)?;
    Ok(Spawned {
        child: C::adopt(process),
        breakaway_refused,
    })
}

pub(super) fn exec_or_spawn(cmd: std::process::Command, files: &[&File]) -> io::Result<Replaced> {
    let given = Given {
        stdin: Stream::Inherit,
        stdout: Stream::Inherit,
        stderr: Stream::Inherit,
        files,
    };
    let (process, breakaway_refused) = start_breaking_away(&cmd, &given)?;
    Ok(Replaced {
        child: super::Background { inner: process },
        breakaway_refused,
    })
}

pub(super) fn run_in_place(mut cmd: std::process::Command) -> io::Error {
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => return error,
    };
    // Its environment is its own from here on.
    drop(cmd);
    // SAFETY: no handler, which has this process ignore ⌃C. A child started
    // before then does not inherit that.
    unsafe { SetConsoleCtrlHandler(None, 1) };
    match child.wait() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => error,
    }
}

/// Starts `cmd` out of this process's job, or inside it when the job
/// forbids leaving (`ERROR_ACCESS_DENIED`): the process, and whether it was
/// refused.
fn start_breaking_away(
    cmd: &std::process::Command,
    given: &Given<'_>,
) -> io::Result<(Process, bool)> {
    match start(cmd, given, BACKGROUND) {
        Ok(process) => Ok((process, false)),
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            start(cmd, given, BACKGROUND & !CREATE_BREAKAWAY_FROM_JOB)
                .map(|process| (process, true))
        }
        Err(error) => Err(error),
    }
}

/// UTF-16, ending in a NUL.
fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Appends `arg` to a command line as the C runtime's parser reads it back
/// (std's own quoting): in quotes when it is empty or holds a space or tab,
/// with backslashes doubled before a quote and escaped quotes.
fn append_arg(line: &mut Vec<u16>, arg: &std::ffi::OsStr, quote: bool) {
    const BACKSLASH: u16 = b'\\' as u16;
    const QUOTE: u16 = b'"' as u16;
    let arg: Vec<u16> = arg.encode_wide().collect();
    let quote =
        quote || arg.is_empty() || arg.iter().any(|&c| c == b' ' as u16 || c == b'\t' as u16);
    if quote {
        line.push(QUOTE);
    }
    let mut backslashes = 0;
    for &c in &arg {
        if c == BACKSLASH {
            backslashes += 1;
        } else {
            if c == QUOTE {
                line.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
            }
            backslashes = 0;
        }
        line.push(c);
    }
    if quote {
        line.extend(std::iter::repeat_n(BACKSLASH, backslashes));
        line.push(QUOTE);
    }
}

/// The command line `cmd` runs as: its program, in quotes, then its
/// arguments.
fn command_line(cmd: &std::process::Command) -> io::Result<Vec<u16>> {
    let program = cmd.get_program();
    if program.encode_wide().any(|c| c == b'"' as u16) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a program name can't hold a quote",
        ));
    }
    let mut line = Vec::new();
    append_arg(&mut line, program, true);
    for arg in cmd.get_args() {
        line.push(b' ' as u16);
        append_arg(&mut line, arg, false);
    }
    line.push(0);
    Ok(line)
}

/// The program to start: a path with a folder in it made absolute against
/// this process's working directory (with `.exe` when it names none and
/// nothing is there without it), or None for a bare name, which the OS
/// looks for as a command line's first word.
fn application(cmd: &std::process::Command) -> io::Result<Option<Vec<u16>>> {
    let program = Path::new(cmd.get_program());
    if program.components().count() < 2 && !program.is_absolute() {
        return Ok(None);
    }
    let mut path = std::path::absolute(program)?;
    if path.extension().is_none() && !path.exists() {
        path.set_extension("exe");
    }
    Ok(Some(wide(path.as_os_str())))
}

/// The environment block for `cmd`: None when it changes nothing (the
/// child takes this process's), else this process's with its changes,
/// names compared without case as Windows does, sorted.
fn environment(cmd: &std::process::Command) -> Option<Vec<u16>> {
    let mut changes = cmd.get_envs().peekable();
    changes.peek()?;
    let key = |name: &std::ffi::OsStr| -> Vec<u16> {
        name.encode_wide()
            .map(|c| {
                if c < 128 {
                    (c as u8).to_ascii_uppercase() as u16
                } else {
                    c
                }
            })
            .collect()
    };
    let mut vars: std::collections::BTreeMap<Vec<u16>, (std::ffi::OsString, std::ffi::OsString)> =
        std::env::vars_os()
            .map(|(name, value)| (key(&name), (name, value)))
            .collect();
    for (name, value) in changes {
        match value {
            Some(value) => vars.insert(key(name), (name.to_owned(), value.to_owned())),
            None => vars.remove(&key(name)),
        };
    }
    let mut block = Vec::new();
    for (name, value) in vars.values() {
        block.extend(name.encode_wide());
        block.push(b'=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    // An empty block still needs its two NULs.
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Some(block)
}

/// An inheritable duplicate of `handle`, closed when dropped.
fn inheritable(handle: HANDLE) -> io::Result<OwnedHandle> {
    let mut copy: HANDLE = std::ptr::null_mut();
    // SAFETY: duplicating a handle this process holds into itself.
    let done = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            handle,
            GetCurrentProcess(),
            &mut copy,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a fresh duplicate this process owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(copy as RawHandle) })
}

/// What a child is given as one standard stream: an inheritable duplicate,
/// or None for a standard handle this process doesn't have.
fn stream(stream: &Stream, which: u32, null: &mut Option<File>) -> io::Result<Option<OwnedHandle>> {
    let handle = match stream {
        Stream::Null => {
            if null.is_none() {
                *null = Some(File::options().read(true).write(true).open("NUL")?);
            }
            null.as_ref()
                .map_or(std::ptr::null_mut(), |file| file.as_raw_handle() as HANDLE)
        }
        // SAFETY: reading our own standard handle.
        Stream::Inherit => unsafe { GetStdHandle(which) },
        Stream::File(file) => file.as_raw_handle() as HANDLE,
    };
    if handle.is_null() || handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        return Ok(None);
    }
    inheritable(handle).map(Some)
}

/// Starts `cmd` with `flags`, inheriting `given` and nothing else: every
/// handle it inherits is named in `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`.
fn start(cmd: &std::process::Command, given: &Given<'_>, flags: u32) -> io::Result<Process> {
    let mut line = command_line(cmd)?;
    let application = application(cmd)?;
    let environment = environment(cmd);
    let cwd = cmd.get_current_dir().map(|dir| wide(dir.as_os_str()));
    let mut null = None;
    let streams = [
        stream(&given.stdin, STD_INPUT_HANDLE, &mut null)?,
        stream(&given.stdout, STD_OUTPUT_HANDLE, &mut null)?,
        stream(&given.stderr, STD_ERROR_HANDLE, &mut null)?,
    ];
    let raw = |handle: &Option<OwnedHandle>| {
        handle.as_ref().map_or(std::ptr::null_mut(), |handle| {
            handle.as_raw_handle() as HANDLE
        })
    };
    // The files are marked inheritable for this start only; a list may
    // name only inheritable handles.
    let mut marked = Vec::new();
    let marking = given.files.iter().try_for_each(|file| {
        let mut flags = 0;
        // SAFETY: a query of a handle this process owns.
        if unsafe { GetHandleInformation(file.as_raw_handle() as HANDLE, &mut flags) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if flags & HANDLE_FLAG_INHERIT == 0 {
            set_inheritable(file, true)?;
            marked.push(*file);
        }
        Ok(())
    });
    let started = marking.and_then(|()| {
        let mut list: Vec<HANDLE> = streams.iter().map(raw).filter(|h| !h.is_null()).collect();
        for file in given.files {
            let handle = file.as_raw_handle() as HANDLE;
            if !list.contains(&handle) {
                list.push(handle);
            }
        }
        let mut attributes = Attributes::handle_list(&list)?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = raw(&streams[0]);
        startup.StartupInfo.hStdOutput = raw(&streams[1]);
        startup.StartupInfo.hStdError = raw(&streams[2]);
        startup.lpAttributeList = attributes.list();
        let mut info = PROCESS_INFORMATION::default();
        let pointer =
            |text: &Option<Vec<u16>>| text.as_ref().map_or(std::ptr::null(), |text| text.as_ptr());
        // SAFETY: every pointer is to a buffer that outlives the call: the
        // NUL-terminated names and line, the environment block, the
        // startup information and the attribute list over `list`.
        let created = unsafe {
            CreateProcessW(
                pointer(&application),
                line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
                flags | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                environment
                    .as_ref()
                    .map_or(std::ptr::null(), |block| block.as_ptr().cast()),
                pointer(&cwd),
                &raw const startup.StartupInfo,
                &mut info,
            )
        };
        if created == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both handles are this process's own, fresh from the call.
        let (process, _thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(info.hProcess as RawHandle),
                OwnedHandle::from_raw_handle(info.hThread as RawHandle),
            )
        };
        Ok(Process {
            handle: process,
            pid: info.dwProcessId,
        })
    });
    for file in marked {
        let _ = set_inheritable(file, false);
    }
    started
}

/// A thread attribute list naming the handles a child inherits.
struct Attributes {
    /// The list's memory, in words so it is aligned for it.
    buffer: Vec<usize>,
}

impl Attributes {
    /// `handles` must outlive the list's use, and hold no handle twice.
    fn handle_list(handles: &[HANDLE]) -> io::Result<Attributes> {
        let mut size = 0;
        // SAFETY: a size query; it fails with the size needed.
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        let mut attributes = Attributes {
            buffer: vec![0; size.div_ceil(size_of::<usize>())],
        };
        // SAFETY: the buffer is the size the query asked for.
        if unsafe { InitializeProcThreadAttributeList(attributes.list(), 1, 0, &mut size) } == 0 {
            // Nothing to delete: it never initialized.
            attributes.buffer = Vec::new();
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the list was just initialized for one attribute, and the
        // handles outlive it, as the caller promises.
        let updated = unsafe {
            UpdateProcThreadAttribute(
                attributes.list(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                size_of_val(handles),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if updated == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(attributes)
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        if !self.buffer.is_empty() {
            // SAFETY: a list initialized in handle_list.
            unsafe { DeleteProcThreadAttributeList(self.list()) };
        }
    }
}

fn exit_status(handle: HANDLE) -> io::Result<std::process::ExitStatus> {
    use std::os::windows::process::ExitStatusExt as _;
    let mut code = 0u32;
    // SAFETY: a query of a process handle we own.
    if unsafe { GetExitCodeProcess(handle, &mut code) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(std::process::ExitStatus::from_raw(code))
}

impl Process {
    fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle() as HANDLE
    }
}

pub(super) fn background_id(child: &Process) -> Pid {
    child.pid
}

pub(super) fn background_pin(child: &Process) -> io::Result<ProcessRef> {
    ProcessRef::of_handle(child.raw())
}

pub(super) fn background_try_wait(
    child: &mut Process,
) -> io::Result<Option<std::process::ExitStatus>> {
    // SAFETY: a zero-timeout wait on a process handle we own.
    match unsafe { WaitForSingleObject(child.raw(), 0) } {
        WAIT_OBJECT_0 => exit_status(child.raw()).map(Some),
        WAIT_TIMEOUT => Ok(None),
        _ => Err(io::Error::last_os_error()),
    }
}

pub(super) fn background_wait(child: &mut Process) -> io::Result<std::process::ExitStatus> {
    // SAFETY: waiting on a process handle we own.
    if unsafe { WaitForSingleObject(child.raw(), INFINITE) } != WAIT_OBJECT_0 {
        return Err(io::Error::last_os_error());
    }
    exit_status(child.raw())
}

pub(super) fn background_kill(child: &mut Process) -> io::Result<()> {
    ProcessRef::of_handle(child.raw())?.kill()
}

#[cfg(feature = "async")]
pub(super) fn async_background_id(child: &Process) -> Pid {
    child.pid
}

#[cfg(feature = "async")]
pub(super) fn async_background_pin(child: &Process) -> io::Result<ProcessRef> {
    ProcessRef::of_handle(child.raw())
}

#[cfg(feature = "async")]
pub(super) async fn async_background_wait(
    child: &mut Process,
) -> io::Result<std::process::ExitStatus> {
    // SAFETY: a zero-timeout wait on a process handle we own.
    if unsafe { WaitForSingleObject(child.raw(), 0) } != WAIT_OBJECT_0 {
        wait::signalled(child.raw())?.await;
    }
    exit_status(child.raw())
}

pub(super) fn console_window() -> bool {
    // SAFETY: a plain query of this process's console.
    !unsafe { windows_sys::Win32::System::Console::GetConsoleWindow() }.is_null()
}

pub(super) fn harden_start() {
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: reading our own standard handle and clearing a flag on
        // it. A missing handle (null) or a console pseudo-handle fails
        // harmlessly.
        unsafe {
            let handle = GetStdHandle(which);
            if !handle.is_null() && handle != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
    // SAFETY: sets this process's error mode only.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
}

// The C runtime's descriptors, which Rust links on every Windows target.
unsafe extern "C" {
    fn _open_osfhandle(handle: isize, flags: i32) -> i32;
    fn _dup2(from: i32, to: i32) -> i32;
    fn _close(fd: i32) -> i32;
    fn _get_osfhandle(fd: i32) -> isize;
}

/// `_O_APPEND`, `_O_BINARY`.
const CRT_FLAGS: i32 = 0x0008 | 0x8000;

/// The standard error handle the last redirect installed, which it owns
/// and the next one closes.
static INSTALLED: std::sync::Mutex<Option<usize>> = std::sync::Mutex::new(None);

pub(super) fn redirect_stderr(file: &File) -> io::Result<()> {
    let mut installed = INSTALLED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // No Rust write to stderr runs while the handle under it changes: std
    // reads the standard handle afresh under this lock on every write.
    let _writers = std::io::stderr().lock();
    // The C runtime's descriptor 2 first: its _dup2 onto a standard
    // descriptor may set the standard handle too, which ours then replaces.
    let crt = duplicate(file.as_raw_handle() as HANDLE)?;
    // SAFETY: _open_osfhandle takes ownership of the fresh duplicate; the
    // descriptor it returns is closed once copied onto 2, unless it is 2
    // itself (2 was vacant), which keeps it.
    unsafe {
        let fd = _open_osfhandle(crt as isize, CRT_FLAGS);
        if fd == -1 {
            CloseHandle(crt);
            return Err(io::Error::other("the C runtime refused the handle"));
        }
        if fd != 2 {
            let copied = _dup2(fd, 2);
            _close(fd);
            if copied == -1 {
                return Err(io::Error::other(
                    "the C runtime couldn't copy onto descriptor 2",
                ));
            }
        }
        // _dup2 duplicates inheritably; nothing should inherit it.
        let two = _get_osfhandle(2);
        if two != -1 {
            SetHandleInformation(two as HANDLE, HANDLE_FLAG_INHERIT, 0);
        }
    }
    let ours = duplicate(file.as_raw_handle() as HANDLE)?;
    // SAFETY: the standard handle takes the fresh duplicate, which this
    // process then holds until the next redirect.
    if unsafe { SetStdHandle(STD_ERROR_HANDLE, ours) } == 0 {
        let error = io::Error::last_os_error();
        // SAFETY: the duplicate is ours and nothing took it.
        unsafe { CloseHandle(ours) };
        return Err(error);
    }
    if let Some(previous) = installed.replace(ours as usize) {
        // SAFETY: the duplicate the last redirect made, which nothing but
        // the standard handle held, and that has just been replaced.
        unsafe { CloseHandle(previous as HANDLE) };
    }
    Ok(())
}

/// A non-inheritable duplicate of `handle` in this process.
fn duplicate(handle: HANDLE) -> io::Result<HANDLE> {
    let mut copy: HANDLE = std::ptr::null_mut();
    // SAFETY: duplicating a handle this process holds into itself.
    let done = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            handle,
            GetCurrentProcess(),
            &mut copy,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(copy)
}

pub(super) fn set_inheritable(file: &File, on: bool) -> io::Result<()> {
    let flags = if on { HANDLE_FLAG_INHERIT } else { 0 };
    // SAFETY: a flag on a handle this process owns.
    if unsafe { SetHandleInformation(file.as_raw_handle() as HANDLE, HANDLE_FLAG_INHERIT, flags) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn file_of_pipe(end: impl Into<OwnedHandle>) -> File {
    File::from(end.into())
}

pub(super) fn raw_for_child(file: &File) -> u64 {
    file.as_raw_handle() as u64
}

/// # Safety
///
/// As [`crate::process::file_from_inherited`].
pub(super) unsafe fn file_from_inherited(raw: u64) -> io::Result<File> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{raw:#x} names no inherited handle"),
        )
    };
    let handle = usize::try_from(raw).map_err(|_| invalid())? as HANDLE;
    if handle.is_null() || handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        return Err(invalid());
    }
    // One of our standard handles has an owner already: the process.
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: reading our own standard handle.
        if unsafe { GetStdHandle(which) } == handle {
            return Err(invalid());
        }
    }
    // An open handle answers GetHandleInformation; a closed one fails.
    let mut flags = 0;
    // SAFETY: a query on a handle value, which touches nothing if it isn't
    // open.
    if unsafe { GetHandleInformation(handle, &mut flags) } == 0 {
        return Err(invalid());
    }
    // SAFETY: open, checked above; the caller vouches that the process
    // that started this one handed it over and nothing else here owns it.
    let file = unsafe { File::from_raw_handle(handle as RawHandle) };
    set_inheritable(&file, false)?;
    Ok(file)
}

#[cfg(feature = "async")]
pub(super) fn async_reader(read: File) -> io::Result<tokio::fs::File> {
    Ok(tokio::fs::File::from_std(read))
}

#[cfg(feature = "async")]
pub(super) fn async_pipe(
    read: File,
    write: File,
) -> io::Result<(tokio::fs::File, tokio::fs::File)> {
    Ok((
        tokio::fs::File::from_std(read),
        tokio::fs::File::from_std(write),
    ))
}

pub(super) fn unblock_signals() {
    // SAFETY: no handler is passed; this only clears the process's flag to
    // ignore CTRL_C_EVENT.
    unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0) };
}

pub(super) fn exit_signal(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

pub(super) fn reap_inherited() -> io::Result<usize> {
    Ok(0)
}

pub(super) fn descendants(_root: Pid) -> Vec<Descendant> {
    Vec::new()
}

pub(super) fn kill_descendants(_census: &[Descendant]) {}

/// A raw handle this process holds for its life.
#[derive(Debug, Clone, Copy)]
struct Held(HANDLE);
// SAFETY: a kernel handle is usable from any thread.
unsafe impl Send for Held {}
// SAFETY: as above; the job is only queried and assigned to.
unsafe impl Sync for Held {}

#[derive(Debug)]
pub(super) struct Family {
    /// Never closed: closing it would end every member and this process
    /// too, which is what this process's death does.
    job: Held,
}

/// A new job that ends every process in it once its last handle closes,
/// and lets none break away: Git Bash (MSYS2, Cygwin's runtime) starts
/// every command broken away from a job that allows it, so a provider's
/// tool shells would all leave it.
fn kill_on_close_job() -> io::Result<OwnedHandle> {
    // SAFETY: a new, unnamed job whose handle isn't inheritable (no
    // security attributes), owned at once, so a failure closes it.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job as RawHandle);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            job.as_raw_handle() as HANDLE,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

impl Family {
    pub(super) fn contain_self() -> io::Result<Family> {
        let job = kill_on_close_job()?;
        // SAFETY: joining the job just made; on failure its handle closes
        // with `job`, before this process is in it.
        if unsafe { AssignProcessToJobObject(job.as_raw_handle() as HANDLE, GetCurrentProcess()) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Family {
            job: Held(job.into_raw_handle() as HANDLE),
        })
    }

    /// Nothing to do: the job keeps every member wherever its parent went.
    pub(super) fn count(&self) {}

    #[cfg(feature = "async")]
    pub(super) fn prepare(&self, _cmd: &mut tokio::process::Command) {}

    #[cfg(feature = "async")]
    pub(super) fn join(&self, _child: &tokio::process::Child) -> io::Result<Member> {
        Ok(Member)
    }

    /// Every process id in the job, this one among them.
    fn ids(&self) -> io::Result<Vec<Pid>> {
        let header = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList);
        let mut room = 64usize;
        loop {
            let words = header.div_ceil(size_of::<usize>()) + room;
            let mut buffer = vec![0usize; words];
            let bytes = (words * size_of::<usize>()) as u32;
            // SAFETY: the buffer is `bytes` long and aligned for the list,
            // which the call writes no more than.
            let done = unsafe {
                QueryInformationJobObject(
                    self.job.0,
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    bytes,
                    std::ptr::null_mut(),
                )
            };
            // SAFETY: the buffer starts with the list's header.
            let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
            if done == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(ERROR_MORE_DATA as i32) {
                    room = (list.NumberOfAssignedProcesses as usize).max(room * 2) + 16;
                    continue;
                }
                return Err(error);
            }
            let count = list.NumberOfProcessIdsInList as usize;
            let first = header / size_of::<usize>();
            return Ok(buffer[first..first + count]
                .iter()
                .map(|&id| id as Pid)
                .collect());
        }
    }

    /// Each process the job lists but us: running, or one we can't reach.
    /// An entry is left out only once it is shown to be no member any more:
    /// its id names no process, or a process outside our job (the member
    /// left and its id was reused), or one that has exited (the job's list
    /// can still name a member that has just exited).
    fn census(&self) -> io::Result<Vec<Seen>> {
        let me = std::process::id();
        let mut seen = Vec::new();
        for pid in self.ids()? {
            if pid == me {
                continue;
            }
            // SAFETY: opening a process by id; a null handle is an error.
            let handle = unsafe {
                OpenProcess(
                    PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                    0,
                    pid,
                )
            };
            if handle.is_null() {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_INVALID_PARAMETER as i32) {
                    seen.push(Seen::Unreachable(pid, error));
                }
                continue;
            }
            // SAFETY: a fresh handle this process owns.
            let handle = unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) };
            let raw = handle.as_raw_handle() as HANDLE;
            let mut inside = 0;
            // SAFETY: a query of a handle we own against our job.
            if unsafe { IsProcessInJob(raw, self.job.0, &mut inside) } == 0 {
                seen.push(Seen::Unreachable(pid, io::Error::last_os_error()));
                continue;
            }
            if inside == 0 {
                continue;
            }
            // SAFETY: a zero-timeout wait on a handle we own.
            match unsafe { WaitForSingleObject(raw, 0) } {
                WAIT_OBJECT_0 => {}
                WAIT_TIMEOUT => seen.push(Seen::Live(pid, handle)),
                _ => seen.push(Seen::Unreachable(pid, io::Error::last_os_error())),
            }
        }
        Ok(seen)
    }

    pub(super) fn members(&self) -> io::Result<Vec<Pid>> {
        Ok(self.census()?.iter().map(Seen::pid).collect())
    }

    pub(super) fn kill_others(&self) -> io::Result<()> {
        // A member may start another while the last is killed: go round
        // until none is left, within one deadline for all of it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut refused: Option<(Pid, io::Error)> = None;
        loop {
            let mut live = Vec::new();
            let mut unreachable = Vec::new();
            for seen in self.census()? {
                match seen {
                    Seen::Live(pid, handle) => live.push((pid, handle)),
                    Seen::Unreachable(pid, error) => unreachable.push((pid, error)),
                }
            }
            if live.is_empty() {
                return match unreachable.into_iter().next().or(refused) {
                    None => Ok(()),
                    Some((pid, error)) => Err(io::Error::new(
                        error.kind(),
                        format!("member {pid} can't be ended: {error}"),
                    )),
                };
            }
            if std::time::Instant::now() >= deadline {
                let left: Vec<Pid> = live.iter().map(|(pid, _)| *pid).collect();
                let why = refused
                    .map(|(pid, error)| format!("; ending {pid}: {error}"))
                    .unwrap_or_default();
                return Err(io::Error::other(format!(
                    "{} members still run after being killed: {left:?}{why}",
                    left.len()
                )));
            }
            for (pid, handle) in &live {
                let raw = handle.as_raw_handle() as HANDLE;
                // SAFETY: terminating, then asking after, a member whose
                // handle we own.
                unsafe {
                    if TerminateProcess(raw, 1) == 0 && WaitForSingleObject(raw, 0) != WAIT_OBJECT_0
                    {
                        refused = Some((*pid, io::Error::last_os_error()));
                    }
                }
            }
            for (_, handle) in &live {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                // SAFETY: waiting on a process handle we own.
                unsafe {
                    WaitForSingleObject(
                        handle.as_raw_handle() as HANDLE,
                        u32::try_from(left.as_millis()).unwrap_or(u32::MAX),
                    );
                }
            }
        }
    }
}

/// One entry of the job's list, as [`Family::census`] found it.
enum Seen {
    Live(Pid, OwnedHandle),
    /// It may still run, and can't be opened or asked after.
    Unreachable(Pid, io::Error),
}

impl Seen {
    fn pid(&self) -> Pid {
        match self {
            Seen::Live(pid, _) | Seen::Unreachable(pid, _) => *pid,
        }
    }
}

#[cfg(feature = "async")]
#[derive(Debug)]
pub(super) struct Member;

#[cfg(feature = "async")]
impl Member {
    pub(super) async fn release(self) {}
}

/// A child in a job of its own, which ends what is left of it when the
/// tree is dropped.
#[cfg(feature = "async")]
#[derive(Debug)]
pub(super) struct Tree {
    job: OwnedHandle,
}

#[cfg(feature = "async")]
impl Tree {
    pub(super) fn spawn(
        cmd: &mut tokio::process::Command,
    ) -> io::Result<(tokio::process::Child, Tree)> {
        let job = kill_on_close_job()?;
        // Suspended until it is in the job, so nothing it starts is born
        // outside.
        cmd.as_std_mut().creation_flags(CREATE_SUSPENDED);
        let mut child = cmd.spawn()?;
        let entered = match child.raw_handle() {
            // SAFETY: the job just made, and the child's own process
            // handle, open while `child` is; a process created suspended
            // runs once its one thread is resumed.
            Some(process) => unsafe {
                if AssignProcessToJobObject(job.as_raw_handle() as HANDLE, process as HANDLE) == 0 {
                    Err(io::Error::last_os_error())
                } else if NtResumeProcess(process as HANDLE) < 0 {
                    Err(io::Error::other("resuming the child failed"))
                } else {
                    Ok(())
                }
            },
            None => Err(io::Error::other("the child has already been reaped")),
        };
        match entered {
            Ok(()) => Ok((child, Tree { job })),
            Err(error) => {
                let _ = child.start_kill();
                Err(error)
            }
        }
    }

    pub(super) fn kill(&self) -> io::Result<()> {
        // SAFETY: ending the processes of the job whose handle we own.
        if unsafe { TerminateJobObject(self.job.as_raw_handle() as HANDLE, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(feature = "async")]
#[derive(Debug)]
pub(crate) struct Tether;

#[cfg(feature = "async")]
impl Tether {
    pub(crate) fn new(_leader: &tokio::process::Child) -> io::Result<Tether> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Windows has no process groups to tether; a Family's job is the tether",
        ))
    }

    pub(crate) fn pid(&self) -> Option<Pid> {
        None
    }

    pub(crate) async fn release(self) {}
}

// The suspend and resume ntdll exports, which windows-sys doesn't carry.
// raw-dylib needs no import library.
#[link(name = "ntdll.dll", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn NtSuspendProcess(process: HANDLE) -> i32;
    fn NtResumeProcess(process: HANDLE) -> i32;
}

#[derive(Debug)]
pub(super) struct ProcessRef {
    handle: OwnedHandle,
    pid: Pid,
}

const RIGHTS: u32 = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;

/// Each running process's parent, as it was when it started.
fn parents() -> io::Result<HashMap<Pid, Pid>> {
    // SAFETY: no pointers; the result is checked before it is used.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a valid handle this function alone owns.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot as RawHandle) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut all = HashMap::new();
    // SAFETY: `entry` is a PROCESSENTRY32W whose dwSize says so.
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        all.insert(entry.th32ProcessID, entry.th32ParentProcessID);
        // SAFETY: as for the first.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    Ok(all)
}

pub(super) fn ancestors(pid: Pid) -> Option<Vec<Pid>> {
    let parents = parents().ok()?;
    let started = |pid| ProcessRef::open(pid).and_then(|it| it.started()).ok();
    let (mut at, mut born) = (pid, started(pid)?);
    let mut all = vec![at];
    // A parent's number may be another process's by now, a younger one's. One
    // that can't be asked is another user's, under whom nothing of this
    // user's runs.
    while let Some(&parent) = parents.get(&at)
        && !all.contains(&parent)
        && let Some(older) = started(parent).filter(|older| *older <= born)
    {
        all.push(parent);
        (at, born) = (parent, older);
    }
    Some(all)
}

impl ProcessRef {
    pub(super) fn open(pid: Pid) -> io::Result<ProcessRef> {
        // SAFETY: opening a process by id; a null handle is an error.
        let mut handle = unsafe { OpenProcess(RIGHTS | PROCESS_SUSPEND_RESUME, 0, pid) };
        if handle.is_null() {
            // SAFETY: as above, without the right to suspend it.
            handle = unsafe { OpenProcess(RIGHTS, 0, pid) };
        }
        if handle.is_null() {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no process {pid} runs"),
                ));
            }
            return Err(error);
        }
        // SAFETY: a fresh handle this process owns.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) };
        Ok(ProcessRef { handle, pid })
    }

    #[cfg(feature = "async")]
    pub(super) fn of_child(child: &tokio::process::Child) -> io::Result<ProcessRef> {
        let handle = child
            .raw_handle()
            .ok_or_else(|| io::Error::other("the child has already been reaped"))?;
        Self::of_handle(handle as HANDLE)
    }

    pub(super) fn of_std_child(child: &std::process::Child) -> io::Result<ProcessRef> {
        Self::of_handle(child.as_raw_handle() as HANDLE)
    }

    fn of_handle(handle: HANDLE) -> io::Result<ProcessRef> {
        let copy = duplicate(handle)?;
        // SAFETY: a fresh duplicate this process owns.
        let handle = unsafe { OwnedHandle::from_raw_handle(copy as RawHandle) };
        // SAFETY: querying a process handle we own.
        let pid = unsafe { GetProcessId(handle.as_raw_handle() as HANDLE) };
        if pid == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(ProcessRef { handle, pid })
    }

    fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle() as HANDLE
    }

    pub(super) fn pid(&self) -> Pid {
        self.pid
    }

    pub(super) fn alive(&self) -> bool {
        // SAFETY: a zero-timeout wait on a process handle we own.
        unsafe { WaitForSingleObject(self.raw(), 0) == WAIT_TIMEOUT }
    }

    pub(super) fn kill_group(&self) -> io::Result<()> {
        self.kill()
    }

    pub(super) fn kill(&self) -> io::Result<()> {
        if !self.alive() {
            return Ok(());
        }
        // SAFETY: terminating the process whose handle we own.
        if unsafe { TerminateProcess(self.raw(), 1) } == 0 {
            let error = io::Error::last_os_error();
            // It exited between the look and the kill.
            // SAFETY: as in alive.
            if unsafe { WaitForSingleObject(self.raw(), 0) } == WAIT_OBJECT_0 {
                return Ok(());
            }
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn ask_to_stop(&self) -> io::Result<()> {
        if !self.alive() {
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Windows has no way to ask a process without a window to stop",
        ))
    }

    pub(super) fn image(&self) -> io::Result<std::path::PathBuf> {
        use std::os::windows::ffi::OsStringExt as _;
        let mut buffer = vec![0u16; 32_768];
        let mut size = buffer.len() as u32;
        // SAFETY: `buffer` holds `size` units; the handle is ours, with
        // PROCESS_QUERY_LIMITED_INFORMATION.
        let read = unsafe {
            QueryFullProcessImageNameW(
                self.raw(),
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &mut size,
            )
        };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(std::ffi::OsString::from_wide(&buffer[..size as usize]).into())
    }

    pub(super) fn started(&self) -> io::Result<std::time::SystemTime> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: querying a process handle we own into four FILETIMEs.
        let read = unsafe {
            GetProcessTimes(
                self.raw(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        // 100 ns units since 1601, the Unix epoch 11644473600 s after it.
        let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        let since_unix = ticks
            .checked_sub(11_644_473_600 * 10_000_000)
            .ok_or_else(|| io::Error::other("the process started before 1970"))?;
        Ok(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(since_unix * 100))
    }

    #[cfg(feature = "async")]
    pub(super) async fn exited(&self) -> io::Result<()> {
        if !self.alive() {
            return Ok(());
        }
        wait::signalled(self.raw())?.await;
        Ok(())
    }

    pub(super) fn hang_up(&self) -> io::Result<()> {
        self.kill()
    }

    pub(super) fn in_foreground(&self) -> Option<bool> {
        None
    }

    pub(super) fn suspend(&self) -> io::Result<()> {
        // SAFETY: suspending the process whose handle we own.
        self.nt(unsafe { NtSuspendProcess(self.raw()) })
    }

    pub(super) fn resume(&self) -> io::Result<()> {
        // SAFETY: resuming the process whose handle we own.
        self.nt(unsafe { NtResumeProcess(self.raw()) })
    }

    pub(super) fn reap(&self) -> io::Result<i32> {
        // SAFETY: waiting on and querying a process handle we own.
        unsafe {
            if WaitForSingleObject(self.raw(), INFINITE) != WAIT_OBJECT_0 {
                return Err(io::Error::last_os_error());
            }
            let mut code = 0u32;
            if GetExitCodeProcess(self.raw(), &mut code) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(code as i32)
        }
    }

    pub(super) fn for_successor(&self) -> io::Result<Option<File>> {
        let copy = duplicate(self.raw())?;
        // SAFETY: a fresh duplicate this process owns; a File is how the
        // inheritance helpers carry a handle, and nothing reads it as one.
        Ok(Some(unsafe { File::from_raw_handle(copy as RawHandle) }))
    }

    pub(super) unsafe fn inherited(pid: Pid, handle: Option<u64>) -> io::Result<ProcessRef> {
        let Some(handle) = handle else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("no handle was handed over for process {pid}"),
            ));
        };
        // SAFETY: the caller's promise, passed on.
        let file = unsafe { file_from_inherited(handle) }?;
        let handle = OwnedHandle::from(file);
        // SAFETY: querying a process handle we own.
        let named = unsafe { GetProcessId(handle.as_raw_handle() as HANDLE) };
        if named != pid {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("the handle handed over names process {named}, not {pid}"),
            ));
        }
        Ok(ProcessRef { handle, pid })
    }

    fn nt(&self, status: i32) -> io::Result<()> {
        if status >= 0 {
            return Ok(());
        }
        if !self.alive() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("process {} has exited", self.pid),
            ));
        }
        /// STATUS_ACCESS_DENIED.
        const ACCESS_DENIED: i32 = 0xC000_0022_u32 as i32;
        if status == ACCESS_DENIED {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Err(io::Error::other(format!(
            "NTSTATUS {status:#010x} for process {}",
            self.pid
        )))
    }
}
