//! `amux sandbox` and `amux new --sandbox`: what is refused before anything
//! is started, in words that say what to do.

use support::desk::{Desk, LONG_GRACE_SECS, say};

use crate::support;

async fn refused(desk: &Desk, args: &[&str]) -> String {
    let output = desk.amux(args).await;
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    say(format!("$ amux {}\n  {said}", args.join(" ")));
    assert!(!output.status.success(), "{args:?} was not refused");
    said
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_that_cannot_be_is_refused_before_anything_starts() {
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        Vec::new(),
    );
    desk.run(&["server", "start"]).await;
    let work = desk.work.to_string_lossy().into_owned();
    let new = |agent: &'static str| {
        let work = work.clone();
        let desk = &desk;
        async move {
            let args = ["new", agent, "--sandbox", "--cwd", &work, "--prompt", "fix"];
            refused(desk, &args).await
        }
    };

    let said = new("opencode").await;
    assert!(said.contains("sandboxes run Claude and Codex"), "{said}");

    let git = |args: &[&str]| {
        let git = std::process::Command::new("git")
            .args(args)
            .current_dir(&desk.work)
            .status();
        assert!(git.unwrap().success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    let nowhere = "origin a sandbox can clone";
    let said = new("claude").await;
    assert!(said.contains(nowhere), "no origin: {said}");
    git(&["remote", "add", "origin", "/srv/shop.git"]);
    let said = new("claude").await;
    assert!(said.contains(nowhere), "an origin on this disk: {said}");

    let said = refused(&desk, &["sandbox", "connect", "nova"]).await;
    assert!(said.contains("nova is not boat, sprites or e2b"), "{said}");
    assert_eq!(desk.run(&["ls"]).await, "No agents.\n");
}
