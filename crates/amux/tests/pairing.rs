//! `amux pair` showing a code, as a server set up by a script runs it: with
//! a secret of the person's own the code is the same one every time, and
//! without one it is new each time.

use std::process::Stdio;

use support::desk::{Desk, LONG_GRACE_SECS, say};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::Child;

use crate::support;

/// Starts `amux pair --link` and returns it with the link of its code.
async fn show(desk: &Desk, args: &[&str]) -> (Child, String) {
    let args = [&["pair", "--link"], args].concat();
    let mut child = desk
        .command(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("amux pair starts");
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    let link = tokio::time::timeout(support::PATIENCE, async {
        loop {
            let line = out.next_line().await.unwrap();
            let line = line.expect("amux pair ended before it showed a link");
            if let Some(link) = line.strip_prefix("Pairing link: ") {
                return link.to_owned();
            }
        }
    })
    .await
    .expect("amux pair shows a link");
    (child, link)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_file_keeps_the_code_the_same_and_without_one_each_is_new() {
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        Vec::new(),
    );
    desk.run(&["server", "start"]).await;

    // Two codes can be on show at once, each a secret of its own.
    let (mut one, first) = show(&desk, &[]).await;
    let (mut two, second) = show(&desk, &[]).await;
    assert_ne!(
        node::parse_pair_link(&first).unwrap().secret,
        node::parse_pair_link(&second).unwrap().secret
    );
    one.kill().await.unwrap();
    two.kill().await.unwrap();

    let secrets = tempfile::tempdir().unwrap();
    let file = secrets.path().join("secret");
    let path = file.to_str().unwrap();
    std::fs::write(&file, format!("{}\n", "5a".repeat(32))).unwrap();
    for run in ["first", "second"] {
        let (mut child, link) = show(&desk, &["--secret-file", path]).await;
        assert_eq!(node::parse_pair_link(&link).unwrap().secret, [0x5a; 32]);
        child.kill().await.unwrap();
        say(format!("the {run} run's code holds the file's secret"));
    }

    // A short secret could be guessed, so it is refused, saying what one is.
    std::fs::write(&file, "123456\n").unwrap();
    let refused = desk.amux(&["pair", "--secret-file", path]).await;
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("does not hold 64 hex digits"), "{said}");

    desk.run(&["server", "stop"]).await;
}
