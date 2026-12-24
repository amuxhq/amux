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

pub(in crate::process) fn set_apart(pid: Pid) -> io::Result<()> {
    let scope = format!("app-amuxagents-{pid}.scope");
    let pid = pid.to_string();
    // systemd before 253 knows no such policy for a scope, and does what
    // it asks for.
    move_to_scope(&scope, &pid, &["OOMPolicy", "s", "continue"])
        .or_else(|_| move_to_scope(&scope, &pid, &[]))
}

/// `policy` is one more property of the scope, its name, type and value, or
/// nothing.
fn move_to_scope(scope: &str, pid: &str, policy: &[&str]) -> io::Result<()> {
    let properties = if policy.is_empty() { "3" } else { "4" };
    let output = std::process::Command::new("busctl")
        .args(["--user", "--quiet", "call"])
        .args(["org.freedesktop.systemd1", "/org/freedesktop/systemd1"])
        .args(["org.freedesktop.systemd1.Manager", "StartTransientUnit"])
        .args(["ssa(sv)a(sa(sv))", scope, "fail"])
        // A slice of its own beside amux.service: however many agents run,
        // together they weigh what amux does.
        .args([properties, "PIDs", "au", "1", pid])
        .args(["Slice", "s", "app-amuxagents.slice"])
        // A scope that failed is forgotten, not kept to be read about.
        .args(["CollectMode", "s", "inactive-or-failed"])
        // One command killed for memory leaves the agent running.
        .args(policy)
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
