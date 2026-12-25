//! The calls the current thread is in, as offsets into this program's own
//! file: what a stripped release can say of a panic, for its published
//! symbols to turn into functions and lines.

/// Where in the source a panic was, with no path of the machine that built it.
pub fn place(location: &std::panic::Location<'_>) -> String {
    let file = location.file();
    let file = if std::path::Path::new(file).is_absolute() {
        file.rsplit(['/', '\\']).next().unwrap_or(file)
    } else {
        file
    };
    format!("{file}:{}:{}", location.line(), location.column())
}

/// A panic's message when it is text in the source. One put together as it
/// panicked can hold anything, an error naming a file or a piece of what
/// somebody typed, so it is left out.
pub fn fixed_message(info: &std::panic::PanicHookInfo<'_>) -> Option<String> {
    info.payload()
        .downcast_ref::<&'static str>()
        .map(|text| (*text).to_owned())
}

/// The most calls walked: deeper than any stack of ours but one that
/// recursed without end.
const DEEPEST: usize = 256;

/// No code of ours lies further than this from where the program was
/// loaded, so a return address beyond it is another library's.
const LARGEST: usize = 1 << 30;

/// The calls this thread is in, innermost first, each an offset from where
/// the program was loaded. Calls in other libraries are left out, as their
/// offsets would mean nothing against our symbols. Empty where amux is a
/// library in somebody else's process (the iPhone and Android apps), whose
/// crashes the system describes.
#[inline(never)]
pub fn calls() -> Vec<u64> {
    let Some(base) = platform::base() else {
        return Vec::new();
    };
    let mut found = Vec::with_capacity(DEEPEST);
    platform::walk(&mut found);
    found
        .into_iter()
        // A return address is the instruction after the call, which can
        // belong to the next line or even the next function.
        .filter_map(|returns: usize| returns.checked_sub(1)?.checked_sub(base))
        .filter(|offset| *offset < LARGEST)
        .map(|offset| offset as u64)
        .collect()
}

#[cfg(unix)]
mod platform {
    use std::ffi::{c_int, c_void};

    use super::DEEPEST;

    // The unwinder the standard library already links.
    unsafe extern "C" {
        fn _Unwind_Backtrace(
            visit: extern "C" fn(*mut c_void, *mut c_void) -> c_int,
            found: *mut c_void,
        ) -> c_int;
        fn _Unwind_GetIP(context: *mut c_void) -> usize;
    }

    /// `_URC_NO_REASON`: go on to the caller.
    const ON: c_int = 0;
    /// `_URC_END_OF_STACK`: go no further.
    const STOP: c_int = 5;

    extern "C" fn visit(context: *mut c_void, found: *mut c_void) -> c_int {
        // SAFETY: `found` is the vector `walk` lends for as long as the
        // unwinder runs, and `context` is the unwinder's own.
        let (found, address) =
            unsafe { (&mut *found.cast::<Vec<usize>>(), _Unwind_GetIP(context)) };
        if found.len() == DEEPEST {
            return STOP;
        }
        found.push(address);
        ON
    }

    pub(super) fn walk(found: &mut Vec<usize>) {
        // SAFETY: `visit` takes back exactly the vector handed over here.
        unsafe { _Unwind_Backtrace(visit, std::ptr::from_mut(found).cast()) };
    }

    #[cfg(target_os = "macos")]
    pub(super) fn base() -> Option<usize> {
        unsafe extern "C" {
            fn _dyld_get_image_header(index: u32) -> *const c_void;
        }
        // SAFETY: takes no pointer. Image 0 is the program itself.
        let header = unsafe { _dyld_get_image_header(0) };
        (!header.is_null()).then_some(header.addr())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn base() -> Option<usize> {
        unsafe extern "C" {
            /// The linker's name for the start of the program's file.
            static __ehdr_start: u8;
        }
        Some((&raw const __ehdr_start).addr())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub(super) fn base() -> Option<usize> {
        None
    }
}

#[cfg(windows)]
mod platform {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;

    use super::DEEPEST;

    pub(super) fn walk(found: &mut Vec<usize>) {
        let mut addresses = [std::ptr::null_mut(); DEEPEST];
        // SAFETY: the array holds as many addresses as it is said to.
        let count = unsafe {
            RtlCaptureStackBackTrace(
                0,
                DEEPEST as u32,
                addresses.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        found.extend(
            addresses[..usize::from(count)]
                .iter()
                .map(|address| address.addr()),
        );
    }

    pub(super) fn base() -> Option<usize> {
        unsafe extern "C" {
            /// The linker's name for the start of the program's file.
            static __ImageBase: u8;
        }
        Some((&raw const __ImageBase).addr())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[inline(never)]
    fn caller() -> Vec<u64> {
        std::hint::black_box(calls())
    }

    #[test]
    fn the_calls_name_this_programs_own_functions_innermost_first() {
        let calls = caller();
        let base = platform::base().unwrap();
        // Which of these three an address is in: they can lie side by side
        // in the file, so it is the nearest one that starts before it.
        let functions = [
            platform::walk as *const () as usize - base,
            self::calls as *const () as usize - base,
            caller as *const () as usize - base,
        ];
        let within = |at: u64, function: usize| {
            let nearest = functions
                .iter()
                .filter(|start| **start <= at as usize)
                .max();
            nearest == Some(&function) && at as usize - function < 4096
        };
        let own = calls.iter().position(|at| within(*at, functions[1]));
        let its_caller = calls.iter().position(|at| within(*at, functions[2]));
        assert!(own.is_some() && its_caller.is_some(), "{calls:x?}");
        assert!(own <= its_caller, "{calls:x?}");
        assert!(calls.len() > 2, "{calls:x?}");
    }
}
