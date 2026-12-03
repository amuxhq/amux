//! The C ABI the phone calls.
//!
//! A thin C facade over [`app_bridge`]. One [`AmuxRuntime`] hosts the
//! embedded installation, with one profile per account. An [`AmuxProfile`] is
//! the fleet and chats of one of its profiles, opened for as long as it is on
//! screen; each open chat is an [`AmuxChat`]. View values cross as JSON whose
//! Swift mirrors are generated from the Rust definitions
//! (`cargo run -p ios-tools -- swift-types`), so the two sides share one
//! definition of every value.
//!
//! Every returned string is the caller's to free with `amux_string_free`,
//! and every byte buffer with `amux_bytes_free`. A null return means the
//! call failed; the reason goes to the log.

use std::ffi::{CStr, CString, c_char, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};

pub use app_bridge::{EdgeOverrides, Lifecycle, ProfileId, StartConfig};

mod review;

pub use review::*;

// The tests drive real agent processes and watch the wake descriptor as
// the iOS app's run loop does.
// Unix only by nature: the phone's bridge, whose wake is a descriptor (poll)
#[cfg(all(test, unix))]
mod tests;

/// Bytes the caller frees with `amux_bytes_free`.
#[repr(C)]
pub struct AmuxBytes {
    pub data: *mut u8,
    pub len: usize,
}

impl AmuxBytes {
    /// No bytes: a null pointer the caller may still free.
    fn empty() -> AmuxBytes {
        AmuxBytes {
            data: std::ptr::null_mut(),
            len: 0,
        }
    }

    /// A copy of `bytes` the caller owns until it frees them.
    fn leak(bytes: &[u8]) -> AmuxBytes {
        let boxed: Box<[u8]> = bytes.into();
        let len = boxed.len();
        AmuxBytes {
            data: Box::into_raw(boxed).cast(),
            len,
        }
    }
}

/// The embedded installation and every profile it hosts.
pub struct AmuxRuntime(app_bridge::AmuxRuntime);

/// One profile's fleet and chats.
pub struct AmuxProfile(app_bridge::AmuxProfile);

/// One open chat.
pub struct AmuxChat(app_bridge::AmuxChat);

// --- strings and pointers --------------------------------------------------

fn into_c_string(text: Option<String>) -> *mut c_char {
    text.and_then(|text| CString::new(text).ok())
        .map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Reads a NUL-terminated UTF-8 string.
///
/// # Safety
/// `text` is null or points to a NUL-terminated string that lives for the
/// call.
unsafe fn text<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller's contract above.
    unsafe { CStr::from_ptr(text) }.to_str().ok()
}

/// Runs a call, turning a panic into the failure value rather than letting
/// it unwind into the host.
fn guard<T>(failed: T, call: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(call)) {
        Ok(value) => value,
        Err(_) => {
            #[cfg(test)]
            CAUGHT.with(|caught| caught.set(caught.get() + 1));
            failed
        }
    }
}

// A shipping build aborts on a panic instead of unwinding, so a panic the
// guard turns into a failure in a test is a crash on the phone: the tests
// count them on the calling thread.
#[cfg(test)]
thread_local! {
    static CAUGHT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// # Safety
/// `runtime` is null or a live pointer from `amux_runtime_start`.
unsafe fn live_runtime<'a>(runtime: *const AmuxRuntime) -> Option<&'a AmuxRuntime> {
    // SAFETY: the caller's contract.
    unsafe { runtime.as_ref() }
}

/// # Safety
/// `profile` is null or a live pointer from `amux_profile_open`.
unsafe fn live_profile<'a>(profile: *const AmuxProfile) -> Option<&'a AmuxProfile> {
    // SAFETY: the caller's contract.
    unsafe { profile.as_ref() }
}

/// # Safety
/// `chat` is null or a live pointer from `amux_session_open`.
unsafe fn held_chat<'a>(chat: *const AmuxChat) -> Option<&'a AmuxChat> {
    // SAFETY: the caller's contract.
    unsafe { chat.as_ref() }
}

/// What a request on a handle that is gone answers.
const GONE: &str = "{\"Err\":\"the runtime has stopped\"}";

/// Answers a handle's request given as JSON, as JSON the caller frees; a
/// handle that is gone answers that the runtime has stopped. Null only when
/// the request panicked, which a shipping build aborts on instead. Each handle's
/// `amux_<handle>_request` is this over its own request type.
///
/// # Safety
/// `request` is null or a NUL-terminated string that lives for the call.
unsafe fn request_on<H>(
    handle: Option<&H>,
    request: *const c_char,
    answer: impl FnOnce(&H, Option<&str>) -> String,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let answered = match handle {
            // SAFETY: the caller's contract.
            Some(handle) => answer(handle, unsafe { text(request) }),
            None => GONE.to_owned(),
        };
        into_c_string(Some(answered))
    })
}

/// Starts a handle's act given as JSON and answers its ticket, or 0, which
/// no act answers, when the handle is gone. Each handle's
/// `amux_<handle>_act` is this over its own act type.
///
/// # Safety
/// `act` is null or a NUL-terminated string that lives for the call.
unsafe fn act_on<H>(
    handle: Option<&H>,
    act: *const c_char,
    start: impl FnOnce(&H, Option<&str>) -> u64,
) -> u64 {
    guard(0, || {
        // SAFETY: the caller's contract.
        handle.map_or(0, |handle| start(handle, unsafe { text(act) }))
    })
}

/// Writes a failure's reason where the caller asked for it.
///
/// # Safety
/// `error` is null or writable.
unsafe fn fail(error: *mut *mut c_char, reason: String) {
    if !error.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *error = CString::new(reason).map_or(std::ptr::null_mut(), CString::into_raw) };
    }
}

// --- the runtime -----------------------------------------------------------

/// This build's version, as a static string.
#[unsafe(no_mangle)]
pub extern "C" fn amux_version() -> *const c_char {
    static VERSION: std::sync::OnceLock<CString> = std::sync::OnceLock::new();
    VERSION
        .get_or_init(|| CString::new(app_bridge::version()).unwrap())
        .as_ptr()
}

/// Every byte this process has received from the hosts it reaches so far
/// (`app_bridge::bytes_received`).
#[unsafe(no_mangle)]
pub extern "C" fn amux_bytes_received() -> u64 {
    app_bridge::bytes_received()
}

/// Answers a request that needs no handle, a `StatelessRequest` as JSON:
/// `{"Ok": answer}` or `{"Err": reason}`. Callable from any thread; an
/// install or an update check blocks until it is done, so those are asked
/// off the main thread. The caller frees the answer.
///
/// # Safety
/// `request` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_request(request: *const c_char) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract.
        into_c_string(Some(app_bridge::request(unsafe { text(request) })))
    })
}

/// Starts the installation from a `StartConfig` as JSON, its transport
/// on a thread of its own and its cores stepped by `amux_runtime_step`.
/// Blocks, stepping them on the calling thread, until every profile's
/// store is open. Null on failure, with the reason in `error` when it is
/// not null, which the caller frees.
///
/// # Safety
/// `config` is a NUL-terminated string; `error` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_runtime_start(
    config: *const c_char,
    error: *mut *mut c_char,
) -> *mut AmuxRuntime {
    let started = guard(
        Err("the runtime panicked while starting".to_owned()),
        || {
            // SAFETY: the caller's contract.
            app_bridge::start_from_json(unsafe { text(config) }, app_bridge::Surface::Ios)
                .map(|runtime| Box::new(AmuxRuntime(runtime)))
        },
    );
    match started {
        Ok(runtime) => Box::into_raw(runtime),
        Err(reason) => {
            // SAFETY: the caller's contract.
            unsafe { fail(error, reason) };
            std::ptr::null_mut()
        }
    }
}

/// Attaches to amux on this machine, from an `AttachConfig` as JSON: the
/// same runtime `amux_runtime_start` answers, with the daemon's profiles
/// and their agents, reached over its sockets, and nothing hosted here.
/// Calls that only an installation hosted here can answer (pairing from
/// this device, its roster, a bearer) answer that they are the phone's.
/// Install amux first (`StatelessRequest::Install`). Null on failure, with the reason in
/// `error` when it is not null, which the caller frees.
///
/// # Safety
/// `config` is a NUL-terminated string; `error` is null or writable.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_runtime_attach(
    config: *const c_char,
    error: *mut *mut c_char,
) -> *mut AmuxRuntime {
    let attached = guard(
        Err("the runtime panicked while attaching".to_owned()),
        || {
            // SAFETY: the caller's contract.
            app_bridge::attach_from_json(unsafe { text(config) })
                .map(|runtime| Box::new(AmuxRuntime(runtime)))
        },
    );
    match attached {
        Ok(runtime) => Box::into_raw(runtime),
        Err(reason) => {
            // SAFETY: the caller's contract.
            unsafe { fail(error, reason) };
            std::ptr::null_mut()
        }
    }
}

/// A descriptor that becomes readable whenever something waits for
/// `amux_runtime_step`: inputs for the cores, views to redraw, answers to
/// acts. The app watches it from the queue it steps on; no Rust thread
/// ever calls into the app. -1 for no runtime.
///
/// # Safety
/// `runtime` is null or from `amux_runtime_start`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_runtime_wake_fd(runtime: *const AmuxRuntime) -> c_int {
    guard(-1, || {
        // SAFETY: the caller's contract.
        unsafe { live_runtime(runtime) }.map_or(-1, |runtime| runtime.0.wake_fd())
    })
}

/// Steps every input waiting for the cores on the calling queue, then
/// answers what moved since the last step as JSON:
///
/// - `profiles`: every profile, oldest first, when the list moved; null
///   otherwise.
/// - `fleets`: `[{"fleet": n, "delta": FleetDelta}]`, each open fleet that
///   moved, by the number `amux_profile_fleet_id` answers.
/// - `chats`: `[{"fleet": n, "delta": ChatDelta}]`, each open chat that
///   moved, with the fleet it belongs to.
/// - `sign_in_offers`: `[{"fleet": n, "offers": [..]}]`, each open
///   profile whose sign-in offers moved, with every offer it holds now.
/// - `onboarding`: `[{"fleet": n, "onboarding": OnboardingState}]`, each
///   followed profile whose setting up moved.
/// - `pairing`: `[{"fleet": n, "status": PairingStatusView}]`, each open
///   pairing window whose status moved.
/// - `sign_in_code`: `SignInCodeView`, present when an in-flight device
///   sign-in (`RuntimeAct::SignIn`) received its browser approval code.
/// - `answers`: `[{"ticket": n, "json": text}]`, each act that ended, its
///   result under the ticket the act returned, after the deltas of what it
///   moved.
///
/// Null for no runtime.
///
/// # Safety
/// `runtime` is null or from `amux_runtime_start`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_runtime_step(runtime: *const AmuxRuntime) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract.
        let Some(runtime) = (unsafe { live_runtime(runtime) }) else {
            return std::ptr::null_mut();
        };
        into_c_string(runtime.0.step())
    })
}

/// Feeds a `Lifecycle` input as JSON; blocks, stepping the cores, until
/// it is carried out. False on failure, with the reason in `error` when it
/// is not null, which the caller frees.
///
/// # Safety
/// `runtime` is from `amux_runtime_start`; `input` is a NUL-terminated
/// string; `error` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_runtime_feed(
    runtime: *const AmuxRuntime,
    input: *const c_char,
    error: *mut *mut c_char,
) -> bool {
    let fed = guard(Err("feeding the runtime panicked".to_owned()), || {
        // SAFETY: the caller's contract.
        let runtime = unsafe { live_runtime(runtime) }.ok_or("no runtime")?;
        // SAFETY: the caller's contract.
        runtime.0.feed_json(unsafe { text(input) })
    });
    match fed {
        Ok(()) => true,
        Err(reason) => {
            // SAFETY: the caller's contract.
            unsafe { fail(error, reason) };
            false
        }
    }
}

/// Stops the installation: flushes every profile's store and ends its
/// transport. Close every chat and profile first.
///
/// # Safety
/// `runtime` is null or from `amux_runtime_start`, and not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_runtime_stop(runtime: *mut AmuxRuntime) {
    if runtime.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    let runtime = unsafe { Box::from_raw(runtime) };
    guard((), || {
        runtime.0.stop();
    });
}

/// Answers a `RuntimeRequest` as JSON at once: `{"Ok": answer}` or
/// `{"Err": reason}`, each case's answer as the request names it. The
/// caller frees the answer.
///
/// # Safety
/// `runtime` is null or from `amux_runtime_start` or `amux_runtime_attach`;
/// `request` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_runtime_request(
    runtime: *const AmuxRuntime,
    request: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller's contract.
    unsafe {
        request_on(live_runtime(runtime), request, |runtime, request| {
            runtime.0.request(request)
        })
    }
}

/// Starts a `RuntimeAct` given as JSON and answers its ticket at once (0
/// for no runtime); a later `amux_runtime_step` hands over its
/// `{"Ok": answer}` or `{"Err": reason}` under the ticket, after what it
/// moved.
///
/// # Safety
/// `runtime` is null or from `amux_runtime_start` or `amux_runtime_attach`;
/// `act` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_runtime_act(runtime: *const AmuxRuntime, act: *const c_char) -> u64 {
    // SAFETY: the caller's contract.
    unsafe {
        act_on(live_runtime(runtime), act, |runtime, act| {
            runtime.0.act(act)
        })
    }
}

// --- one profile ---------------------------------------------------------

/// Opens a profile's fleet, by the profile's id; blocks, stepping the
/// cores, until it has caught up with the profile's store. Null on failure, with
/// the reason in `error` when it is not null.
///
/// # Safety
/// `runtime` is from `amux_runtime_start`; `profile` is a NUL-terminated
/// string; `error` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_profile_open(
    runtime: *const AmuxRuntime,
    profile: *const c_char,
    error: *mut *mut c_char,
) -> *mut AmuxProfile {
    let opened = guard(Err("opening the profile panicked".to_owned()), || {
        // SAFETY: the caller's contract.
        let runtime = unsafe { live_runtime(runtime) }.ok_or("no runtime")?;
        // SAFETY: the caller's contract.
        runtime
            .0
            .open_profile(unsafe { text(profile) })
            .map(|profile| Box::new(AmuxProfile(profile)))
    });
    match opened {
        Ok(profile) => Box::into_raw(profile),
        Err(reason) => {
            // SAFETY: the caller's contract.
            unsafe { fail(error, reason) };
            std::ptr::null_mut()
        }
    }
}

/// Closes a profile's fleet. No step hands over its delta, or its chats',
/// once this returns, however many acts are still in flight; they are
/// answered all the same. Close its chats first.
///
/// # Safety
/// `profile` is null or from `amux_profile_open`, and not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_profile_close(profile: *mut AmuxProfile) {
    if !profile.is_null() {
        // SAFETY: the caller's contract.
        let open = unsafe { Box::from_raw(profile) };
        open.0.close();
    }
}

/// The number deltas name this fleet by.
///
/// # Safety
/// `profile` is null or from `amux_profile_open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_profile_fleet_id(profile: *const AmuxProfile) -> u64 {
    // SAFETY: the caller's contract.
    unsafe { live_profile(profile) }.map_or(0, |open| open.0.fleet_id())
}

/// Answers a `ProfileRequest` as JSON at once: `{"Ok": answer}` or
/// `{"Err": reason}`, each case's answer as the request names it. The
/// fleet's reads, its filter and folded families, the foreground and
/// following the profile's setting up are asked this way. The caller frees
/// the answer.
///
/// # Safety
/// `profile` is null or from `amux_profile_open`; `request` is a
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_profile_request(
    profile: *const AmuxProfile,
    request: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller's contract.
    unsafe {
        request_on(live_profile(profile), request, |profile, request| {
            profile.0.request(request)
        })
    }
}

/// Starts a `ProfileAct` given as JSON and answers its ticket at once (0
/// for no profile); a later `amux_runtime_step` hands over its
/// `{"Ok": answer}` or `{"Err": reason}` under the ticket, after what it
/// moved in the fleet. Pairing, the roster, sign-in offers, setting up,
/// creating and changing agents, a host's folders and catalogue and the
/// dump are asked this way.
///
/// # Safety
/// `profile` is null or from `amux_profile_open`; `act` is a NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_profile_act(profile: *const AmuxProfile, act: *const c_char) -> u64 {
    // SAFETY: the caller's contract.
    unsafe {
        act_on(live_profile(profile), act, |profile, act| {
            profile.0.act(act)
        })
    }
}

/// Writes a person's report around the dump at `dump_path` (empty when
/// none was taken; a report's own directory to send it again), with its
/// `report.json` and the frozen frame as PNG, and sends it to the account
/// the profile is signed in to. The ticket answers `{"Ok": ReportSent}` or
/// `{"Err": ..}`. Its own call rather than a `ProfileAct`, because the
/// frame crosses as bytes, as an attachment's do.
///
/// # Safety
/// `profile` is from `amux_profile_open`; `dump_path` and `header` are
/// NUL-terminated strings or null; `frame` is null or `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_profile_submit_report(
    profile: *const AmuxProfile,
    dump_path: *const c_char,
    header: *const c_char,
    frame: *const u8,
    len: usize,
) -> u64 {
    guard(0, || {
        // SAFETY: the caller's contract.
        let Some(profile) = (unsafe { live_profile(profile) }) else {
            return 0;
        };
        // SAFETY: the caller's contract.
        let dump_path = unsafe { text(dump_path) }.unwrap_or_default();
        // SAFETY: the caller's contract.
        let header = unsafe { text(header) }
            .unwrap_or_default()
            .as_bytes()
            .to_vec();
        let frame = if frame.is_null() {
            Vec::new()
        } else {
            // SAFETY: the caller's contract.
            unsafe { std::slice::from_raw_parts(frame, len) }.to_vec()
        };
        profile.0.submit_report(dump_path, header, frame)
    })
}

// --- a chat ----------------------------------------------------------------

/// Opens a chat on a fleet agent, named by its `AgentKey` as JSON: its
/// deltas hand over the shared feed (only rows that draw, turns folded,
/// each row placed), the chat opening by outline entries. Blocks until the
/// session is widened with the rows this device holds, never on the
/// agent's host: the rest of the tail arrives as a page, and the kept
/// draft in a delta. Null on failure, with the reason in `error` when it
/// is not null.
///
/// # Safety
/// `profile` is from `amux_profile_open`; `agent` is a NUL-terminated
/// string; `error` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_open(
    profile: *const AmuxProfile,
    agent: *const c_char,
    error: *mut *mut c_char,
) -> *mut AmuxChat {
    let opened = guard(Err("opening the chat panicked".to_owned()), || {
        // SAFETY: the caller's contract.
        let profile = unsafe { live_profile(profile) }.ok_or("no profile")?;
        // SAFETY: the caller's contract.
        profile
            .0
            .open_chat(unsafe { text(agent) })
            .map(|chat| Box::new(AmuxChat(chat)))
    });
    match opened {
        Ok(chat) => Box::into_raw(chat),
        Err(reason) => {
            // SAFETY: the caller's contract.
            unsafe { fail(error, reason) };
            std::ptr::null_mut()
        }
    }
}

/// The number deltas name this chat by, within its fleet.
///
/// # Safety
/// `chat` is from `amux_session_open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_id(chat: *const AmuxChat) -> u64 {
    // SAFETY: the caller's contract.
    unsafe { held_chat(chat) }.map_or(0, |open| open.0.id())
}

/// Closes a chat. No step hands over its delta once this returns, however
/// many of its acts are still in flight; they are answered all the same.
///
/// # Safety
/// `chat` is null or from `amux_session_open`, and not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_close(chat: *mut AmuxChat) {
    if !chat.is_null() {
        // SAFETY: the caller's contract.
        let open = unsafe { Box::from_raw(chat) };
        open.0.close();
    }
}

/// The chat whole as a `ChatDelta`, for the app's model opening on it:
/// every key, the frame and the views around it. No step hands over a
/// delta of the chat before this; every one after says what moved since.
///
/// # Safety
/// `chat` is from `amux_session_open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_opening(chat: *const AmuxChat) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract.
        let Some(open) = (unsafe { held_chat(chat) }) else {
            return std::ptr::null_mut();
        };
        into_c_string(open.0.opening())
    })
}

/// Tells the chat whether the reader is at the newest row (true) or has
/// scrolled into history (false). A chat opens following.
///
/// # Safety
/// `chat` is from `amux_session_open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_follow(chat: *const AmuxChat, following: bool) {
    guard((), || {
        // SAFETY: the caller's contract.
        if let Some(open) = unsafe { held_chat(chat) } {
            open.0.follow(following);
        }
    });
}

/// The `Draft` this device kept for the agent when the chat opened, or
/// null JSON.
///
/// # Safety
/// `chat` is from `amux_session_open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_kept_draft(chat: *const AmuxChat) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract.
        let Some(open) = (unsafe { held_chat(chat) }) else {
            return std::ptr::null_mut();
        };
        into_c_string(open.0.kept_draft())
    })
}

/// Keeps a `Draft`, as JSON, with this device's daemon as it now stands,
/// so it outlives the chat and the app; an empty one is forgotten.
///
/// # Safety
/// `chat` is from `amux_session_open`; `draft` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_keep_draft(chat: *const AmuxChat, draft: *const c_char) {
    guard((), || {
        // SAFETY: the caller's contract.
        if let Some(open) = unsafe { held_chat(chat) } {
            // SAFETY: the caller's contract.
            open.0.keep_draft(unsafe { text(draft) });
        }
    });
}

/// `[Row]` for these keys (a JSON array of strings), in order, skipping
/// keys not held, each run folded to its newest step unless
/// `amux_session_toggle_run` opened it: for a row drawn for the first
/// time, or after a reload.
///
/// # Safety
/// `chat` is from `amux_session_open`; `keys` is NUL-terminated or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_rows_for(
    chat: *const AmuxChat,
    keys: *const c_char,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract.
        let Some(open) = (unsafe { held_chat(chat) }) else {
            return std::ptr::null_mut();
        };
        // SAFETY: the caller's contract.
        into_c_string(open.0.rows_for(unsafe { text(keys) }))
    })
}

/// Opens or closes the run the row `member` belongs to; the next step
/// hands over its rows drawn so. The chat keeps an open run open as it
/// grows, older steps page in, or the window trims it.
///
/// # Safety
/// `chat` is from `amux_session_open`; `member` is NUL-terminated or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_toggle_run(chat: *const AmuxChat, member: *const c_char) {
    guard((), || {
        // SAFETY: the caller's contract.
        if let Some(open) = unsafe { held_chat(chat) } {
            // SAFETY: the caller's contract.
            let member = unsafe { text(member) }.unwrap_or_default();
            open.0.toggle_run(member);
        }
    });
}

/// Opens or closes the group of calls that opened agents the row `member`
/// belongs to ("3 subagents"); the next step hands over its rows drawn so.
/// Opening a row's agent is a separate gesture: `amux_session_open` on the
/// agent the delta's `agents` names for the row's `opens`.
///
/// # Safety
/// `chat` is from `amux_session_open`; `member` is NUL-terminated or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_toggle_group(chat: *const AmuxChat, member: *const c_char) {
    guard((), || {
        // SAFETY: the caller's contract.
        if let Some(open) = unsafe { held_chat(chat) } {
            // SAFETY: the caller's contract.
            let member = unsafe { text(member) }.unwrap_or_default();
            open.0.toggle_group(member);
        }
    });
}

/// Opens or closes a finished turn by its id, as its `TurnLine` row names
/// it: the line reads open at once, and a turn whose work is not held is
/// read in behind, its rows spliced in under the line in later steps.
///
/// # Safety
/// `chat` is from `amux_session_open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_toggle_turn_id(chat: *const AmuxChat, turn: u64) {
    guard((), || {
        // SAFETY: the caller's contract.
        if let Some(open) = unsafe { held_chat(chat) } {
            open.0.toggle_turn_id(turn);
        }
    });
}

/// Starts a `ChatAct`, as JSON, on the chat; the ticket answers what the
/// act says it answers.
///
/// # Safety
/// `chat` is from `amux_session_open`; `act` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_act(chat: *const AmuxChat, act: *const c_char) -> u64 {
    guard(0, || {
        // SAFETY: the caller's contract.
        let Some(open) = (unsafe { held_chat(chat) }) else {
            return 0;
        };
        // SAFETY: the caller's contract.
        open.0.act(unsafe { text(act) })
    })
}

/// A queued or sent prompt as the `Draft` it came from, its words and every
/// attachment whole, or null JSON: what a withdraw or an edit puts back in
/// the composer.
///
/// # Safety
/// `chat` is from `amux_session_open`; `input_id` is a NUL-terminated JSON
/// byte array.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_draft_of(
    chat: *const AmuxChat,
    input_id: *const c_char,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract.
        let Some(open) = (unsafe { held_chat(chat) }) else {
            return std::ptr::null_mut();
        };
        // SAFETY: the caller's contract.
        into_c_string(open.0.draft_of(unsafe { text(input_id) }))
    })
}

/// Forgets a not-confirmed input.
///
/// # Safety
/// `chat` is from `amux_session_open`; `input_id` is a NUL-terminated JSON
/// byte array.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_discard(chat: *const AmuxChat, input_id: *const c_char) {
    guard((), || {
        // SAFETY: the caller's contract.
        if let Some(open) = unsafe { held_chat(chat) } {
            // SAFETY: the caller's contract.
            open.0.discard(unsafe { text(input_id) });
        }
    });
}

/// Asks the agent's host which files changed for `comparison` (a JSON
/// `Comparison`), as the overview opens; the ticket answers
/// `{"Ok": Overview}` or `{"Err": ..}`.
///
/// # Safety
/// `chat` is from `amux_session_open`; `comparison` is a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_open_overview(
    chat: *const AmuxChat,
    comparison: *const c_char,
) -> u64 {
    guard(0, || {
        // SAFETY: the caller's contract.
        let Some(open) = (unsafe { held_chat(chat) }) else {
            return 0;
        };
        // SAFETY: the caller's contract.
        open.0.open_overview(unsafe { text(comparison) })
    })
}

/// Why an attachment of `size` bytes would be refused before anything of
/// it is read or stored, as a JSON string naming the file; JSON `null` when
/// it may go.
///
/// # Safety
/// `chat` is from `amux_session_open`; the strings are NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_attachment_refusal(
    chat: *const AmuxChat,
    name: *const c_char,
    mime: *const c_char,
    size: u64,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract.
        let Some(open) = (unsafe { held_chat(chat) }) else {
            return std::ptr::null_mut();
        };
        // SAFETY: the caller's contract.
        let name = unsafe { text(name) }.unwrap_or_default();
        // SAFETY: the caller's contract.
        let mime = unsafe { text(mime) }.unwrap_or_default();
        into_c_string(open.0.attachment_refusal(name, mime, size))
    })
}

/// Stores bytes to attach to a prompt; the ticket answers
/// `{"Ok": BlobRef}` or `{"Err": ..}`.
///
/// # Safety
/// `chat` is from `amux_session_open`; `data` points to `len` bytes; the
/// strings are NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_put_blob(
    chat: *const AmuxChat,
    data: *const u8,
    len: usize,
    name: *const c_char,
    mime: *const c_char,
) -> u64 {
    guard(0, || {
        // SAFETY: the caller's contract.
        let Some(open) = (unsafe { held_chat(chat) }) else {
            return 0;
        };
        let bytes = if data.is_null() {
            Vec::new()
        } else {
            // SAFETY: the caller's contract.
            unsafe { std::slice::from_raw_parts(data, len) }.to_vec()
        };
        // SAFETY: the caller's contract.
        let name = unsafe { text(name) }.unwrap_or_default();
        // SAFETY: the caller's contract.
        let mime = unsafe { text(mime) }.unwrap_or_default();
        open.0.put_blob(bytes, name, mime)
    })
}

/// An attachment's bytes, by its hash as a JSON byte array, once fetched.
/// Empty until then: asking starts the fetch, and the rows that show it
/// change when it lands.
///
/// # Safety
/// `chat` is from `amux_session_open`; `hash` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_blob(
    chat: *const AmuxChat,
    hash: *const c_char,
) -> AmuxBytes {
    guard(AmuxBytes::empty(), || {
        // SAFETY: the caller's contract.
        let Some(open) = (unsafe { held_chat(chat) }) else {
            return AmuxBytes::empty();
        };
        // SAFETY: the caller's contract.
        match open.0.blob(unsafe { text(hash) }) {
            Some(bytes) => AmuxBytes::leak(&bytes),
            None => AmuxBytes::empty(),
        }
    })
}

/// Whether fetching an attachment's bytes failed, by its hash as a JSON byte
/// array.
///
/// # Safety
/// `chat` is from `amux_session_open`; `hash` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_blob_failed(
    chat: *const AmuxChat,
    hash: *const c_char,
) -> bool {
    guard(false, || {
        // SAFETY: the caller's contract.
        unsafe { held_chat(chat) }.is_some_and(|open| {
            // SAFETY: the caller's contract.
            open.0.blob_failed(unsafe { text(hash) })
        })
    })
}

/// Fetches an attachment's bytes again, after a failure. The rows that show
/// it change when it lands.
///
/// # Safety
/// `chat` is from `amux_session_open`; `hash` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_session_fetch_blob(chat: *const AmuxChat, hash: *const c_char) {
    guard((), || {
        // SAFETY: the caller's contract.
        if let Some(open) = unsafe { held_chat(chat) } {
            // SAFETY: the caller's contract.
            open.0.fetch_blob(unsafe { text(hash) });
        }
    });
}

// --- freeing ---------------------------------------------------------------

/// # Safety
/// `text` is null or a string this library returned, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_string_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: the caller's contract.
        drop(unsafe { CString::from_raw(text) });
    }
}

/// # Safety
/// `bytes` came from this library, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amux_bytes_free(bytes: AmuxBytes) {
    if !bytes.data.is_null() {
        // SAFETY: the caller's contract: this is the boxed slice we leaked.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(bytes.data, bytes.len)) });
    }
}
