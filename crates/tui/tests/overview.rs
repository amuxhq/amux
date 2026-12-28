//! What an agent runs in the background, in the overview beside its chat, and
//! stopping one of them from there.

use crossterm::event::KeyCode;
use shot::seen::Seen;
use ui_state::AgentKey;
use wire::claude_ask::Body as Ask;
use wire::claude_input::Of;
use wire::{AgentCapabilities, BackgroundJob, BackgroundJobs, ClaudePermissionAsk, Snapshot};

fn job(key: &str, command: &str) -> BackgroundJob {
    BackgroundJob {
        key: key.to_owned(),
        command: command.to_owned(),
        started_at_ms: 1,
        ..Default::default()
    }
}

fn runs(seen: &mut Seen, agent: &AgentKey, jobs: Vec<BackgroundJob>) {
    let stands = Snapshot {
        jobs: Some(BackgroundJobs { known: true, jobs }),
        capabilities: Some(Box::new(AgentCapabilities::claude())),
        ..Default::default()
    };
    seen.here.agent_stands(agent, &stands);
    seen.w.settle();
}

fn stop(key: &str) -> Of {
    Of::StopJob(wire::StopJob {
        key: key.to_owned(),
    })
}

#[test]
fn a_background_job_is_stopped_from_the_overview() {
    let (mut seen, agent) = Seen::in_a_chat();
    let jobs = || vec![job("a", "just watch"), job("b", "just serve")];
    runs(&mut seen, &agent, jobs());
    seen.ctrl('o');
    assert!(seen.shows("x stop"), "{}", seen.text());
    seen.code(KeyCode::Down);
    seen.press('x');
    assert!(seen.shows("Stop just serve?"), "{}", seen.text());
    seen.code(KeyCode::Esc);
    assert!(!seen.shows("Stop just serve?"), "{}", seen.text());
    assert_eq!(seen.here.asked_of(&agent), []);
    seen.press('x');
    seen.code(KeyCode::Enter);
    assert_eq!(seen.here.asked_of(&agent), [stop("b")]);

    let stopping = BackgroundJob {
        stopping: true,
        ..job("b", "just serve")
    };
    let refused = BackgroundJob {
        stop_error: "it is busy".to_owned(),
        ..job("a", "just watch")
    };
    runs(&mut seen, &agent, vec![refused, stopping]);
    let text = seen.text();
    assert!(text.contains("just serve · Stopping…"), "{text}");
    assert!(text.contains("it is busy"), "{text}");
    seen.click_on("[Stop]");
    assert!(seen.shows("Stop just watch?"), "{}", seen.text());
    seen.code(KeyCode::Enter);
    assert_eq!(seen.here.asked_of(&agent), [stop("b"), stop("a")]);
}

/// The question stands where what the agent asks would be: Enter answers what
/// is in sight.
#[test]
fn enter_stops_a_job_and_allows_nothing_the_agent_asks() {
    let (mut seen, agent) = Seen::in_a_chat();
    seen.here.say(&agent, "go on");
    seen.w.settle();
    runs(&mut seen, &agent, vec![job("a", "just watch")]);
    seen.ctrl('o');
    seen.code(KeyCode::Esc);
    let asks = ClaudePermissionAsk {
        tool_name: "Bash".to_owned(),
        ..Default::default()
    };
    seen.here.agent_asks(&agent, "one", Ask::Permission(asks));
    seen.w.advance(600);
    seen.click_on("[Stop]");
    assert!(seen.shows("Stop just watch?"), "{}", seen.text());
    seen.code(KeyCode::Enter);
    assert_eq!(seen.here.asked_of(&agent), [stop("a")]);
}
