//! Starting processes in the background, containing what a process starts,
//! pinning a process so its pid can't be reused under us, and handing files
//! to a successor.
//!
//! How amux's processes use these: the supervisor and daemon start with
//! [`Detach::Session`], each
//! agent with [`Detach::Group`]; the agent's first act is
//! [`Family::contain_self`], so its provider and everything the provider
//! starts are its family; and the daemon holds each agent as a
//! [`ProcessRef`].
//!
//! A process tree is ended four ways, each for a caller the others can't
//! serve:
//!
//! - [`Tree`]: a short command started for the purpose, contained from its
//!   start. Windows can only put a child in a job before it runs, so this
//!   containment can't be added to a process already running.
//! - [`Family::kill_others`]: the calling process's own family, from
//!   inside it, sparing itself, and reaching the members it counted before
//!   they were reparented away.
//! - [`Tether`]: a process group ended when the process that started it
//!   dies, by a shell in the group, since the dead process can do nothing.
//! - [`ProcessRef::kill_tree`]: any other process and what it started,
//!   from outside, with nothing set up at its start: its process group and
//!   a census of what runs below it now.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Output, Stdio};

use crate::Pid;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(unix)]
pub(crate) use unix::exec_write_guard;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(test)]
pub(crate) mod tests;

/// How a background process is detached from the one that starts it.
///
/// Unix: `Group` is a process group of its own (`process_group(0)`, what
/// agents use), `Session` a session of its own (`setsid`, what the
/// supervisor and a daemon started from a terminal use), so the starting
/// terminal's hangup never reaches it.
///
/// Windows: the two are the same. `CREATE_NO_WINDOW` gives the process a
/// console of its own with no window, which everything it starts shares,
/// so nothing below it ever shows one; `CREATE_NEW_PROCESS_GROUP` keeps a
/// Ctrl+C in the starting console from reaching it; and
/// `CREATE_BREAKAWAY_FROM_JOB` takes it out of the starter's job, so a
/// terminal's or an SSH session's job ending doesn't end it. When the
/// starter's job forbids breakaway, [`spawn_background`] starts it inside
/// that job instead and says so. `DETACHED_PROCESS` is never used: a
/// console program started without a console gets a new, visible one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detach {
    Group,
    Session,
}

mod sealed {
    pub trait Sealed {}
}

/// A command [`background`] can configure and [`spawn_background`] can
/// start: `std::process::Command`, which starts a [`Background`], and with
/// the `async` feature `tokio::process::Command`, which starts an
/// [`AsyncBackground`].
pub trait Spawnable: sealed::Sealed {
    /// What a spawn returns.
    type Child;
    #[doc(hidden)]
    fn std_command(&mut self) -> &mut std::process::Command;
    /// Starts the command with the OS's own spawn (Unix).
    #[cfg(unix)]
    #[doc(hidden)]
    fn spawn_child(&mut self) -> io::Result<Self::Child>;
    /// Takes in a process started from the command (Windows).
    #[cfg(windows)]
    #[doc(hidden)]
    fn adopt(process: imp::Process) -> Self::Child;
}

impl sealed::Sealed for std::process::Command {}
impl Spawnable for std::process::Command {
    type Child = Background;
    fn std_command(&mut self) -> &mut std::process::Command {
        self
    }
    #[cfg(unix)]
    fn spawn_child(&mut self) -> io::Result<Background> {
        self.spawn().map(|inner| Background { inner })
    }
    #[cfg(windows)]
    fn adopt(process: imp::Process) -> Background {
        Background { inner: process }
    }
}

#[cfg(feature = "async")]
impl sealed::Sealed for tokio::process::Command {}
#[cfg(feature = "async")]
impl Spawnable for tokio::process::Command {
    type Child = AsyncBackground;
    fn std_command(&mut self) -> &mut std::process::Command {
        self.as_std_mut()
    }
    #[cfg(unix)]
    fn spawn_child(&mut self) -> io::Result<AsyncBackground> {
        self.spawn().map(|inner| AsyncBackground { inner })
    }
    #[cfg(windows)]
    fn adopt(process: imp::Process) -> AsyncBackground {
        AsyncBackground { inner: process }
    }
}

/// Configures `cmd` to run in the background: detached as `how` (see
/// [`Detach`]), with no window, and its working directory `cwd`. Start it
/// with [`spawn_background`], which gives it its standard streams and
/// whatever else it inherits.
pub fn background<C: Spawnable>(cmd: &mut C, how: Detach, cwd: &Path) {
    let std = cmd.std_command();
    std.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .current_dir(cwd);
    imp::detach(std, how);
}

/// One standard stream of a process [`spawn_background`] starts.
#[derive(Debug, Default)]
pub enum Stream {
    /// The null device.
    #[default]
    Null,
    /// This process's own.
    Inherit,
    File(File),
}

/// Everything a background process inherits: its three standard streams
/// and `files`, and nothing else this process holds.
///
/// Each of `files` reaches the child at the number [`raw_for_child`] gives,
/// which the caller tells it (an argument, an environment variable). It is
/// made inheritable for this one start and not after, so the caller needn't
/// [`set_inheritable`] it.
///
/// Windows: the start names these handles to the OS in an explicit list
/// (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`), so no other inheritable handle
/// this process holds reaches the child: not one its own starter passed
/// down unknowingly (a desktop app's pipes), nor one another thread marked
/// inheritable for a start of its own. Unix: Rust opens every descriptor
/// close-on-exec, so the child gets its streams and `files`.
#[derive(Debug, Default)]
pub struct Given<'a> {
    pub stdin: Stream,
    pub stdout: Stream,
    pub stderr: Stream,
    pub files: &'a [&'a File],
}

/// A background process just started.
#[derive(Debug)]
pub struct Spawned<C> {
    pub child: C,
    /// Windows: the job this process is in forbade breakaway, so the child
    /// was started again inside it, and ends when that job does. The
    /// caller should log it. Always false on Unix.
    pub breakaway_refused: bool,
}

/// Starts a command [`background`] configured, with what `given` names and
/// nothing else (see [`Given`]). On Windows, a start refused because this
/// process's job forbids breakaway (`ERROR_ACCESS_DENIED`) is tried once
/// more without breakaway, and the result says so.
///
/// Windows starts the process itself (`CreateProcessW`, as std can't name
/// the handles a child inherits) from the command's program, arguments,
/// environment changes and working directory: streams set on the command
/// are not read, `given` has them, and nor is an `env_clear`.
pub fn spawn_background<C: Spawnable>(
    cmd: &mut C,
    given: Given<'_>,
) -> io::Result<Spawned<C::Child>> {
    imp::spawn_background(cmd, given)
}

/// A process [`spawn_background`] started from a `std::process::Command`.
#[derive(Debug)]
pub struct Background {
    inner: imp::Background,
}

impl Background {
    pub fn id(&self) -> Pid {
        imp::background_id(&self.inner)
    }

    /// Pins the process, so its pid is never reused under a kill.
    pub fn pin(&self) -> io::Result<ProcessRef> {
        imp::background_pin(&self.inner).map(|inner| ProcessRef { inner })
    }

    /// How it exited, if it has.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        imp::background_try_wait(&mut self.inner)
    }

    /// Waits, blocking, for it to exit.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        imp::background_wait(&mut self.inner)
    }

    /// Ends it at once. `Ok` when it has already exited.
    pub fn kill(&mut self) -> io::Result<()> {
        imp::background_kill(&mut self.inner)
    }
}

/// A process [`spawn_background`] started from a `tokio::process::Command`.
#[cfg(feature = "async")]
#[derive(Debug)]
pub struct AsyncBackground {
    inner: imp::AsyncBackground,
}

#[cfg(feature = "async")]
impl AsyncBackground {
    pub fn id(&self) -> Pid {
        imp::async_background_id(&self.inner)
    }

    /// Pins the process, so its pid is never reused under a kill.
    pub fn pin(&self) -> io::Result<ProcessRef> {
        imp::async_background_pin(&self.inner).map(|inner| ProcessRef { inner })
    }

    /// Resolves once it has exited (and on Unix reaps it), with how.
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        imp::async_background_wait(&mut self.inner).await
    }
}

/// Readies `cmd` to start at the head of a process group of its own
/// (Unix: `process_group(0)`), so [`ProcessRef::kill_group`] reaches what
/// it starts that stays in the group, even once that has been reparented
/// away and no census of [`descendants`] finds it below. Windows: nothing;
/// a job does this there ([`Family`], [`Tree`]).
pub fn own_group<C: Spawnable>(cmd: &mut C) {
    imp::own_group(cmd.std_command());
}

/// Readies `cmd` to lead a session of its own (Unix: `setsid`), so
/// neither a kill of its starter's process group nor the hangup of its
/// starter's terminal reaches it: what [`Detach::Session`] does for a
/// background process, and what a provider's tool shell does for a
/// command it leaves running. Windows: nothing; what a process starts
/// stays in its starter's job, and only [`spawn_background`] takes it
/// out.
pub fn own_session<C: Spawnable>(cmd: &mut C) {
    imp::own_session(cmd.std_command());
}

/// Readies `cmd` to give way to other programs when the machine is busy,
/// and everything it starts with it. Call it last, once `cmd` has its
/// arguments and environment; an `env_clear` or an `arg0` is not seen.
///
/// macOS: utility quality of service, the class below ordinary programs'. A
/// nice value of 10 leaves a process in the ordinary class, sharing it with
/// what it should give way to. Linux: a nice value of 10, and first in line
/// when memory runs out; [`set_apart`] does the rest once it runs. Windows:
/// the below-normal priority class. A command that can't be readied starts
/// as it would have.
pub fn give_way<C: Spawnable>(cmd: &mut C) {
    imp::give_way(cmd.std_command());
}

/// Whether this process runs at a lowered priority: started to give way
/// ([`give_way`]), or by a process that was. macOS and Linux don't let a
/// process without privileges take that back.
pub fn gives_way() -> bool {
    imp::gives_way()
}

/// Moves the process `pid`, started just now, and what it starts from here
/// on, into a resource group of its own, so a kill for memory takes that
/// group and not its starter's, and all such groups together get the share
/// of the processor their starter's group does. It is moved on a thread of its own, which
/// tells `failed` when it could not be: the process runs on where it was.
///
/// Linux with systemd: a transient scope in the user's `app-amuxagents`
/// slice; a failure where there is no systemd to ask, or one before 253.
/// Elsewhere: nothing.
pub fn set_apart(pid: Pid, failed: impl FnOnce(io::Error) + Send + 'static) {
    #[cfg(target_os = "linux")]
    std::thread::spawn(move || {
        if let Err(error) = imp::set_apart(pid) {
            failed(error);
        }
    });
    #[cfg(not(target_os = "linux"))]
    let _ = (pid, failed);
}

/// Tells the system this process answers someone, though it shows no
/// window. Windows: out of the power throttling it may put a windowless
/// process under on battery. macOS says it in the login item
/// (`ProcessType`), and Linux throttles none: nothing there.
pub fn answer_promptly() {
    #[cfg(windows)]
    imp::answer_promptly();
}

/// Keeps every page this process has or comes to have in memory, however
/// little of that is left. Not its children's.
///
/// Linux, for one that may: root, or up to a limit. Elsewhere: nothing.
pub fn stay_in_memory() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    imp::stay_in_memory()?;
    Ok(())
}

/// A child at the head of a process tree that ends whole: what the child
/// starts, and what that starts, however it has been parented since. For a
/// short command that must leave nothing running once it is given up on,
/// such as a version check through a wrapper that starts the real program.
/// One of the four ways a tree is ended (see the module's documentation):
/// the one whose containment is set up as the child starts.
///
/// Unix: the child leads a process group of its own ([`own_group`]), and
/// [`Tree::kill`] is [`ProcessRef::kill_group`]; a process that leaves the
/// group (a session of its own) escapes. Windows: the child is started
/// suspended, put in a Job Object of its own (`KILL_ON_JOB_CLOSE`, no
/// breakaway) and only then let run, so everything it starts is born
/// inside; [`Tree::kill`] ends the job, and so does dropping the tree.
#[cfg(feature = "async")]
#[derive(Debug)]
pub struct Tree {
    inner: imp::Tree,
}

#[cfg(feature = "async")]
impl Tree {
    /// Starts `cmd` at the head of a tree of its own. On Windows the start
    /// replaces any creation flags `cmd` has, and a child that can't be
    /// put in its job is killed and the error returned.
    pub fn spawn(cmd: &mut tokio::process::Command) -> io::Result<(tokio::process::Child, Tree)> {
        imp::Tree::spawn(cmd).map(|(child, inner)| (child, Tree { inner }))
    }

    /// Ends the child and the rest of its tree at once (SIGKILL,
    /// `TerminateJobObject`). Unix reaches the group only while the child
    /// is unreaped: kill before waiting on it. `Ok` when all have gone.
    pub fn kill(&self) -> io::Result<()> {
        self.inner.kill()
    }
}

/// What [`exec_or_spawn`] leaves when the OS has no exec: the successor,
/// running. The caller hands over to it and exits.
#[derive(Debug)]
pub struct Replaced {
    pub child: Background,
    /// As [`Spawned::breakaway_refused`].
    pub breakaway_refused: bool,
}

/// Runs `cmd` to its end and answers what it wrote, with `input` written to
/// its standard input when given and nothing there otherwise. Waited for by
/// tokio inside a runtime, and on the calling thread where there is none
/// ([`crate::task`] says why).
///
/// The input is written while the output is read, so neither side waits on
/// a full pipe; a program that stops reading early says why on its way out.
#[cfg(feature = "async")]
pub async fn finished(
    mut cmd: tokio::process::Command,
    input: Option<Vec<u8>>,
) -> io::Result<Output> {
    if !crate::task::in_a_runtime() {
        return finished_here(cmd.into_std(), input);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let Some(input) = input else {
        return cmd.stdin(Stdio::null()).output().await;
    };
    let mut child = cmd.stdin(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().expect("standard input is piped");
    let write = async move {
        let _ = tokio::io::AsyncWriteExt::write_all(&mut stdin, &input).await;
    };
    let (_, output) = tokio::join!(write, child.wait_with_output());
    output
}

/// [`finished`], waited for on the calling thread.
pub fn finished_here(mut cmd: std::process::Command, input: Option<Vec<u8>>) -> io::Result<Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let Some(input) = input else {
        return cmd.stdin(Stdio::null()).output();
    };
    let mut child = cmd.stdin(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().expect("standard input is piped");
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let _ = io::Write::write_all(&mut stdin, &input);
        });
        child.wait_with_output()
    })
}

/// Replaces this process with `cmd`, which keeps this process's standard
/// streams and working directory, as an exec would, and inherits `files`
/// (as [`Given::files`]) and nothing else.
///
/// Unix: exec, which returns only on failure, so this never returns `Ok`.
/// Windows, which has no exec: starts `cmd` detached as
/// [`Detach::Session`] and returns it; the caller hands over and exits.
/// The successor's working directory is `cmd`'s, if it names one.
pub fn exec_or_spawn(cmd: std::process::Command, files: &[&File]) -> io::Result<Replaced> {
    imp::exec_or_spawn(cmd, files)
}

/// Becomes `cmd` in this process's terminal, and returns only why it didn't
/// start. Whoever waits for this process sees how `cmd` ended.
///
/// Unix: exec. Windows, which has no exec: waits for it, leaves ⌃C to it, and
/// exits with its code.
pub fn run_in_place(cmd: std::process::Command) -> io::Error {
    imp::run_in_place(cmd)
}

/// Whether [`exec_or_spawn`] keeps this process's pid: an exec (Unix), or
/// a successor of a pid of its own (Windows).
pub const EXEC_KEEPS_PID: bool = cfg!(unix);

/// The first call in every amux `main`.
///
/// Windows: clears `HANDLE_FLAG_INHERIT` on this process's own standard
/// handles, so a child started with handles inherited doesn't also inherit
/// the pipe this process was given (std duplicates a stream it passes on
/// as inherited, so nothing a child is meant to have is lost), and sets
/// `SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX`, so a hidden process
/// never blocks on a system dialog no one can see. Unix: opens `/dev/null`
/// onto any of descriptors 0, 1 and 2 that is closed, so no file opened
/// later becomes a standard stream by accident; descriptors need no more,
/// since std closes every one but the three on exec.
pub fn harden_start() {
    imp::harden_start();
}

/// Clears the signal mask this process was started with, before it starts
/// any thread, so it and what it starts can be stopped and interrupted. A process inherits its launcher's mask, and std's spawn
/// keeps it, so a process started from a thread that blocks signals (a
/// Grand Central Dispatch worker, where the Mac app starts amux) would
/// never hear SIGTERM or SIGINT, nor would anything it starts. Windows'
/// counterpart is the mark a process started in a group of its own
/// ([`background`]) carries and passes on, which has ⌃C ignored: without
/// this, nothing run in a terminal amux serves could be interrupted.
pub fn unblock_signals() {
    imp::unblock_signals();
}

/// The signal that ended a child, where the platform ends processes by
/// signals (Unix); None for one that exited with a code, and on Windows.
pub fn exit_signal(status: &ExitStatus) -> Option<i32> {
    imp::exit_signal(status)
}

/// Starts reaping, as each exits, the children this process already has
/// as it starts: those an earlier image of it started before it exec'd
/// itself ([`exec_or_spawn`]), which the new image has no handle on and
/// which would otherwise linger as zombies. A thread of its own polls for
/// them until the last has gone. Says how many it found.
///
/// Windows has no exec, so a process starts with no children, and an
/// exited process leaves no zombie: always `Ok(0)` (documented exception).
pub fn reap_inherited() -> io::Result<usize> {
    imp::reap_inherited()
}

/// Whether this process shows a console window: what a log says, so a
/// background process that would put one on the desktop is seen to.
/// Windows: whether its console (if any) has a window, which no process
/// [`background`] started has. Unix has no console windows: always false.
pub fn console_window() -> bool {
    imp::console_window()
}

/// Points this process's standard error at `file`, which may be dropped
/// afterwards. Unix: `dup2` onto descriptor 2. Windows: the process's
/// standard error handle (what Rust's `eprintln!` and a panic write to,
/// and what a child inheriting standard error gets) and the C runtime's
/// descriptor 2, both onto non-inheritable duplicates of `file`; a later
/// redirect closes the duplicates an earlier one made. Unix refuses
/// (`InvalidInput`) a `file` that is descriptor 2 itself, which a file
/// opened while standard error was closed is: [`harden_start`] first.
pub fn redirect_stderr(file: &File) -> io::Result<()> {
    imp::redirect_stderr(file)
}

/// Marks `file` to be inherited, or not, by the next process this one
/// starts or execs into. Unix: clears or sets `FD_CLOEXEC`. Windows: sets
/// or clears `HANDLE_FLAG_INHERIT`; std starts every child inheriting
/// every inheritable handle, so mark a file only around the one spawn that
/// should have it.
pub fn set_inheritable(file: &File, on: bool) -> io::Result<()> {
    imp::set_inheritable(file, on)
}

/// An anonymous pipe: its read end, then its write end, as files the
/// inheritance helpers take. Neither end is inheritable until
/// [`set_inheritable`] says so.
pub fn pipe() -> io::Result<(File, File)> {
    let (read, write) = io::pipe()?;
    Ok((imp::file_of_pipe(read), imp::file_of_pipe(write)))
}

/// A pipe's two ends (`read`, `write`: what [`pipe`] gives, or what
/// [`file_from_inherited`] took over) as streams on the current tokio
/// runtime, which must be running.
///
/// Unix: non-blocking, through the runtime's reactor. Windows: tokio's
/// file, whose reads and writes run on the blocking pool, since an
/// anonymous pipe can't be read overlapped.
#[cfg(feature = "async")]
pub fn async_pipe(
    read: File,
    write: File,
) -> io::Result<(
    impl tokio::io::AsyncRead + Send + Unpin + 'static,
    impl tokio::io::AsyncWrite + Send + Unpin + 'static,
)> {
    imp::async_pipe(read, write)
}

/// The read end of a [`pipe`] as a stream on the current tokio runtime, read
/// as [`async_pipe`]'s is.
#[cfg(feature = "async")]
pub fn async_reader(read: File) -> io::Result<impl tokio::io::AsyncRead + Send + Unpin + 'static> {
    imp::async_reader(read)
}

/// The number a successor is told for an inherited `file`, which it turns
/// back into a file with [`file_from_inherited`]: the descriptor on Unix,
/// the handle's value on Windows.
pub fn raw_for_child(file: &File) -> u64 {
    imp::raw_for_child(file)
}

/// Takes ownership of a file this process inherited as `raw` (what the
/// starter's [`raw_for_child`] said), and marks it not to be inherited
/// further.
///
/// `raw` is checked to name an open descriptor or handle (`InvalidInput`
/// when it doesn't, or when it is one of the three standard streams), but
/// whether anything else in this process already owns it can't be checked.
///
/// # Safety
///
/// `raw` must name a descriptor (Unix) or handle (Windows) that this
/// process inherited, that is open, and that nothing else in this process
/// owns or will close: the returned `File` becomes its only owner and
/// closes it on drop. Call this once per value, at the start, before
/// anything else could have opened (and so been given) the same number.
pub unsafe fn file_from_inherited(raw: u64) -> io::Result<File> {
    // SAFETY: the caller's contract above.
    unsafe { imp::file_from_inherited(raw) }
}

/// The calling process and everything it starts, contained: one of the
/// four ways a tree is ended (see the module's documentation), the one a
/// process uses on its own family.
///
/// Windows: [`Family::contain_self`] assigns this process to a new Job
/// Object (`KILL_ON_JOB_CLOSE`, its handle held non-inheritably and never
/// closed), so every child is born inside it: no suspended start, no race.
/// The job forbids breakaway: Git Bash (MSYS2, on Cygwin's runtime) starts
/// every command broken away from a job that allows it, which would take a
/// provider's tool shells out of the family. So nothing escapes, a build
/// daemon a tool starts included (a `setsid` escapes on Unix), and
/// [`spawn_background`] from inside the family starts its child inside.
/// When this process dies, however it dies, the handle closes and the rest
/// dies.
///
/// Unix: each child started through [`Family::prepare`] and
/// [`Family::join`] leads a process group of its own, tethered to this
/// process (see [`Tether`]); the census is every process descended from
/// this one, each pinned by its start time. A process that daemonizes
/// (leaves the group and is reparented away) escapes.
#[derive(Debug)]
pub struct Family {
    inner: imp::Family,
}

impl Family {
    /// Contains this process and what it starts from now on. Call it once,
    /// first, before starting anything.
    pub fn contain_self() -> io::Result<Family> {
        imp::Family::contain_self().map(|inner| Family { inner })
    }

    /// Readies `cmd` to start a member. Unix: `process_group(0)`, so the
    /// member's group can be signalled and tethered. Windows: nothing, since
    /// every child is born inside the job.
    #[cfg(feature = "async")]
    pub fn prepare(&self, cmd: &mut tokio::process::Command) {
        self.inner.prepare(cmd);
    }

    /// Joins a child just started from a command [`Family::prepare`]
    /// readied. Unix: tethers its group, so the group is asked to finish
    /// when this process dies. Windows: nothing; it was born inside.
    /// Release the member once the child has exited.
    #[cfg(feature = "async")]
    pub fn join(&self, child: &tokio::process::Child) -> io::Result<Member> {
        self.inner.join(child).map(|inner| Member { inner })
    }

    /// Counts the family as it stands, so a later [`Family::kill_others`]
    /// ends these members too, even once they have left it. Unix: a member
    /// whose parent exits is reparented away, out of every later census,
    /// as a provider's tool shell (a session of its own) is when the
    /// provider finishes on a polite stop; so a stop counts the family
    /// before it asks. Windows: nothing; the job keeps every member
    /// wherever its parent went.
    pub fn count(&self) {
        self.inner.count();
    }

    /// Ends every member but this process, at once (SIGKILL,
    /// `TerminateProcess`), each checked to still be the process it was.
    /// `Ok` only once no member is left: a census that can't be read, a
    /// member that can't be opened or ended (Windows: its DACL denies
    /// `PROCESS_TERMINATE`), or one still running after ten seconds is an
    /// error.
    pub fn kill_others(&self) -> io::Result<()> {
        self.inner.kill_others()
    }

    /// Every process in the family but this one, as it stands now. A
    /// process that has exited but not been reaped is not a member; one
    /// that can't be asked after is.
    pub fn members(&self) -> io::Result<Vec<Pid>> {
        self.inner.members()
    }
}

/// A child [`Family::join`] took in.
#[cfg(feature = "async")]
#[derive(Debug)]
pub struct Member {
    inner: imp::Member,
}

#[cfg(feature = "async")]
impl Member {
    /// Lets go once the child has exited. Unix: whatever it left in its
    /// group is sent SIGTERM, and the tether is reaped. Windows: nothing.
    /// Dropping a member unreleased asks its group to finish the same way,
    /// without waiting for the tether.
    pub async fn release(self) {
        self.inner.release().await;
    }
}

/// Ties a process group to the process that started it (Unix): one of the
/// four ways a tree is ended (see the module's documentation), the one
/// that works after its starter has died.
///
/// A provider leads a process group of its own, so nothing the agent's
/// death does reaches it: Claude finishes its turn after its
/// input closes, running tools for no one. The tether is a shell in the provider's process
/// group, reading a pipe only the agent holds: when the agent dies, however
/// it dies, the pipe closes and the shell sends the group SIGTERM. If
/// anything of the group, the provider or a process it left, still runs
/// [`TETHER_GRACE_SECS`] later (Codex with an approval open ignores
/// SIGTERM, and would hold its thread from every later client), the group
/// is killed. Being in the group, the shell keeps the group's id, and so
/// the provider's pid, from being reused while it waits.
///
/// Windows has no process groups to tether: [`Tether::new`] returns
/// `Unsupported`, and [`Family`]'s job is the tether there.
#[cfg(feature = "async")]
#[derive(Debug)]
pub struct Tether {
    inner: imp::Tether,
}

/// How long a tethered group has to finish once asked, before it is
/// killed.
pub const TETHER_GRACE_SECS: u32 = 5;

/// About how many bytes of arguments one command line can carry here:
/// Windows' 32,767 UTF-16 units, macOS's `ARG_MAX` (1 MiB), and Linux's
/// usual 2 MiB (a quarter of an 8 MiB stack, less the environment). A
/// caller that must not exceed it batches well below it; a test that must
/// exceed it sizes its input from it.
pub const COMMAND_LINE_BYTES: usize = if cfg!(windows) {
    32_767
} else if cfg!(target_os = "macos") {
    1024 * 1024
} else {
    2 * 1024 * 1024
};

#[cfg(feature = "async")]
impl Tether {
    /// Tethers the process group `leader` leads, which must not have been
    /// reaped.
    pub fn new(leader: &tokio::process::Child) -> io::Result<Tether> {
        imp::Tether::new(leader).map(|inner| Tether { inner })
    }

    /// The tether's own process, which a census of this process's
    /// descendants finds too.
    pub fn pid(&self) -> Option<Pid> {
        self.inner.pid()
    }

    /// Lets go once the leader has exited: whatever it left in its group
    /// is sent SIGTERM, and the shell is reaped.
    pub async fn release(self) {
        self.inner.release().await;
    }
}

/// One process found below another by [`descendants`]: its pid and its
/// start time, which together are its identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Descendant {
    pid: Pid,
    /// When it started, in the kernel's own unit.
    started: u64,
}

/// Every process descended from `root`, not `root` itself, read from the
/// kernel's process table (not `ps`, which macOS's sandbox won't run).
///
/// By the time a process has exited its orphans belong to init, so a
/// census of what it leaves must be taken while it still runs.
///
/// Empty where the table can't be read, which includes Windows, where a
/// [`Family`]'s job takes the census instead: this is the Unix census of
/// a process that isn't this one, which [`ProcessRef::kill_tree`] takes.
pub(crate) fn descendants(root: Pid) -> Vec<Descendant> {
    imp::descendants(root)
}

/// `pid`, and every process it descends from, nearest first. It ends at one
/// whose parent has gone, or at the first process of all. None where `pid`
/// names none, or one of them can't be read.
pub fn ancestors(pid: Pid) -> Option<Vec<Pid>> {
    imp::ancestors(pid)
}

/// SIGKILLs each of `census` that is still the process it was: a pid
/// reused since the census is never signalled. Does nothing on Windows,
/// where [`descendants`] finds nothing.
pub(crate) fn kill_descendants(census: &[Descendant]) {
    imp::kill_descendants(census);
}

/// A process pinned so its pid can't be reused under us.
///
/// Windows: an owned handle (`PROCESS_TERMINATE | SYNCHRONIZE |
/// QUERY_LIMITED_INFORMATION`, and `SUSPEND_RESUME` when granted). While
/// it is open the pid is not reused, so every act reaches the process it
/// was opened on, alive or exited.
///
/// Unix: the pid and the process's start time (Linux `/proc/<pid>/stat`,
/// macOS `proc_pidinfo`), checked before every act: once the process has
/// gone, the ref answers as for an exited process and never signals
/// whoever has the pid now. The check and the signal are two calls, so a
/// pid reused in the microseconds between them could still be reached;
/// pids are not reused that fast. iOS can't read another process's start
/// time, so [`ProcessRef::open`] is `Unsupported` there.
#[derive(Debug)]
pub struct ProcessRef {
    inner: imp::ProcessRef,
}

impl ProcessRef {
    /// Pins the process `pid` names now. `NotFound` when none does.
    pub fn open(pid: Pid) -> io::Result<ProcessRef> {
        imp::ProcessRef::open(pid).map(|inner| ProcessRef { inner })
    }

    /// Pins a child of this process, which must not have been reaped.
    #[cfg(feature = "async")]
    pub fn of_child(child: &tokio::process::Child) -> io::Result<ProcessRef> {
        imp::ProcessRef::of_child(child).map(|inner| ProcessRef { inner })
    }

    /// Pins a child of this process started with std, which must not have
    /// been reaped.
    pub fn of_std_child(child: &std::process::Child) -> io::Result<ProcessRef> {
        imp::ProcessRef::of_std_child(child).map(|inner| ProcessRef { inner })
    }

    pub fn pid(&self) -> Pid {
        self.inner.pid()
    }

    /// Whether the process still runs. False once it has exited, even
    /// before it is reaped.
    pub fn alive(&self) -> bool {
        self.inner.alive()
    }

    /// The program file the process runs, as the system names it
    /// (`QueryFullProcessImageNameW`, `/proc/<pid>/exe`, `proc_pidpath`),
    /// of the process pinned. Unix reads it by pid and answers `NotFound`
    /// when the pinned process has gone by the end of the read.
    pub fn image(&self) -> io::Result<PathBuf> {
        self.inner.image()
    }

    /// When the process started, on the wall clock: Windows' creation
    /// time; on Linux the start time `/proc` keeps, to the second the boot
    /// time is known to; on macOS to the microsecond.
    pub fn started(&self) -> io::Result<std::time::SystemTime> {
        self.inner.started()
    }

    /// Ends the process at once (SIGKILL, `TerminateProcess`). `Ok` when it
    /// has already exited.
    pub fn kill(&self) -> io::Result<()> {
        self.inner.kill()
    }

    /// Ends the process and the process group it leads ([`own_group`]) at
    /// once: SIGKILL to the group, then to the process, which may lead
    /// none. The group is reached while the process is pinned, running or
    /// exited but not yet reaped, which keeps the group's id from being
    /// reused. `Ok` when both have already gone. Windows has no process
    /// groups: the process alone, as [`ProcessRef::kill`].
    pub fn kill_group(&self) -> io::Result<()> {
        self.inner.kill_group()
    }

    /// Ends the process and everything below it at once: the process group
    /// it leads ([`ProcessRef::kill_group`]), which reaches what it started
    /// that has since been reparented away, and each process found below it
    /// now in the kernel's process table, which reaches what it started in
    /// groups of its own. A process that left both (a daemon a tool started in a
    /// session of its own, reparented away) escapes. One of the four ways a
    /// tree is ended (see the module's documentation): the one for a
    /// process that had nothing set up at its start. Windows has neither
    /// groups nor a census: the process alone, and what it started ends
    /// with the job it was born in ([`Family`], [`Tree`]). `Ok` when the
    /// process and its group have gone.
    pub fn kill_tree(&self) -> io::Result<()> {
        // Taken first: once the process is killed, what it started is no
        // longer below it.
        let below = descendants(self.pid());
        let killed = self.kill_group();
        kill_descendants(&below);
        killed
    }

    /// Resolves once the process has exited. Unix, which has no handle to
    /// wait on for a process that isn't our child, looks every 50 ms.
    #[cfg(feature = "async")]
    pub async fn exited(&self) -> io::Result<()> {
        self.inner.exited().await
    }

    /// Stops the process from running until [`ProcessRef::resume`]
    /// (SIGSTOP, `NtSuspendProcess`), as the test net freezes a host.
    /// `NotFound` once it has exited.
    pub fn suspend(&self) -> io::Result<()> {
        self.inner.suspend()
    }

    /// Lets a suspended process run again (SIGCONT, `NtResumeProcess`).
    pub fn resume(&self) -> io::Result<()> {
        self.inner.resume()
    }

    /// Asks the process to stop, as a polite stop does: SIGTERM, on which
    /// a program cleans up what it runs. `Ok` when it has already exited.
    /// Windows has no such ask of a process without a window (a console
    /// control event reaches every process on the console, most programs
    /// take it as "exit now", and a `.cmd` shim answers it with a
    /// question): `Unsupported` while it runs, and the caller stops the
    /// process its own way, closing an input it exits on.
    pub fn ask_to_stop(&self) -> io::Result<()> {
        self.inner.ask_to_stop()
    }

    /// Hangs up on the process and the process group it leads, as closing a
    /// terminal's window does: SIGHUP, which a shell passes to what it runs,
    /// then SIGCONT, so a stopped one hears it. `Ok` when both have already
    /// gone. Windows has no hangup: the process is ended, as
    /// [`ProcessRef::kill`].
    pub fn hang_up(&self) -> io::Result<()> {
        self.inner.hang_up()
    }

    /// Whether the process's group is the one in the foreground of its
    /// terminal, so it reads what is typed there: for a shell, that it runs
    /// no command. `None` without a terminal, and on Windows, whose
    /// consoles have no foreground.
    pub fn in_foreground(&self) -> Option<bool> {
        self.inner.in_foreground()
    }

    /// Waits, blocking, for a child of this process to exit, and reaps it:
    /// its exit code, or on Unix the negated signal that ended it. Call it
    /// from a thread of its own, once.
    ///
    /// Unix: `waitpid`, so the process must be this process's unreaped
    /// child: one it started, or one the image it exec'd from started.
    /// Windows: any process this refers to.
    pub fn reap(&self) -> io::Result<i32> {
        self.inner.reap()
    }

    /// What a successor this process starts needs to take this process
    /// over with [`ProcessRef::inherited`]. Windows: a duplicate of the
    /// handle, as a file to mark with [`set_inheritable`] around the
    /// successor's start and to name with [`raw_for_child`]; it is the
    /// handle that keeps the pid from being reused, so the successor
    /// never opens the process by pid. Unix: `None`, as a child stays the
    /// child of the image its parent execs into, and its pid can't be
    /// reused until that image reaps it.
    pub fn for_successor(&self) -> io::Result<Option<File>> {
        self.inner.for_successor()
    }

    /// Takes over the process `pid` that the process this one replaced
    /// handed over: on Windows through the handle it passed as `handle`
    /// (what its [`ProcessRef::for_successor`] gave, by [`raw_for_child`]),
    /// which must name `pid`; on Unix by pid, as the process is this
    /// process's child, and `handle` must be `None`. `InvalidInput` when
    /// what was passed doesn't fit.
    ///
    /// # Safety
    ///
    /// As [`file_from_inherited`], for `handle`.
    pub unsafe fn inherited(pid: Pid, handle: Option<u64>) -> io::Result<ProcessRef> {
        // SAFETY: the caller's promise, passed on.
        unsafe { imp::ProcessRef::inherited(pid, handle) }.map(|inner| ProcessRef { inner })
    }
}
