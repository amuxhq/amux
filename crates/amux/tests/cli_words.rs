//! What the CLI says when the daemon refuses: a person reads plain words,
//! never a refusal's wire name, and a failure the far side caused is never
//! blamed on this host's own daemon.

use provider_fakes::Step;
use support::desk::{Desk, LONG_GRACE_SECS, say};
use support::{created_id, line_of, until};

use crate::support;

fn desk(steps: Vec<Step>) -> Desk {
    Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        steps,
    )
}

/// `amux send` to an agent that has been settled says so in a sentence, not
/// the refusal's name. QA: the CLI printed "worker did not take it: exited".
#[tokio::test(flavor = "multi_thread")]
async fn a_send_to_a_settled_agent_is_refused_in_plain_words() {
    let desk = desk(vec![
        Step::Text {
            chunks: vec!["done".to_owned()],
        },
        Step::TurnEnd,
    ]);
    desk.run(&["server", "start"]).await;
    let work = desk.work.to_string_lossy().into_owned();
    let created = desk
        .run(&[
            "new", "claude", "--name", "worker", "--cwd", &work, "--prompt", "start",
        ])
        .await;
    created_id(&created);
    desk.run(&["settle", "worker"]).await;
    until("worker to settle", || {
        let desk = &desk;
        async move {
            let listing = desk.run(&["ls"]).await;
            line_of(&listing, "worker")
                .contains("settled")
                .then_some(())
                .ok_or(listing)
        }
    })
    .await
    .unwrap();

    let refused = desk.amux(&["send", "worker", "one more thing"]).await;
    let said = String::from_utf8_lossy(&refused.stderr);
    say(format!("$ amux send worker one more thing\n  {said}"));
    assert!(
        !refused.status.success(),
        "the send to a settled agent failed"
    );
    let reason = said.trim_end().rsplit(": ").next().unwrap_or_default();
    assert!(
        reason.contains(' '),
        "the refusal ends in a bare refusal name, not a sentence: {said}"
    );
}

/// `amux pair <address>` to an address where no amux listens says the
/// other host could not be reached; this host's daemon answered and is
/// still there. QA: pairing to a wrong address said "the amux daemon went
/// away".
#[tokio::test(flavor = "multi_thread")]
async fn pairing_to_an_address_nobody_answers_does_not_blame_this_hosts_daemon() {
    let desk = desk(Vec::new());
    desk.run(&["server", "start"]).await;
    let output = desk.amux(&["pair", "127.0.0.1:9"]).await;
    let said = String::from_utf8_lossy(&output.stderr);
    say(format!("$ amux pair 127.0.0.1:9\n  {said}"));
    assert!(!output.status.success(), "pairing with nobody failed");
    assert!(
        said.contains("127.0.0.1:9 isn’t answering."),
        "the far address's silence is blamed on something else: {said}"
    );
    assert!(
        desk.daemon_running(),
        "this host's daemon is still running after the failed pairing"
    );
}

/// `amux status | head -1`: whatever reads the output stops before the end.
/// The command still finishes and its exit code still answers, where a
/// failed write used to abort it and leave a crash report.
#[tokio::test(flavor = "multi_thread")]
async fn a_reader_that_stops_early_does_not_crash_the_command() {
    let desk = desk(Vec::new());
    for (args, code) in [(&["status"][..], 3), (&["config", "path"], 0)] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = desk
            .command(args)
            .stdout(writer)
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
            .wait_with_output()
            .await
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "amux {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// On Windows, where the terminal client is not built, `amux` with no
/// command and `amux attach` say so in a sentence and fail, with nothing
/// started.
#[cfg(windows)] // Windows only by nature: the one OS the terminal client is not built for
#[tokio::test(flavor = "multi_thread")]
async fn the_terminal_app_is_refused_in_plain_words_on_windows() {
    let desk = desk(Vec::new());
    for args in [&[][..], &["attach", "scout"]] {
        let refused = desk.amux(args).await;
        let said = String::from_utf8_lossy(&refused.stderr);
        say(format!("$ amux {}\n  {said}", args.join(" ")));
        assert!(!refused.status.success(), "amux {args:?} succeeded: {said}");
        assert!(
            said.contains("not available on Windows") && said.contains("`amux help`"),
            "amux {args:?} said: {said}"
        );
    }
    assert!(!desk.daemon_running(), "the refusal started amux");
}
