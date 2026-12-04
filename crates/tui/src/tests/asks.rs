use super::*;

// --- asks ------------------------------------------------------------------

fn body_name(body: &AskBody) -> &'static str {
    match body {
        AskBody::Command { .. } => "command",
        AskBody::Edit { .. } => "edit",
        AskBody::Tool { .. } => "tool",
        AskBody::Question(_) => "question",
        AskBody::Plan { .. } => "plan",
        AskBody::Form { .. } => "form",
        AskBody::Link { .. } => "link",
        AskBody::Access { .. } => "access",
        AskBody::Unknown => "unknown",
    }
}

/// A Claude chat asking something this build cannot read: an ask
/// whose body is an arm a newer protocol added.
fn unknown_ask() -> SessionState {
    let body = wire::ClaudeSnapshot {
        asks: vec![wire::ClaudeAsk {
            key: "menu-1".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut state = chat(replies(1, 3));
    state.update(snapshot(Phase::NeedsYou, body.encode_to_vec(), vec![]));
    state
}

/// Every kind of ask takes the composer's box, and the keys under it say
/// how to stop the turn when one is running (not under a Codex plan,
/// proposed as its turn ended).
#[test]
fn every_ask_body_draws_in_the_box_with_the_way_to_stop() {
    let mut seen = HashSet::new();
    let mut check = |state: &SessionState, at: i64, label: &str| {
        let Some(card) = ask_card(state) else {
            return;
        };
        if card.state != CardState::Open {
            return;
        }
        seen.insert(body_name(&card.body));
        let mut view = ChatView::new(b"agent".to_vec(), at);
        let (buffer, _) = draw(&mut view, state, at, 120, 60, theme());
        let screen = text(&buffer);
        assert!(screen.contains("╭"), "{label}: {screen}");
        assert_eq!(
            screen.contains("ctrl+x interrupt"),
            card.stops_turn,
            "{label}: {screen}"
        );
    };
    for (kind, dir) in [(Kind::Claude, "claude"), (Kind::Codex, "codex")] {
        let fixtures = source_tree::crate_dir!()
            .join("../interpret/fixtures")
            .join(dir);
        let mut names: Vec<String> = std::fs::read_dir(&fixtures)
            .unwrap()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                (path.extension()? == "json")
                    .then(|| path.file_stem().unwrap().to_string_lossy().into_owned())
            })
            .collect();
        names.sort();
        for name in names {
            if name.starts_with("inject_") {
                continue;
            }
            for (label, state, at) in fixtures::frames(kind, &name) {
                check(&state, at, &format!("{dir}/{name} {label}"));
            }
        }
    }
    check(&unknown_ask(), 0, "authored unknown ask");
    let mut seen: Vec<_> = seen.into_iter().collect();
    seen.sort_unstable();
    assert_eq!(
        seen,
        [
            "access", "command", "edit", "form", "link", "plan", "question", "tool", "unknown"
        ]
    );
}

#[test]
fn ctrl_x_stops_the_turn_while_an_ask_waits() {
    let (state, at) = fixtures::Named::CodexApproval.state();
    let mut view = ChatView::new(b"agent".to_vec(), at);
    draw(&mut view, &state, at, W, H, theme());
    assert_eq!(
        view.key(&state, ctrl('x'), theme()),
        vec![ChatEffect::Interrupt]
    );
}

#[test]
fn the_likely_choice_answers_in_the_kinds_own_arm() {
    let (state, at) = fixtures::Named::CodexApproval.state();
    let mut view = ChatView::new(b"agent".to_vec(), at);
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    match effects.as_slice() {
        [ChatEffect::Answer(input)] => {
            assert!(
                matches!(input.decode_body(), Some(wire::KindInput::Codex(_))),
                "{input:?}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_unknown_ask_offers_only_the_stop() {
    let state = unknown_ask();
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("Can't answer this here"), "{screen}");
    assert!(screen.contains("ctrl+x interrupt"), "{screen}");
    assert!(view.key(&state, key(KeyCode::Enter), theme()).is_empty());
    assert_eq!(
        view.key(&state, ctrl('x'), theme()),
        vec![ChatEffect::Interrupt]
    );
}

#[test]
fn a_denial_takes_a_note_that_goes_back_to_the_agent() {
    let (state, at) = fixtures::Named::ClaudePermissionAsk.state();
    let card = ask_card(&state).unwrap();
    assert!(
        card.choices.iter().any(|choice| choice.takes_note),
        "Claude's deny takes a note"
    );
    let mut view = ChatView::new(b"agent".to_vec(), at);
    // Esc reaches the way out; Tab opens its note.
    assert!(view.key(&state, key(KeyCode::Esc), theme()).is_empty());
    assert!(view.key(&state, key(KeyCode::Tab), theme()).is_empty());
    typed(&mut view, &state, "use cargo clean");
    let (buffer, _) = draw(&mut view, &state, at, W, H, theme());
    assert!(
        text(&buffer).contains("No: use cargo clean"),
        "{}",
        text(&buffer)
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    let [ChatEffect::Answer(input)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    let Some(wire::KindInput::Claude(wire::ClaudeInput {
        of: Some(wire::claude_input::Of::Answer(answer)),
    })) = input.decode_body()
    else {
        panic!("{input:?}");
    };
    let decoded = answer;
    let Some(wire::claude_answer::Of::Permission(wire::PermissionAnswer {
        of: Some(wire::permission_answer::Of::Deny(deny)),
    })) = decoded.of
    else {
        panic!("{decoded:?}");
    };
    assert_eq!(deny.note, "use cargo clean");
}

/// An ask Claude says must not be approved by a stray key opens on its
/// refusal and takes no digit: a 1 answers nothing, and Enter refuses.
#[test]
fn an_ask_that_defaults_to_no_opens_on_deny_and_takes_no_digit() {
    let (state, at) = fixtures::frame_where(Kind::Claude, "flagged_ask", |state| {
        ask_card(state).is_some()
    });
    let mut view = ChatView::new(b"agent".to_vec(), at);
    assert!(
        view.key(&state, key(KeyCode::Char('1')), theme())
            .is_empty(),
        "a digit answers nothing"
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    let [ChatEffect::Answer(input)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    let Some(wire::KindInput::Claude(wire::ClaudeInput {
        of: Some(wire::claude_input::Of::Answer(answer)),
    })) = input.decode_body()
    else {
        panic!("{input:?}");
    };
    assert!(
        matches!(
            answer.of,
            Some(wire::claude_answer::Of::Permission(
                wire::PermissionAnswer {
                    of: Some(wire::permission_answer::Of::Deny(_)),
                }
            ))
        ),
        "{answer:?}"
    );
}

/// docs/TERMINAL.md: when the agent waits on you "the ask takes over the
/// composer's box ... the draft waits behind it and comes back after".
#[test]
fn a_draft_typed_before_an_ask_waits_behind_it_and_comes_back_after() {
    let idle = chat(vec![]);
    let (asking, at) = fixtures::Named::ClaudePermissionAsk.state();
    let mut view = ChatView::new(b"agent".to_vec(), at);
    typed(&mut view, &idle, "I have ");
    // The ask opens; its first choice is answered by number.
    let effects = view.key(&asking, key(KeyCode::Char('1')), theme());
    assert!(
        matches!(effects.as_slice(), [ChatEffect::Answer(_)]),
        "{effects:?}"
    );
    assert_eq!(
        view.editor.text(),
        "I have ",
        "the draft waited behind the ask"
    );
}

#[test]
fn questions_answer_through_steps_and_a_review() {
    let (state, at) = fixtures::frame_where(
        Kind::Claude,
        "recorded_question_every_shape",
        |state| matches!(ask_card(state).map(|card| card.body), Some(AskBody::Question(questions)) if questions.len() > 1),
    );
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    let mut view = ChatView::new(b"agent".to_vec(), at);
    let mut sent = None;
    for question in &questions {
        if question.multi_select {
            view.key(&state, key(KeyCode::Char(' ')), theme());
        }
        let effects = view.key(&state, key(KeyCode::Enter), theme());
        assert!(effects.is_empty(), "{effects:?}");
    }
    let (buffer, _) = draw(&mut view, &state, at, 120, 60, theme());
    assert!(text(&buffer).contains("Send answers"), "{}", text(&buffer));
    for effect in view.key(&state, key(KeyCode::Enter), theme()) {
        if let ChatEffect::Answer(input) = effect {
            sent = Some(input);
        }
    }
    let input = sent.expect("the review sends the answers");
    let Some(wire::KindInput::Claude(wire::ClaudeInput {
        of: Some(wire::claude_input::Of::Answer(answer)),
    })) = input.decode_body()
    else {
        panic!("{input:?}");
    };
    let decoded = answer;
    let Some(wire::claude_answer::Of::Question(answers)) = decoded.of else {
        panic!("{decoded:?}");
    };
    assert_eq!(answers.answers.len(), questions.len());
}

#[test]
fn a_form_submits_what_was_typed() {
    let (state, at) =
        fixtures::frame_where(Kind::Claude, "recorded_elicitation_accepted", |state| {
            matches!(
                ask_card(state).map(|card| card.body),
                Some(AskBody::Form { .. })
            )
        });
    let mut view = ChatView::new(b"agent".to_vec(), at);
    // The one field takes the typing; Enter submits it.
    typed(&mut view, &state, "ada/amux");
    let (buffer, _) = draw(&mut view, &state, at, 120, 60, theme());
    assert!(text(&buffer).contains("› ada/amux"), "{}", text(&buffer));
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    let [ChatEffect::Answer(input)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    let Some(wire::KindInput::Claude(wire::ClaudeInput {
        of: Some(wire::claude_input::Of::Answer(answer)),
    })) = input.decode_body()
    else {
        panic!("{input:?}");
    };
    let decoded = answer;
    let Some(wire::claude_answer::Of::Form(form)) = decoded.of else {
        panic!("{decoded:?}");
    };
    let content: serde_json::Value = serde_json::from_slice(&form.content_json).unwrap();
    assert!(content.to_string().contains("ada/amux"), "{content}");
}

#[test]
fn an_unconfirmed_answer_offers_resend_and_discard() {
    let (mut state, at) = fixtures::Named::CodexApproval.state();
    let card = ask_card(&state).unwrap();
    let mut input = ui_view::answer_input(&card, &card.choices[0].answer, "").unwrap();
    input.input_id = b"answer-1".to_vec();
    state.update(Msg::Send(input));
    state.update(Msg::Sent(b"answer-1".to_vec(), InputOutcome::Lost));
    assert_eq!(ask_card(&state).unwrap().state, CardState::NotConfirmed);
    let mut view = ChatView::new(b"agent".to_vec(), at);
    let (buffer, _) = draw(&mut view, &state, at, W, H, theme());
    assert!(text(&buffer).contains("r resend · d discard"));
    assert_eq!(
        view.key(&state, key(KeyCode::Char('r')), theme()),
        vec![ChatEffect::Resend {
            id: b"answer-1".to_vec()
        }]
    );
    assert_eq!(
        view.key(&state, key(KeyCode::Char('d')), theme()),
        vec![ChatEffect::Discard {
            id: b"answer-1".to_vec()
        }]
    );
}

/// An answer its host could not be reached for never left: the card is
/// open again to answer, and says it was not sent because the host is
/// away. Nothing holds it or sends it later.
#[test]
fn an_answer_refused_because_its_host_is_away_opens_the_card_again() {
    let (mut state, at) = fixtures::Named::CodexApproval.state();
    let card = ask_card(&state).unwrap();
    let mut input = ui_view::answer_input(&card, &card.choices[0].answer, "").unwrap();
    input.input_id = b"answer-1".to_vec();
    state.update(Msg::Send(input));
    state.update(Msg::Sent(
        b"answer-1".to_vec(),
        InputOutcome::NotSent { detail: None },
    ));
    assert_eq!(
        ask_card(&state).unwrap().state,
        CardState::Rejected(ui_state::Refusal::of(
            ui_state::RefusalReason::HostUnreachable
        ))
    );
    let mut view = ChatView::new(b"agent".to_vec(), at);
    let (buffer, _) = draw(&mut view, &state, at, 80, 24, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("Not sent: its device is away"),
        "the card does not say why its answer did not go:\n{screen}"
    );
}

// --- keys pressed just as an ask appears --------------------------------------

/// An ask arms only after half a second with no key pressed: every key,
/// before or after the ask is drawn, restarts the window. A person typing
/// steadily as an ask opens has not read it, so their digits and their
/// Enter stay the draft's; once they have stopped for half a second, a
/// digit answers. (Round one's window ran from the ask's first draw, so a
/// tester typing a key every 300 ms to 1.5 s answered asks with the digits
/// of a sentence.)
#[test]
fn keys_typed_steadily_as_an_ask_appears_stay_in_the_draft_until_half_a_second_of_quiet() {
    let idle = chat(vec![]);
    let (asking, at) = fixtures::Named::ClaudePermissionAsk.state();
    let mut view = ChatView::new(b"agent".to_vec(), at - 900);
    // Typing before the ask, one key every 300 ms.
    for (i, c) in "I h".chars().enumerate() {
        view.key_at(
            &idle,
            key(KeyCode::Char(c)),
            theme(),
            at - 900 + 300 * i as i64,
        );
    }
    draw(&mut view, &asking, at, W, H, theme());
    // Still typing across the ask's opening, every 300 ms: at its draw,
    // then 300, 600 and 900 ms after it, so the last two are past half a
    // second from the draw but never half a second after a key.
    let mut answered = Vec::new();
    for (i, c) in ['a', '2', '3', '1'].into_iter().enumerate() {
        let now = at + 300 * i as i64;
        draw(&mut view, &asking, now, W, H, theme());
        answered.extend(
            view.key_at(&asking, key(KeyCode::Char(c)), theme(), now)
                .into_iter()
                .filter(|effect| matches!(effect, ChatEffect::Answer(_))),
        );
    }
    let now = at + 1_200;
    draw(&mut view, &asking, now, W, H, theme());
    answered.extend(
        view.key_at(&asking, key(KeyCode::Enter), theme(), now)
            .into_iter()
            .filter(|effect| matches!(effect, ChatEffect::Answer(_))),
    );
    assert!(
        answered.is_empty(),
        "keys typed every 300 ms answered the ask: {answered:?}"
    );
    assert_eq!(
        view.editor.text(),
        "I ha231",
        "the keys typed across the ask's opening are the draft's"
    );
    // Half a second of quiet: the ask is armed and a digit answers.
    let now = at + 1_200 + 500;
    draw(&mut view, &asking, now, W, H, theme());
    let effects = view.key_at(&asking, key(KeyCode::Char('1')), theme(), now);
    assert!(
        matches!(effects.as_slice(), [ChatEffect::Answer(_)]),
        "after half a second with no key a digit answers: {effects:?}"
    );
}
