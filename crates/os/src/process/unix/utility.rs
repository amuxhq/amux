//! Starting a program at utility quality of service.
//!
//! The class is set as a program is started and can't be taken on after, and
//! std has no way to ask for it. So the child std forks becomes the program
//! itself, through `posix_spawn` with `POSIX_SPAWN_SETEXEC` (an exec that
//! takes spawn attributes), just before std's own exec. When that fails,
//! std's exec runs as it would have, and its error is the one reported.

use std::ffi::{CString, OsString, c_char, c_int};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::process::CommandExt as _;
use std::ptr;

/// `QOS_CLASS_UTILITY`, from `sys/qos.h`.
const UTILITY: u32 = 0x11;

unsafe extern "C" {
    fn posix_spawnattr_set_qos_class_np(
        attributes: *mut libc::posix_spawnattr_t,
        class: u32,
    ) -> c_int;
    fn qos_class_main() -> u32;
}

/// Strings as C takes them: pointers, ending in a null one.
struct Strings {
    pointers: Vec<*mut c_char>,
    _owned: Vec<CString>,
}

impl Strings {
    fn new(strings: impl IntoIterator<Item = Vec<u8>>) -> Option<Self> {
        let owned: Vec<CString> = strings
            .into_iter()
            .map(CString::new)
            .collect::<Result<_, _>>()
            .ok()?;
        let pointers = owned
            .iter()
            .map(|string| string.as_ptr().cast_mut())
            .chain([ptr::null_mut()])
            .collect();
        Some(Self {
            pointers,
            _owned: owned,
        })
    }
}

struct Attributes(libc::posix_spawnattr_t);

impl Attributes {
    fn new() -> Option<Self> {
        let mut attributes = ptr::null_mut();
        // SAFETY: an out parameter this owns, destroyed on drop.
        if unsafe { libc::posix_spawnattr_init(&mut attributes) } != 0 {
            return None;
        }
        let mut attributes = Self(attributes);
        // SAFETY: attributes just made, and constants they take.
        let set = unsafe {
            posix_spawnattr_set_qos_class_np(&mut attributes.0, UTILITY) == 0
                && libc::posix_spawnattr_setflags(
                    &mut attributes.0,
                    libc::POSIX_SPAWN_SETEXEC as libc::c_short,
                ) == 0
        };
        set.then_some(attributes)
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: made by posix_spawnattr_init and destroyed once.
        unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
    }
}

/// Everything the child needs, made before the fork: after it, in a process
/// that had other threads, nothing may be allocated.
struct Utility {
    /// Where the program may be, in the order a shell would look.
    programs: Vec<CString>,
    arguments: Strings,
    environment: Strings,
    attributes: Attributes,
}

// SAFETY: the pointers are to memory the value owns and nothing changes.
unsafe impl Send for Utility {}
// SAFETY: as above.
unsafe impl Sync for Utility {}

impl Utility {
    fn of(cmd: &std::process::Command) -> Option<Self> {
        let mut environment: Vec<(OsString, OsString)> = std::env::vars_os()
            .filter(|(name, _)| !cmd.get_envs().any(|(changed, _)| changed == name))
            .collect();
        environment.extend(
            cmd.get_envs()
                .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned()))),
        );
        let program = cmd.get_program();
        let programs = if program.as_bytes().contains(&b'/') {
            vec![CString::new(program.as_bytes()).ok()?]
        } else {
            environment
                .iter()
                .find(|(name, _)| name == "PATH")
                .into_iter()
                .flat_map(|(_, path)| std::env::split_paths(path))
                .filter_map(|folder| {
                    CString::new(folder.join(program).into_os_string().into_vec()).ok()
                })
                .collect()
        };
        Some(Self {
            programs,
            arguments: Strings::new(
                [program]
                    .into_iter()
                    .chain(cmd.get_args())
                    .map(|argument| argument.as_bytes().to_vec()),
            )?,
            environment: Strings::new(environment.into_iter().map(|(name, value)| {
                let mut entry = name.into_vec();
                entry.push(b'=');
                entry.extend(value.into_vec());
                entry
            }))?,
            attributes: Attributes::new()?,
        })
    }

    /// Becomes the program. Returns only when none could be started.
    fn become_program(&self) {
        for program in &self.programs {
            // SAFETY: null-ended arrays of C strings and attributes, all
            // alive in `self`. With SETEXEC a success does not return.
            unsafe {
                libc::posix_spawn(
                    ptr::null_mut(),
                    program.as_ptr(),
                    ptr::null(),
                    &self.attributes.0,
                    self.arguments.pointers.as_ptr(),
                    self.environment.pointers.as_ptr(),
                )
            };
        }
    }
}

/// Whether this process is held to the utility class or a lower one, as one
/// started to give way is, and all it starts.
pub(in crate::process) fn gives_way() -> bool {
    // SAFETY: takes nothing and reads this process's own class. 0 is none.
    let class = unsafe { qos_class_main() };
    class != 0 && class <= UTILITY
}

pub(in crate::process) fn give_way(cmd: &mut std::process::Command) {
    let Some(utility) = Utility::of(cmd) else {
        return;
    };
    // SAFETY: the closure makes system calls on memory made before the
    // fork, and allocates nothing.
    unsafe {
        cmd.pre_exec(move || {
            utility.become_program();
            Ok(())
        });
    }
}
