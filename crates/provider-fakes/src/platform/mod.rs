//! What the fakes ask of the operating system and nothing else does: the
//! session a scripted tool shell leads.

/// Readies `cmd` to lead a session of its own, as Claude's and Codex's
/// tool shells do, so a kill of its starter's process group misses it.
/// Unix: `setsid`. Windows: nothing; what a tool shell starts there stays
/// in its starter's job, as Claude's and Codex's own shells do.
#[cfg(unix)]
pub fn own_session(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt as _;
    // SAFETY: setsid is async-signal-safe and touches nothing shared.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(windows)]
pub fn own_session(_cmd: &mut std::process::Command) {}
