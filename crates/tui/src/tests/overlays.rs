use super::*;

// --- keys and pastes go to the field or overlay that is open -----------------

pub(super) fn screen_of(view: &mut ChatView, state: &SessionState, at: i64) -> String {
    let (buffer, _) = draw(view, state, at, 120, 60, theme());
    text(&buffer)
}

/// Esc reaches the box's way out; Tab opens the note it carries.
fn deny_with_note(view: &mut ChatView, state: &SessionState) {
    view.key(state, key(KeyCode::Esc), theme());
    view.key(state, key(KeyCode::Tab), theme());
}

pub(super) fn multi_question() -> (SessionState, i64) {
    fixtures::frame_where(
        Kind::Claude,
        "recorded_question_every_shape",
        |state| matches!(ask_card(state).map(|card| card.body), Some(AskBody::Question(questions)) if questions.len() > 1),
    )
}

pub(super) fn form() -> (SessionState, i64) {
    fixtures::frame_where(Kind::Claude, "recorded_elicitation_accepted", |state| {
        matches!(
            ask_card(state).map(|card| card.body),
            Some(AskBody::Form { .. })
        )
    })
}

#[test]
fn a_note_answered_does_not_keep_ctrl_c_from_the_composer() {
    for note in ["use cargo clean", ""] {
        let (asking, at) = fixtures::Named::ClaudePermissionAsk.state();
        let mut view = ChatView::new(b"agent".to_vec(), at);
        deny_with_note(&mut view, &asking);
        typed(&mut view, &asking, note);
        let effects = view.key(&asking, key(KeyCode::Enter), theme());
        let [ChatEffect::Answer(input)] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        // While the answer goes out the card has no field.
        let mut sending = asking.clone();
        sending.update(Msg::Send(input.clone()));
        assert_eq!(ask_card(&sending).unwrap().state, CardState::Sending);
        assert!(!view.field_text(&sending), "note {note:?}: sending");
        // The ask is answered and gone: Ctrl+C is the composer's again.
        let answered = chat(replies(1, 3));
        assert!(
            !view.field_text(&answered),
            "note {note:?}: nothing to clear"
        );
        typed(&mut view, &answered, "draft");
        assert!(view.field_text(&answered));
        assert!(view.kill_field(&answered));
        assert!(view.editor.is_empty());
        assert!(!view.field_text(&answered));
    }
}

#[test]
fn ctrl_c_in_an_ask_field_clears_that_field_and_never_the_draft() {
    let draft = |view: &mut ChatView| view.editor.set("hidden draft", vec![]);
    let kept = |view: &ChatView| assert_eq!(view.editor.text(), "hidden draft");

    // A denial's note.
    let (state, at) = fixtures::Named::ClaudePermissionAsk.state();
    let mut view = ChatView::new(b"agent".to_vec(), at);
    draft(&mut view);
    deny_with_note(&mut view, &state);
    assert!(
        !view.field_text(&state),
        "an empty note has nothing to clear"
    );
    assert!(!view.kill_field(&state));
    kept(&view);
    typed(&mut view, &state, "no");
    assert!(view.field_text(&state));
    assert!(view.kill_field(&state));
    kept(&view);
    let screen = screen_of(&mut view, &state, at);
    assert!(
        screen.contains("› 5. No") && !screen.contains("No: no"),
        "{screen}"
    );

    // "Something else…".
    let (state, at) = multi_question();
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    let mut view = ChatView::new(b"agent".to_vec(), at);
    draft(&mut view);
    for _ in 0..questions[0].options.len() {
        view.key(&state, key(KeyCode::Down), theme());
    }
    view.key(&state, key(KeyCode::Enter), theme());
    typed(&mut view, &state, "fish");
    assert!(view.field_text(&state));
    assert!(view.kill_field(&state));
    kept(&view);
    assert!(!view.kill_field(&state));
    kept(&view);

    // A form field.
    let (state, at) = form();
    let mut view = ChatView::new(b"agent".to_vec(), at);
    draft(&mut view);
    typed(&mut view, &state, "ada/amux");
    assert!(view.field_text(&state));
    assert!(view.kill_field(&state));
    kept(&view);
    assert!(!view.field_text(&state));
    assert!(!view.kill_field(&state));
    kept(&view);
}

#[test]
fn a_paste_goes_to_the_field_with_the_keys() {
    // The composer, when it has them.
    let idle = chat(replies(1, 3));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    view.paste_text(&idle, "hello");
    assert_eq!(view.editor.text(), "hello");

    // A review comment.
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    open_review(&mut view);
    view.key(&idle, key(KeyCode::Char('c')), theme());
    view.paste_text(&idle, "why this?");
    let saved = view.key(&idle, key(KeyCode::Enter), theme());
    assert_eq!(put_words(&saved), "why this?");
    assert!(view.editor.is_empty(), "the composer is left alone");

    // A denial's note; on the menu there is nothing to paste into.
    let (state, at) = fixtures::Named::ClaudePermissionAsk.state();
    let mut view = ChatView::new(b"agent".to_vec(), at);
    view.paste_text(&state, "ignored");
    deny_with_note(&mut view, &state);
    view.paste_text(&state, "because");
    assert!(view.editor.is_empty());
    let screen = screen_of(&mut view, &state, at);
    assert!(screen.contains("No: because"), "{screen}");

    // "Something else", once Enter has opened it.
    let (state, at) = multi_question();
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    let mut view = ChatView::new(b"agent".to_vec(), at);
    for _ in 0..questions[0].options.len() {
        view.key(&state, key(KeyCode::Down), theme());
    }
    view.key(&state, key(KeyCode::Enter), theme());
    view.paste_text(&state, "fish");
    view.paste_text(&state, " soup");
    assert!(view.editor.is_empty());
    let screen = screen_of(&mut view, &state, at);
    assert!(screen.contains("Something else: fish soup"), "{screen}");

    // A form field.
    let (state, at) = form();
    let mut view = ChatView::new(b"agent".to_vec(), at);
    view.paste_text(&state, "ada/amux");
    assert!(view.editor.is_empty());
    let screen = screen_of(&mut view, &state, at);
    assert!(screen.contains("› ada/amux"), "{screen}");
}

#[test]
fn a_paste_into_a_secret_answer_shows_as_bullets() {
    let token = ui_view::QuestionView {
        header_runs: Vec::new(),
        question_runs: Vec::new(),
        header: "Token".into(),
        question: "Paste the deploy token".into(),
        multi_select: false,
        options: vec![],
        allow_other: true,
        secret: true,
    };
    let card = ui_view::AskCard {
        kind: Kind::Claude,
        key: "ask".into(),
        item_key: "k".into(),
        position: 1,
        count: 1,
        body: AskBody::Question(vec![token]),
        choices: vec![],
        reply_instead: false,
        stops_turn: true,
        default_to_no: false,
        state: CardState::Open,
    };
    let mut ask = crate::chat::ask::AskUi::default();
    ask.sync(&card);
    ask.paste_box_note(&card, "s3cret");
    let lines = ask.box_lines(&card, 100, theme());
    let screen: Vec<String> = lines
        .lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();
    let screen = screen.join("\n");
    assert!(screen.contains("› ••••••"), "{screen}");
    assert!(!screen.contains("s3cret"), "{screen}");
}

#[test]
fn a_paste_in_the_fleet_types_into_the_rename_field() {
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    inventory(&mut fleet, agent_row(b"p", "planner", Phase::Idle, None));
    let mut view = crate::home::Home::default();
    view.paste("ignored");
    view.key(&fleet, key(KeyCode::Char('r')));
    view.key(&fleet, ctrl('u'));
    view.paste("lead\r");
    view.paste("er");
    let effects = view.key(&fleet, key(KeyCode::Enter));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Rename { name, .. }] if name == "leader"),
        "{effects:?}"
    );
}

#[test]
fn q_and_question_mark_reach_an_open_fleet_overlay_first() {
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    // Working, so `x` asks before settling it.
    inventory(&mut fleet, agent_row(b"p", "planner", Phase::Working, None));
    let mut view = crate::home::Home::default();
    let q = key(KeyCode::Char('q'));
    let help = key(KeyCode::Char('?'));
    assert_eq!(view.key(&fleet, help), vec![FleetEffect::Help]);

    // The devices window: q closes it, having looked at what was new, and
    // the next q quits.
    let look = FleetEffect::AddOverSsh(crate::add_machine::AddAct::Look);
    assert_eq!(view.key(&fleet, key(KeyCode::Char('h'))), vec![look]);
    assert!(fleet_screen(&mut view, &fleet).contains("studio"));
    assert_eq!(view.key(&fleet, q), vec![FleetEffect::DevicesSeen]);
    assert_eq!(view.key(&fleet, q), vec![FleetEffect::Quit]);

    // New and confirm keep their overlay.
    for opens in ['n', 'x'] {
        view.key(&fleet, key(KeyCode::Char(opens)));
        assert_eq!(view.key(&fleet, q), vec![], "{opens}");
        assert_eq!(view.key(&fleet, help), vec![], "{opens}");
        view.key(&fleet, key(KeyCode::Esc));
    }

    // Rename types both, even into an empty field. "q?" is no name, so
    // Enter keeps the field and says why; without the "?" it saves.
    view.key(&fleet, key(KeyCode::Char('r')));
    view.key(&fleet, ctrl('u'));
    assert_eq!(view.key(&fleet, q), vec![]);
    assert_eq!(view.key(&fleet, help), vec![]);
    assert_eq!(view.key(&fleet, key(KeyCode::Enter)), vec![]);
    assert!(fleet_screen(&mut view, &fleet).contains("a-z, 0-9 and hyphens"));
    view.key(&fleet, key(KeyCode::Backspace));
    let effects = view.key(&fleet, key(KeyCode::Enter));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Rename { name, .. }] if name == "q"),
        "{effects:?}"
    );
}

#[test]
fn left_on_a_later_question_and_the_review_goes_back() {
    let (state, at) = multi_question();
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    let mut view = ChatView::new(b"agent".to_vec(), at);
    let asks = |view: &mut ChatView, question: &str| {
        let screen = screen_of(view, &state, at);
        assert!(screen.contains(question), "{question}\n{screen}");
    };
    if questions[0].multi_select {
        view.key(&state, key(KeyCode::Char(' ')), theme());
    }
    view.key(&state, key(KeyCode::Enter), theme());
    asks(&mut view, &questions[1].question);
    view.key(&state, key(KeyCode::Left), theme());
    asks(&mut view, &questions[0].question);

    for question in &questions {
        if question.multi_select {
            view.key(&state, key(KeyCode::Char(' ')), theme());
        }
        view.key(&state, key(KeyCode::Enter), theme());
    }
    asks(&mut view, "Send answers");
    view.key(&state, key(KeyCode::Left), theme());
    let screen = screen_of(&mut view, &state, at);
    assert!(!screen.contains("Send answers"), "{screen}");
    asks(&mut view, &questions[questions.len() - 1].question);
}

// --- focus on home's controls --------------------------------------------------

/// Focus on "+ New Agent" or a section heading carries the same › marker as
/// a focused agent row, so a keyboard user can see where Enter will land:
/// on a control it starts an agent or folds a section.
#[test]
fn a_focused_control_on_home_carries_the_agent_rows_marker() {
    let fleet = home_fleet();
    let mut home = new_home();
    home_screen(&mut home, &fleet, theme());
    let focused = |screen: &str, words: &str| -> String {
        screen
            .lines()
            .find(|line| line.contains(words))
            .unwrap_or_else(|| panic!("no {words} on\n{screen}"))
            .to_owned()
    };
    home.key(&fleet, key(KeyCode::Home));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("enter start"),
        "Home puts the keys on + New Agent: {screen}"
    );
    let new_agent = focused(&screen, "New Agent");
    home.key(&fleet, key(KeyCode::Down));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("enter hide"),
        "Down from + New Agent lands on the first heading: {screen}"
    );
    let heading = focused(&screen, "Needs you");
    assert!(
        new_agent.contains('›') && heading.contains('›'),
        "a focused control has no marker: {new_agent:?} and {heading:?}"
    );
}

/// A background job the provider can stop alone: `x` on its row in the
/// side pane asks first, naming it, and Stop sends the stop for its key. A
/// stop sent reads "Stopping…" on the row; a refused one shows the
/// provider's words.
#[test]
fn a_job_is_stopped_from_the_pane_behind_a_confirm_card() {
    let job = |key: &str, command: &str, stopping: bool, stop_error: &str| wire::BackgroundJob {
        item_key: format!("k-{key}"),
        command: command.into(),
        key: key.into(),
        stopping,
        stop_error: stop_error.into(),
        ..Default::default()
    };
    let shown = |jobs: Vec<wire::BackgroundJob>| {
        let jobs = wire::BackgroundJobs { known: true, jobs };
        let body = wire::ClaudeSnapshot::default().encode_to_vec();
        let mut state = chat(replies(1, 2));
        state.update(jobs_snapshot(Phase::Idle, body, jobs));
        let mut view = ChatView::new(b"agent".to_vec(), 0);
        view.open_pane();
        let _ = draw(&mut view, &state, 60_000, 140, 40, theme());
        (state, view)
    };
    let (state, mut view) = shown(vec![job("b1", "cargo test", false, "")]);
    assert_eq!(view.key(&state, key(KeyCode::Char('x')), theme()), vec![]);
    let (buffer, _) = draw(&mut view, &state, 60_000, 140, 40, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("Stop cargo test? The agent keeps running."),
        "{screen}"
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert!(
        format!("{effects:?}").contains("StopJob") && format!("{effects:?}").contains("b1"),
        "{effects:?}"
    );

    let (state, mut view) = shown(vec![
        job("b1", "cargo test", true, ""),
        job("b2", "npm run dev", false, "Task b2 is not running"),
    ]);
    let (buffer, _) = draw(&mut view, &state, 60_000, 140, 40, theme());
    let screen = text(&buffer);
    assert!(screen.contains("Stopping…"), "{screen}");
    assert!(screen.contains("Task b2 is not running"), "{screen}");
}

/// While the box asks about a run's newest step, the steps before it keep
/// their line in the feed: the box shows the step it asks about, and the
/// line says what the rest of the run did.
#[test]
fn an_asked_steps_run_keeps_its_line_above_the_box() {
    let (state, at) =
        crate::fixtures::frame_where(Kind::Codex, "recorded_approval_scopes", |state| {
            ui_view::ask_card(state).is_some_and(|card| {
                ui_view::feed(state, &ui_view::FoldState::default())
                    .rows
                    .into_iter()
                    .find(|row| row.id == card.item_key)
                    .is_some_and(|row| {
                        matches!(row.placement, ui_view::Placement::Under { open: false, .. })
                    })
            })
        });
    let mut view = ChatView::new(b"agent".to_vec(), at);
    let screen = screen_of(&mut view, &state, at);
    let box_top = screen
        .lines()
        .position(|line| line.trim_start().starts_with('╭'))
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(
        screen
            .lines()
            .take(box_top)
            .any(|line| line.trim_start().starts_with("▸ ")),
        "{screen}"
    );
}

/// The pinned prompt is drawn over the feed's first two lines, so it never
/// takes a steer's or a turn line's place there: at the bottom of a chat of
/// short folded turns, every height shows each landmark the feed holds.
#[test]
fn the_pinned_prompt_never_hides_a_steer_or_a_turns_line() {
    use wire::TurnOutcome as O;
    let mut failed = Turned::new(1, vec![prompt_item(1, "Publish the notes.")], O::Failed);
    failed.detail = "Invalid API key";
    failed.answer.clear();
    let mut steered = Turned::new(
        2,
        vec![
            prompt_item(2, "Draft the release notes."),
            prompt_item(3, "Mention the store reset too."),
            item(4, None),
        ],
        O::Completed,
    );
    steered.steers = vec![3];
    let mut last = vec![prompt_item(5, "Start the nightly build.")];
    last.extend(replies(6, 6));
    let state = turned_chat(vec![failed, steered, Turned::new(3, last, O::Completed)]);
    // The feed's lines: under the blank line, the header and a blank line,
    // down to the composer's box.
    let feed_of = |height: u16| {
        let mut view = ChatView::new(b"agent".to_vec(), 0);
        let screen = text(&draw(&mut view, &state, 0, W, height, theme()).0);
        let lines: Vec<String> = screen.lines().map(str::to_owned).collect();
        let composer = lines
            .iter()
            .position(|line| line.contains('╭'))
            .expect(&screen);
        lines[3..composer].to_vec()
    };
    let whole = feed_of(60);
    assert!(whole.iter().any(|line| line.contains("Publish the notes.")));
    for height in 12..40 {
        let feed = feed_of(height);
        let held = &whole[whole.len() - feed.len()..];
        for landmark in [
            "Failed after",
            "Invalid API key",
            "Mention the store reset too.",
            "Worked for",
        ] {
            let count = |lines: &[String]| lines.iter().filter(|l| l.contains(landmark)).count();
            assert_eq!(
                count(&feed),
                count(held),
                "{landmark} at height {height}:\n{}",
                feed.join("\n")
            );
        }
    }
}
