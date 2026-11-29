//! The authored script a fake provider plays: the `provider-script` crate,
//! here under the name the fakes and their tests know it by, with the one
//! step that needs this crate's process code.

pub use provider_script::*;

/// Start `sh -c command` in a session of its own and leave it running.
pub fn spawn_detached(command: &str) {
    let mut shell = std::process::Command::new("sh");
    shell
        .args(["-c", command])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::platform::own_session(&mut shell);
    if let Err(error) = shell.spawn() {
        eprintln!("spawn {command}: {error}");
    }
}
