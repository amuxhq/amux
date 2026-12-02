use std::process::{Command, Stdio};

pub(super) fn running_mentioning(text: &str) -> bool {
    Command::new("pgrep")
        .args(["-f", text])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("pgrep runs")
        .success()
}

pub(super) fn kill_mentioning(text: &str) {
    let _ = Command::new("pkill")
        .args(["-KILL", "-f", text])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
