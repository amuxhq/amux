//! What an agent asks, drawn in the composer's place, and the keys the
//! terminal gives it: the arrows walk its answers and fields, a digit
//! answers, and its fields take what is typed and pasted.

use app_core::FieldId;
use crossterm::event::KeyCode;
use shot::seen::Seen;
use ui_state::AgentKey;
use wire::claude_ask::Body as Ask;
use wire::claude_tool_input::Of;
use wire::{
    ClaudePermissionAsk, ClaudeToolInput, Question, QuestionAsk, QuestionOption, ShellInput,
};

fn to_run(command: &str) -> ClaudePermissionAsk {
    ClaudePermissionAsk {
        tool_name: "Bash".to_owned(),
        input: Some(ClaudeToolInput {
            subject: command.to_owned(),
            of: Some(Of::Shell(ShellInput {
                description: "Clears the build".to_owned(),
            })),
        }),
        ..Default::default()
    }
}

fn question(options: &[&str]) -> Question {
    Question {
        header: "Database".to_owned(),
        question: "Which database should the tests use?".to_owned(),
        options: options
            .iter()
            .map(|label| QuestionOption {
                label: (*label).to_owned(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// A chat whose agent, at work, asks this; long enough ago that the ask has
/// the keys.
fn asking(ask: Ask) -> (Seen, AgentKey) {
    let (mut seen, agent) = Seen::in_a_chat();
    seen.here.say(&agent, "go on");
    seen.w.settle();
    seen.here.agent_asks(&agent, "one", ask);
    seen.w.advance(600);
    (seen, agent)
}

fn answered(seen: &Seen, agent: &AgentKey) -> bool {
    !seen.here.asked_of(agent).is_empty()
}

/// The line the walk is on.
fn walked(seen: &mut Seen) -> String {
    let text = seen.text();
    // Not the steps' tabs, whose arrows read the same.
    let line = text
        .lines()
        .find(|line| line.contains('›') && !line.contains("Message") && !line.contains('‹'));
    line.unwrap_or_else(|| panic!("nothing is walked to:\n{text}"))
        .to_owned()
}

#[test]
fn a_command_asked_for_draws_its_answers_and_the_way_to_refuse() {
    let (mut seen, _) = asking(Ask::Permission(to_run("rm -r build")));
    let text = seen.text();
    for words in ["Wants to run", "rm -r build", "1. Yes", "ctrl+x interrupt"] {
        assert!(text.contains(words), "{words:?}:\n{text}");
    }
    assert!(
        walked(&mut seen).contains("1. Yes"),
        "the likely answer is walked to"
    );
}

#[test]
fn the_arrows_walk_the_answers_and_enter_gives_the_one_walked_to() {
    let (mut seen, agent) = asking(Ask::Permission(to_run("rm -r build")));
    seen.code(KeyCode::Down);
    assert!(walked(&mut seen).contains("2."), "{}", seen.text());
    seen.code(KeyCode::Up);
    assert!(walked(&mut seen).contains("1."));
    assert!(!answered(&seen, &agent), "walking answers nothing");
    seen.code(KeyCode::Enter);
    assert!(answered(&seen, &agent));
    assert!(
        !seen.shows("Wants to run"),
        "the ask is gone:\n{}",
        seen.text()
    );
}

#[test]
fn esc_answers_nothing() {
    let (mut seen, agent) = asking(Ask::Permission(to_run("rm -r build")));
    seen.code(KeyCode::Esc);
    assert!(!answered(&seen, &agent));
}

#[test]
fn a_digit_gives_its_answer() {
    let (mut seen, agent) = asking(Ask::Permission(to_run("rm -r build")));
    seen.press('1');
    assert!(answered(&seen, &agent));
}

#[test]
fn an_ask_that_must_not_be_approved_by_a_stray_key_takes_no_digit_and_opens_on_a_refusal() {
    let mut ask = to_run("rm -rf ~");
    ask.default_to_no = true;
    let (mut seen, agent) = asking(Ask::Permission(ask));
    seen.press('1');
    assert!(!answered(&seen, &agent), "no digit answers it");
    assert!(walked(&mut seen).contains("No"), "{}", seen.text());
}

#[test]
fn a_long_command_is_cut_and_f_shows_it_whole() {
    let command: Vec<String> = (1..=20).map(|n| format!("echo step-{n}")).collect();
    let (mut seen, _) = asking(Ask::Permission(to_run(&command.join("\n"))));
    assert!(seen.shows("echo step-1"));
    assert!(!seen.shows("echo step-20"), "cut:\n{}", seen.text());
    seen.press('f');
    assert!(seen.shows("echo step-20"), "whole:\n{}", seen.text());
}

#[test]
fn a_question_is_answered_by_its_options_digit() {
    let ask = QuestionAsk {
        questions: vec![question(&["SQLite", "Postgres"])],
    };
    let (mut seen, agent) = asking(Ask::Question(ask));
    let text = seen.text();
    for words in ["Which database should the tests use?", "SQLite", "Postgres"] {
        assert!(text.contains(words), "{words:?}:\n{text}");
    }
    seen.press('2');
    assert!(answered(&seen, &agent), "{}", seen.text());
}

#[test]
fn a_secret_answer_pasted_shows_as_bullets() {
    let mut secret = question(&[]);
    secret.question = "The staging password?".to_owned();
    secret.allow_other = true;
    secret.secret = true;
    let ask = QuestionAsk {
        questions: vec![secret],
    };
    let (mut seen, _) = asking(Ask::Question(ask));
    seen.paste("hunter2");
    let text = seen.text();
    assert!(!text.contains("hunter2"), "{text}");
    assert!(text.contains("•••••••"), "{text}");
}

#[test]
fn ctrl_c_in_an_asks_field_clears_that_field_and_never_the_draft() {
    let (mut seen, agent) = Seen::in_a_chat();
    seen.typed("half a thought");
    seen.here.say(&agent, "go on");
    seen.w.settle();
    let mut other = question(&["SQLite"]);
    other.allow_other = true;
    let ask = QuestionAsk {
        questions: vec![other],
    };
    seen.here.agent_asks(&agent, "one", Ask::Question(ask));
    seen.w.advance(600);
    let text = seen.text();
    assert!(
        text.contains("half a thought"),
        "it stays in sight:\n{text}"
    );
    assert!(text.contains("SQLite"), "{text}");
    assert!(text.contains("tab answer"), "{text}");
    seen.code(KeyCode::Tab);
    seen.press('2');
    seen.paste("MariaDB");
    assert!(
        seen.shows("MariaDB"),
        "the paste went to the ask's field:\n{}",
        seen.text()
    );
    seen.ctrl('c');
    assert!(!seen.shows("MariaDB"), "{}", seen.text());
    let chat = seen.chat().expect("in the chat");
    assert_eq!(
        seen.app.written(&FieldId::Message(chat)).text,
        "half a thought"
    );
}

#[test]
fn a_long_questions_way_out_and_keys_stay_on_a_short_screen() {
    let options: Vec<String> = (1..=9).map(|n| format!("Choice number {n}")).collect();
    let options: Vec<&str> = options.iter().map(String::as_str).collect();
    let mut long = question(&options);
    long.question = "Which of these? ".repeat(30);
    let ask = QuestionAsk {
        questions: vec![long],
    };
    let (mut seen, _) = asking(Ask::Question(ask));
    seen.resize(80, 18);
    let text = seen.text();
    assert!(text.contains("fix-login"), "the header stays:\n{text}");
    assert!(text.contains("ctrl+x interrupt"), "the keys stay:\n{text}");
    for _ in 1..9 {
        seen.code(KeyCode::Down);
    }
    assert!(
        walked(&mut seen).contains("Choice number 9"),
        "the walk stays in sight:\n{}",
        seen.text()
    );
    assert!(seen.shows("ctrl+x interrupt"));
}

#[test]
fn each_step_of_a_question_starts_on_its_first_option() {
    let mut second = question(&["Unit", "Integration", "Every suite"]);
    second.header = "Tests".to_owned();
    second.question = "Which tests should run?".to_owned();
    let ask = QuestionAsk {
        questions: vec![question(&["SQLite", "Postgres", "Either one"]), second],
    };
    let (mut seen, _) = asking(Ask::Question(ask));
    for _ in 0..6 {
        if walked(&mut seen).contains("Either one") {
            break;
        }
        seen.code(KeyCode::Down);
    }
    assert!(walked(&mut seen).contains("Either one"), "{}", seen.text());
    seen.code(KeyCode::Enter);
    assert!(seen.shows("Which tests should run?"), "{}", seen.text());
    assert!(walked(&mut seen).contains("Unit"), "{}", seen.text());
}
