//! Keeping what amux runs for others from taking amux with it, on Linux.

use std::io;
use std::os::unix::process::CommandExt as _;
use std::process::Stdio;

use crate::Pid;

pub(in crate::process) fn give_way(cmd: &mut std::process::Command) {
    // SAFETY: bare system calls on constants. A failure leaves the child as
    // its starter is, which is no reason not to start it.
    unsafe {
        cmd.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            // Raising one's own score needs no privilege. The kernel kills
            // by size and score: a build goes before amux or the desktop.
            let score = libc::open(
                c"/proc/self/oom_score_adj".as_ptr(),
                libc::O_WRONLY | libc::O_CLOEXEC,
            );
            if score >= 0 {
                let raised = b"500";
                libc::write(score, raised.as_ptr().cast(), raised.len());
                libc::close(score);
            }
            Ok(())
        });
    }
}

/// Whether this process was started to give way, or by something that was.
pub(in crate::process) fn gives_way() -> bool {
    // SAFETY: a system call on constants. An error is -1, no lowered value.
    unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) > 0 }
}

pub(in crate::process) fn stay_in_memory() -> io::Result<()> {
    // As each is first used: most of what is mapped, such as a thread's
    // stack, never is.
    let how = libc::MCL_CURRENT | libc::MCL_FUTURE | libc::MCL_ONFAULT;
    // SAFETY: a system call on constants.
    match unsafe { libc::mlockall(how) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

pub(in crate::process) fn set_apart(pid: Pid) -> io::Result<()> {
    let output = std::process::Command::new("busctl")
        .args(["--user", "--quiet", "call"])
        .args(["org.freedesktop.systemd1", "/org/freedesktop/systemd1"])
        .args(["org.freedesktop.systemd1.Manager", "StartTransientUnit"])
        .arg("ssa(sv)a(sa(sv))")
        .args([&format!("app-amuxagents-{pid}.scope"), "fail"])
        .args(["5", "PIDs", "au", "1", &pid.to_string()])
        .args(["Slice", "s", "app-amuxagents.slice"])
        // The usual weight, but named: systemd shares the processor out by
        // group only where some unit asks it to. The slice then weighs what
        // amux.service beside it does, however many agents run in it.
        .args(["CPUWeight", "t", "100"])
        // One command killed for memory leaves the agent running. systemd
        // before 253 has no such policy for a scope and refuses the call,
        // which is wanted: it would kill all of a scope that lost one
        // process, and amux.service, where the provider then stays, has
        // the policy.
        .args(["OOMPolicy", "s", "continue"])
        // A scope that failed is forgotten, not kept to be read about.
        .args(["CollectMode", "s", "inactive-or-failed"])
        .arg("0")
        .stdin(Stdio::null())
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(io::Error::other(
        String::from_utf8_lossy(&output.stderr).trim().to_owned(),
    ))
}
